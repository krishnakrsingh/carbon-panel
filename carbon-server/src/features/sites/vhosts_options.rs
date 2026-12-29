//! Site proxy rules, HTTP options (redirects/CORS/HSTS/basic auth), and ZIP upload.
//! Extracted from `sites/vhosts.rs`.

use axum::{
    body::Bytes,
    extract::{Path as AxumPath, Query as AxumQuery},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use std::{fs, path::PathBuf, process::Command};

use super::nginx_render::render_nginx_config;
use super::vhosts::{
    default_true_site, load_sites, nginx_dir, nginx_installed, save_sites, test_and_reload,
    ProxyRule, RedirectRule, UpdateSiteRulesBody,
};
use crate::core::time::now_secs;

fn valid_proxy_path(p: &str) -> bool {
    let t = p.trim();
    t.starts_with('/')
        && t.len() <= 128
        && !t
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, ';' | '{' | '}' | '"'))
}

fn valid_upstream(u: &str) -> bool {
    let t = u.trim();
    (t.starts_with("http://") || t.starts_with("https://"))
        && !t
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, ';' | '{' | '}' | '"'))
}

/// Updates reverse-proxy path rules, WebSocket upgrades, max upload size, and
/// upstream timeouts, re-rendering Nginx with automatic rollback (`WEB-U02`).
pub async fn update_site_rules(
    AxumPath(id): AxumPath<String>,
    Json(body): Json<UpdateSiteRulesBody>,
) -> impl IntoResponse {
    for r in &body.proxy_rules {
        if !valid_proxy_path(&r.path) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": format!("invalid location path: {}", r.path) })),
            )
                .into_response();
        }
        if !valid_upstream(&r.upstream) {
            return (
                StatusCode::BAD_REQUEST,
                Json(
                    serde_json::json!({ "error": format!("invalid upstream URL: {}", r.upstream) }),
                ),
            )
                .into_response();
        }
    }
    let mut sites = load_sites();
    let Some(pos) = sites.iter().position(|s| s.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "site not found" })),
        )
            .into_response();
    };
    let prev_site = sites[pos].clone();
    sites[pos].proxy_rules = body
        .proxy_rules
        .into_iter()
        .map(|r| ProxyRule {
            path: r.path.trim().to_string(),
            upstream: r.upstream.trim().to_string(),
            websocket: r.websocket,
        })
        .collect();
    sites[pos].websocket = body.websocket;
    sites[pos].max_body_mb = body.max_body_mb.min(10_240);
    sites[pos].proxy_timeout_secs = body.proxy_timeout_secs.min(3600);
    let updated = sites[pos].clone();
    let conf_path = nginx_dir().join(format!("carbon-{}.conf", updated.name));
    let prev_conf = fs::read_to_string(&conf_path).ok();
    let rendered = render_nginx_config(&updated);
    if updated.enabled {
        if let Some(parent) = conf_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Err(e) = crate::platform::paths::atomic_write(&conf_path, rendered) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
        if nginx_installed() {
            if let Err(err) = test_and_reload() {
                if let Some(old) = prev_conf {
                    let _ = crate::platform::paths::atomic_write(&conf_path, old);
                }
                sites[pos] = prev_site;
                let _ = save_sites(&sites);
                return (
                    StatusCode::BAD_REQUEST,
                    Json(
                        serde_json::json!({ "error": format!("nginx -t failed, reverted: {err}") }),
                    ),
                )
                    .into_response();
            }
        }
    }
    if let Err(e) = save_sites(&sites) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    crate::features::observability::activity::record(
        "site.rules",
        &format!(
            "updated proxy rules for {} ({} rules)",
            updated.name,
            updated.proxy_rules.len()
        ),
        "ok",
    );
    (
        StatusCode::OK,
        Json(serde_json::json!({ "ok": true, "site": updated })),
    )
        .into_response()
}

pub fn valid_redirect_target(to: &str) -> bool {
    let t = to.trim();
    if t.is_empty()
        || t.len() > 512
        || t.chars()
            .any(|c| c.is_whitespace() || matches!(c, ';' | '{' | '}' | '"' | '\r' | '\n'))
    {
        return false;
    }
    t.starts_with("https://")
        || t.starts_with("http://")
        || (t.starts_with('/') && !t.starts_with("//"))
}

pub fn valid_cors_origin(origin: &str) -> bool {
    let t = origin.trim();
    if t.is_empty() {
        return true;
    }
    if t == "*" {
        return true;
    }
    (t.starts_with("https://") || t.starts_with("http://"))
        && !t
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, ';' | '{' | '}' | '"' | '\r' | '\n'))
}

pub fn is_safe_zip_entry(entry: &str) -> bool {
    let e = entry.trim();
    if e.is_empty() {
        return false;
    }
    if e.starts_with('/') || e.starts_with('\\') || e.contains('\\') {
        return false;
    }
    // Reject Windows drive letter prefixes like "C:/..."
    let bytes = e.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return false;
    }
    !e.split('/').any(|seg| seg == "..")
}

#[derive(Deserialize)]
pub struct UpdateSiteOptionsBody {
    #[serde(default)]
    pub redirects: Vec<RedirectRule>,
    #[serde(default = "default_true_site")]
    pub force_https: bool,
    #[serde(default)]
    pub hsts: bool,
    #[serde(default)]
    pub cors_origin: String,
    #[serde(default)]
    pub gzip: bool,
    #[serde(default)]
    pub spa_fallback: bool,
    #[serde(default)]
    pub basic_auth_user: Option<String>,
    #[serde(default)]
    pub basic_auth_password: Option<String>,
    #[serde(default)]
    pub clear_basic_auth: bool,
}

/// Updates redirects, HTTPS force, HSTS, CORS, gzip, SPA fallback & BasicAuth
/// with full validation, `0600` htpasswd via stdin, and `nginx -t` rollback (`WEB-U03`).
pub async fn update_site_options(
    AxumPath(id): AxumPath<String>,
    Json(body): Json<UpdateSiteOptionsBody>,
) -> impl IntoResponse {
    if body.redirects.len() > 100 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "at most 100 redirects per site" })),
        )
            .into_response();
    }
    for rd in &body.redirects {
        if !valid_proxy_path(&rd.from) {
            return (
                StatusCode::BAD_REQUEST,
                Json(
                    serde_json::json!({ "error": format!("invalid redirect source: {}", rd.from) }),
                ),
            )
                .into_response();
        }
        if !valid_redirect_target(&rd.to) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": format!("invalid redirect target: {}", rd.to) })),
            )
                .into_response();
        }
        if !matches!(rd.code, 301 | 302) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "redirect status code must be 301 or 302" })),
            )
                .into_response();
        }
    }
    if !valid_cors_origin(&body.cors_origin) {
        return (
            StatusCode::BAD_REQUEST,
            Json(
                serde_json::json!({ "error": "invalid CORS origin (use *, http://, or https://)" }),
            ),
        )
            .into_response();
    }

    let mut sites = load_sites();
    let Some(pos) = sites.iter().position(|s| s.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "site not found" })),
        )
            .into_response();
    };
    let prev_site = sites[pos].clone();

    if body.clear_basic_auth {
        if let Some(ref f) = sites[pos].basic_auth_file {
            let _ = fs::remove_file(f);
        }
        sites[pos].basic_auth_user = None;
        sites[pos].basic_auth_file = None;
    } else if let (Some(u), Some(pw)) = (
        body.basic_auth_user
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
        body.basic_auth_password
            .as_deref()
            .filter(|s| !s.is_empty()),
    ) {
        if !u
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "basic auth username may only contain letters, digits, _, -, ." })),
            )
                .into_response();
        }
        let pw_owned = pw.to_string();
        let hash_res = tokio::task::spawn_blocking(move || {
            use std::io::Write;
            let mut child = Command::new("openssl")
                .args(["passwd", "-6", "-stdin"])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .map_err(|e| e.to_string())?;
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(pw_owned.as_bytes());
            }
            let out = child.wait_with_output().map_err(|e| e.to_string())?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
        let hash = match hash_res {
            Ok(h) if !h.is_empty() => h,
            Ok(_) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": "openssl returned empty password hash" })),
                )
                    .into_response()
            }
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": format!("failed to hash password: {e}") })),
                )
                    .into_response()
            }
        };
        let ht_dir = crate::platform::paths::config_dir().join("htpasswd");
        let _ = fs::create_dir_all(&ht_dir);
        let ht_file = ht_dir.join(format!("{}.htpasswd", sites[pos].id));
        if let Err(e) = crate::platform::paths::atomic_write(&ht_file, format!("{u}:{hash}\n")) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&ht_file, fs::Permissions::from_mode(0o600));
        }
        sites[pos].basic_auth_user = Some(u.to_string());
        sites[pos].basic_auth_file = Some(ht_file.to_string_lossy().to_string());
    }

    sites[pos].redirects = body
        .redirects
        .into_iter()
        .map(|r| RedirectRule {
            from: r.from.trim().to_string(),
            to: r.to.trim().to_string(),
            code: r.code,
        })
        .collect();
    sites[pos].force_https = body.force_https;
    sites[pos].hsts = body.hsts;
    sites[pos].cors_origin = {
        let c = body.cors_origin.trim();
        if c.is_empty() {
            None
        } else {
            Some(c.to_string())
        }
    };
    sites[pos].gzip = body.gzip;
    sites[pos].spa_fallback = body.spa_fallback;

    let updated = sites[pos].clone();
    let conf_path = nginx_dir().join(format!("carbon-{}.conf", updated.name));
    let prev_conf = fs::read_to_string(&conf_path).ok();
    let rendered = render_nginx_config(&updated);
    if updated.enabled {
        if let Some(parent) = conf_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Err(e) = crate::platform::paths::atomic_write(&conf_path, rendered) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
        if nginx_installed() {
            if let Err(err) = test_and_reload() {
                if let Some(old) = prev_conf {
                    let _ = crate::platform::paths::atomic_write(&conf_path, old);
                }
                sites[pos] = prev_site;
                let _ = save_sites(&sites);
                return (
                    StatusCode::BAD_REQUEST,
                    Json(
                        serde_json::json!({ "error": format!("nginx -t failed, reverted: {err}") }),
                    ),
                )
                    .into_response();
            }
        }
    }
    if let Err(e) = save_sites(&sites) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    crate::features::observability::activity::record(
        "site.options",
        &format!("updated options for {}", updated.name),
        "ok",
    );
    (
        StatusCode::OK,
        Json(serde_json::json!({ "ok": true, "site": updated })),
    )
        .into_response()
}

/// Uploads a `.zip` static build directly into a site's docroot (`WEB-U05`).
/// Checks magic bytes, rejects Zip-Slip entries, flattens a single wrapper
/// directory (e.g. `dist/index.html`), and optionally enables SPA fallback.
pub async fn upload_static_zip(
    AxumPath(id): AxumPath<String>,
    AxumQuery(q): AxumQuery<std::collections::HashMap<String, String>>,
    body: Bytes,
) -> impl IntoResponse {
    if body.len() < 4 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "empty or invalid zip file" })),
        )
            .into_response();
    }
    if body.len() > 100 * 1024 * 1024 {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(serde_json::json!({ "error": "zip file exceeds 100 MB limit" })),
        )
            .into_response();
    }
    let is_zip = (body[0] == b'P' && body[1] == b'K' && body[2] == 0x03 && body[3] == 0x04)
        || (body[0] == b'P' && body[1] == b'K' && body[2] == 0x05 && body[3] == 0x06);
    if !is_zip {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "uploaded file is not a valid ZIP archive" })),
        )
            .into_response();
    }
    let mut sites = load_sites();
    let Some(pos) = sites.iter().position(|s| s.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "site not found" })),
        )
            .into_response();
    };
    let docroot = PathBuf::from(&sites[pos].docroot);
    let tmp_zip = docroot.with_file_name(format!(".carbon-upload-{}-{}.zip", id, now_secs()));
    if let Some(parent) = tmp_zip.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Err(e) = fs::write(&tmp_zip, &body) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }
    let tmp_str = tmp_zip.to_string_lossy().to_string();
    let list_res =
        tokio::task::spawn_blocking(move || Command::new("unzip").args(["-Z1", &tmp_str]).output())
            .await;
    let entries: Vec<String> = match list_res {
        Ok(Ok(o)) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect(),
        _ => {
            let _ = fs::remove_file(&tmp_zip);
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "failed to inspect zip archive (is unzip installed?)" })),
            )
                .into_response();
        }
    };
    if entries.is_empty() {
        let _ = fs::remove_file(&tmp_zip);
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "zip archive is empty" })),
        )
            .into_response();
    }
    for e in &entries {
        if !is_safe_zip_entry(e) {
            let _ = fs::remove_file(&tmp_zip);
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": format!("unsafe path in zip archive: {e}") })),
            )
                .into_response();
        }
    }
    // Reject symlink entries (`zipinfo` prints `l...` permission strings):
    // extracting a link then a file beneath it escapes the docroot.
    {
        let probe = tmp_zip.to_string_lossy().to_string();
        let has_links = tokio::task::spawn_blocking(move || {
            Command::new("zipinfo")
                .args([&probe])
                .output()
                .map(|o| {
                    o.status.success()
                        && String::from_utf8_lossy(&o.stdout)
                            .lines()
                            .any(|l| l.starts_with('l'))
                })
                .unwrap_or(false)
        })
        .await
        .unwrap_or(false);
        if has_links {
            let _ = fs::remove_file(&tmp_zip);
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "zip archive contains symlink entries; refusing to extract" })),
            )
                .into_response();
        }
    }
    let _ = fs::create_dir_all(&docroot);
    let tmp_str2 = tmp_zip.to_string_lossy().to_string();
    let doc_str = docroot.to_string_lossy().to_string();
    let extract_res = tokio::task::spawn_blocking(move || {
        Command::new("unzip")
            .args(["-o", "-q", &tmp_str2, "-d", &doc_str])
            .output()
    })
    .await;
    let _ = fs::remove_file(&tmp_zip);
    match extract_res {
        Ok(Ok(o)) if o.status.success() => {
            // Flatten a single top-level wrapper folder (e.g. dist/index.html)
            let top_dirs: std::collections::HashSet<String> = entries
                .iter()
                .filter_map(|e| e.split('/').next().map(|s| s.to_string()))
                .collect();
            if top_dirs.len() == 1 {
                if let Some(only) = top_dirs.into_iter().next() {
                    let wrapper = docroot.join(&only);
                    if wrapper.is_dir() && !docroot.join("index.html").exists() {
                        if let Ok(rd) = fs::read_dir(&wrapper) {
                            for item in rd.flatten() {
                                // Never promote a symlink into the docroot:
                                // nginx would follow it outside the site tree.
                                if item.file_type().map(|t| t.is_symlink()).unwrap_or(false) {
                                    continue;
                                }
                                let dst = docroot.join(item.file_name());
                                let _ = fs::rename(item.path(), dst);
                            }
                            let _ = fs::remove_dir(&wrapper);
                        }
                    }
                }
            }
            if q.get("spa")
                .map(|v| v == "1" || v == "true")
                .unwrap_or(false)
            {
                sites[pos].spa_fallback = true;
                let _ = save_sites(&sites);
                let conf_path = nginx_dir().join(format!("carbon-{}.conf", sites[pos].name));
                let _ = crate::platform::paths::atomic_write(
                    &conf_path,
                    render_nginx_config(&sites[pos]),
                );
                let _ = test_and_reload();
            }
            crate::features::observability::activity::record(
                "site.zip",
                &format!("deployed {} files into {}", entries.len(), sites[pos].name),
                "ok",
            );
            (
                StatusCode::OK,
                Json(serde_json::json!({ "ok": true, "files": entries.len() })),
            )
                .into_response()
        }
        Ok(Ok(o)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": String::from_utf8_lossy(&o.stderr).trim() })),
        )
            .into_response(),
        _ => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "zip extraction failed" })),
        )
            .into_response(),
    }
}
