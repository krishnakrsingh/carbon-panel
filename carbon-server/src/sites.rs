//! Website manager (WEB-01/02/03): site registry + generated Nginx vhosts.
//!
//! Each site is a small record (domains, docroot, optional reverse-proxy
//! upstream, optional TLS cert pair). The registry lives in
//! `<config-dir>/sites.json` (0600). Rendering is a pure function so the
//! generated vhost can be unit-tested without Nginx; applying it writes
//! `carbon-<name>.conf` into the Nginx include dir, runs `nginx -t` and
//! reloads. If Nginx is not installed the config is still written and the
//! response says so. Directories are env-overridable for tests/boards:
//! `CARBON_NGINX_DIR` (default `/etc/nginx/conf.d`) and `CARBON_SITES_ROOT`
//! (default `/home/arduino/sites`).

use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use std::{
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

static SITES_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Serialize, Deserialize)]
pub struct SiteSsl {
    pub cert_path: String,
    pub key_path: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Site {
    pub id: String,
    pub name: String,
    pub domains: Vec<String>,
    pub docroot: String,
    #[serde(default)]
    pub proxy_to: Option<String>,
    pub enabled: bool,
    #[serde(default)]
    pub ssl: Option<SiteSsl>,
    pub created_epoch: u64,
}

fn sites_path() -> PathBuf {
    crate::paths::config_file("sites.json")
}

fn nginx_dir() -> PathBuf {
    std::env::var("CARBON_NGINX_DIR")
        .ok()
        .map(|v| PathBuf::from(v.trim()))
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from("/etc/nginx/conf.d"))
}

fn sites_root() -> PathBuf {
    std::env::var("CARBON_SITES_ROOT")
        .ok()
        .map(|v| PathBuf::from(v.trim()))
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(crate::paths::sites_root_dir)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn load_sites() -> Vec<Site> {
    fs::read_to_string(sites_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_sites(sites: &[Site]) -> Result<(), String> {
    let path = sites_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    crate::paths::atomic_write(
        &path,
        serde_json::to_string_pretty(sites).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

// ---------- validation (pure) ----------

pub fn is_valid_site_name(name: &str) -> bool {
    let n = name.trim();
    (1..=64).contains(&n.len())
        && !n.contains("..")
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !n.starts_with('-')
        && !n.starts_with('.')
}

/// Hostname/wildcard domain: labels of [a-z0-9-], no leading/trailing dash,
/// optional single leading `*.` wildcard. Max 253 chars.
pub fn is_valid_domain(domain: &str) -> bool {
    let d = domain.trim().to_ascii_lowercase();
    if d.is_empty() || d.len() > 253 {
        return false;
    }
    let rest = d.strip_prefix("*.").unwrap_or(&d);
    if rest.is_empty() || rest.contains('*') {
        return false;
    }
    rest.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    })
}

/// Reverse-proxy upstream like `http://127.0.0.1:3000` (http/https only).
pub fn is_valid_proxy_target(target: &str) -> bool {
    let t = target.trim();
    let Some((scheme, rest)) = t.split_once("://") else {
        return false;
    };
    if scheme != "http" && scheme != "https" {
        return false;
    }
    if rest.is_empty()
        || rest.contains(char::is_whitespace)
        || rest.contains('/') && !rest.ends_with('/')
    {
        return false;
    }
    let authority = rest.trim_end_matches('/');
    if authority.is_empty() {
        return false;
    }
    // host[:port]
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') => (h, Some(p)),
        _ => (authority, None),
    };
    if host.is_empty() {
        return false;
    }
    if let Some(p) = port {
        if p.parse::<u16>().map(|n| n == 0).unwrap_or(true) {
            return false;
        }
    }
    host.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
        || host.starts_with('[')
}

pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for c in name.trim().to_ascii_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_end_matches('-').to_string();
    if trimmed.is_empty() {
        "site".to_string()
    } else {
        trimmed
    }
}

pub fn config_file_name(name: &str) -> String {
    format!("carbon-{name}.conf")
}

const PROTECTED_ROOTS: &[&str] = &[
    "/",
    "/etc",
    "/bin",
    "/sbin",
    "/usr",
    "/var",
    "/boot",
    "/lib",
    "/root",
    "/home",
    "/home/arduino",
    "/proc",
    "/sys",
    "/dev",
];

/// Generic absolute-path policy for any path we read/write (cert files too).
fn is_valid_dir_path(path: &str) -> bool {
    let trimmed = path.trim();
    // Note: `Path::is_absolute()` is false for "/x" on Windows, so use the
    // same leading-slash policy as the files module.
    let p = Path::new(trimmed);
    trimmed.starts_with('/') && !trimmed.contains("..") && crate::files::is_safe_path(p)
}

/// Docroots additionally must not be a protected system root.
fn is_valid_docroot(path: &str) -> bool {
    if !is_valid_dir_path(path) {
        return false;
    }
    let norm = path.trim().trim_end_matches('/');
    !PROTECTED_ROOTS
        .iter()
        .any(|r| norm == r.trim_end_matches('/'))
}

// ---------- rendering (pure) ----------

fn render_server_block(out: &mut String, site: &Site, ssl: bool) {
    let domains = site.domains.join(" ");
    let log_base = format!("/var/log/nginx/carbon-{}", site.name);
    let listen = if ssl { "443 ssl" } else { "80" };
    out.push_str("server {\n");
    let _ = writeln!(out, "    listen {listen};");
    let _ = writeln!(out, "    listen [::]:{listen};");
    let _ = writeln!(out, "    server_name {domains};");
    let _ = writeln!(out, "    root {};", site.docroot);
    out.push_str("    index index.html index.htm;\n\n");
    let _ = writeln!(out, "    access_log {log_base}.access.log;");
    let _ = writeln!(out, "    error_log {log_base}.error.log;");
    if ssl {
        if let Some(ssl_cfg) = &site.ssl {
            let _ = writeln!(out, "    ssl_certificate {};", ssl_cfg.cert_path);
            let _ = writeln!(out, "    ssl_certificate_key {};", ssl_cfg.key_path);
            out.push_str("    ssl_protocols TLSv1.2 TLSv1.3;\n");
            out.push_str("    ssl_session_cache shared:SSL:10m;\n");
        }
    }
    // Keep ACME HTTP-01 reachable on proxy sites too: serve the challenge
    // directory from the docroot before proxying everything else.
    if site.proxy_to.is_some() {
        out.push_str("\n    location ^~ /.well-known/acme-challenge/ {\n");
        let _ = writeln!(out, "        root {};", site.docroot);
        out.push_str("        default_type text/plain;\n    }\n");
    }
    out.push_str("\n    location / {\n");
    match &site.proxy_to {
        Some(upstream) => {
            let _ = writeln!(out, "        proxy_pass {upstream};");
            out.push_str("        proxy_http_version 1.1;\n");
            out.push_str("        proxy_set_header Host $host;\n");
            out.push_str("        proxy_set_header X-Real-IP $remote_addr;\n");
            out.push_str("        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;\n");
            out.push_str("        proxy_set_header X-Forwarded-Proto $scheme;\n");
        }
        None => out.push_str("        try_files $uri $uri/ =404;\n"),
    }
    out.push_str("    }\n}\n");
}

pub fn render_nginx_config(site: &Site) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# Managed by Carbon Panel - site '{}' ({}). Edits are overwritten.",
        site.name, site.id
    );
    if site.ssl.is_some() {
        let domains = site.domains.join(" ");
        out.push_str("server {\n    listen 80;\n    listen [::]:80;\n");
        let _ = writeln!(out, "    server_name {domains};");
        out.push_str(
            "    location / {\n        return 301 https://$host$request_uri;\n    }\n}\n\n",
        );
        render_server_block(&mut out, site, true);
    } else {
        render_server_block(&mut out, site, false);
    }
    out
}

// ---------- nginx integration ----------

fn nginx_installed() -> bool {
    Command::new("nginx")
        .arg("-v")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn test_and_reload() -> Result<String, String> {
    if !nginx_installed() {
        return Err("nginx not installed; config written only".to_string());
    }
    let test = Command::new("nginx")
        .arg("-t")
        .output()
        .map_err(|e| e.to_string())?;
    if !test.status.success() {
        return Err(format!(
            "nginx -t failed: {}",
            String::from_utf8_lossy(&test.stderr).trim()
        ));
    }
    let reload = Command::new("systemctl")
        .args(["reload", "nginx"])
        .output()
        .or_else(|_| Command::new("nginx").args(["-s", "reload"]).output())
        .map_err(|e| e.to_string())?;
    if !reload.status.success() {
        return Err(format!(
            "nginx reload failed: {}",
            String::from_utf8_lossy(&reload.stderr).trim()
        ));
    }
    Ok("nginx reloaded".to_string())
}

fn write_site_config(site: &Site) -> Result<(), String> {
    let dir = nginx_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let path = dir.join(config_file_name(&site.name));
    crate::paths::atomic_write(&path, render_nginx_config(site)).map_err(|e| e.to_string())?;
    Ok(())
}

fn remove_site_config(name: &str) {
    let _ = fs::remove_file(nginx_dir().join(config_file_name(name)));
}

// ---------- handlers ----------

pub async fn list_sites() -> impl IntoResponse {
    let sites = load_sites();
    Json(serde_json::json!({
        "sites": sites,
        "nginx_installed": nginx_installed(),
        "nginx_dir": nginx_dir().to_string_lossy(),
    }))
}

#[derive(Deserialize)]
pub struct CreateSiteBody {
    #[serde(default)]
    pub name: Option<String>,
    pub domains: Vec<String>,
    #[serde(default)]
    pub docroot: Option<String>,
    #[serde(default)]
    pub proxy_to: Option<String>,
    #[serde(default)]
    pub ssl_cert: Option<String>,
    #[serde(default)]
    pub ssl_key: Option<String>,
}

pub async fn create_site(Json(body): Json<CreateSiteBody>) -> impl IntoResponse {
    let domains: Vec<String> = body
        .domains
        .iter()
        .map(|d| d.trim().to_ascii_lowercase())
        .filter(|d| !d.is_empty())
        .collect();
    if domains.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "at least one domain is required" })),
        )
            .into_response();
    }
    if let Some(bad) = domains.iter().find(|d| !is_valid_domain(d)) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": format!("invalid domain: {bad}") })),
        )
            .into_response();
    }
    if let Some(proxy) = body.proxy_to.as_deref().filter(|p| !p.trim().is_empty()) {
        if !is_valid_proxy_target(proxy) {
            return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "proxy target must look like http://127.0.0.1:3000" }))).into_response();
        }
    }
    let name = body
        .name
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| slugify(&domains[0]));
    if !is_valid_site_name(&name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid site name" })),
        )
            .into_response();
    }
    let docroot = body
        .docroot
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| sites_root().join(&name).to_string_lossy().into_owned());
    if !is_valid_docroot(&docroot) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "docroot must be an absolute, safe path outside system roots" }))).into_response();
    }
    let ssl =
        match (
            body.ssl_cert.as_deref().filter(|s| !s.trim().is_empty()),
            body.ssl_key.as_deref().filter(|s| !s.trim().is_empty()),
        ) {
            (None, None) => None,
            (Some(c), Some(k)) => {
                if !is_valid_dir_path(c)
                    || !is_valid_dir_path(k)
                    || !Path::new(c).exists()
                    || !Path::new(k).exists()
                {
                    return (
                    StatusCode::BAD_REQUEST,
                    Json(
                        serde_json::json!({ "error": "ssl cert/key must be existing safe paths" }),
                    ),
                )
                    .into_response();
                }
                Some(SiteSsl {
                    cert_path: c.to_string(),
                    key_path: k.to_string(),
                })
            }
            _ => return (
                StatusCode::BAD_REQUEST,
                Json(
                    serde_json::json!({ "error": "provide both ssl_cert and ssl_key, or neither" }),
                ),
            )
                .into_response(),
        };

    let _guard = SITES_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut sites = load_sites();
    if sites.iter().any(|s| s.name == name) {
        return (
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": format!("site '{name}' already exists") })),
        )
            .into_response();
    }
    let now = now_secs();
    let id = format!("{}-{}", slugify(&name), now % 100_000);
    let site = Site {
        id,
        name: name.clone(),
        domains,
        docroot: docroot.clone(),
        proxy_to: body
            .proxy_to
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty()),
        enabled: true,
        ssl,
        created_epoch: now,
    };
    // Bootstrap the docroot so the vhost has something to serve.
    if !Path::new(&docroot).exists() {
        if let Err(e) = fs::create_dir_all(&docroot) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": format!("cannot create docroot: {e}") })),
            )
                .into_response();
        }
        let _ = fs::write(
            Path::new(&docroot).join("index.html"),
            format!(
            "<!doctype html><title>{name}</title><h1>{name}</h1><p>Served by Carbon Panel.</p>\n"
        ),
        );
    }
    if let Err(e) = write_site_config(&site) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    let note = match test_and_reload() {
        Ok(note) => note,
        Err(e) if e.contains("not installed") => e,
        Err(e) => {
            // Roll back: never leave a vhost that breaks nginx.
            remove_site_config(&site.name);
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response();
        }
    };
    sites.push(site.clone());
    if let Err(e) = save_sites(&sites) {
        remove_site_config(&site.name);
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    crate::activity::record(
        "sites",
        &format!("created site {} ({})", site.name, site.domains.join(",")),
        "ok",
    );
    (
        StatusCode::OK,
        Json(serde_json::json!({ "site": site, "note": note })),
    )
        .into_response()
}

/// Create a static site, or update docroot/domains of the existing one.
/// Used by static git deploys (docroot = fresh checkout each deploy).
pub async fn upsert_static_site(
    name: &str,
    domains: Vec<String>,
    docroot: &str,
) -> Result<Site, String> {
    let existing = load_sites().into_iter().find(|s| s.name == name);
    match existing {
        None => {
            let resp = create_site(Json(CreateSiteBody {
                name: Some(name.to_string()),
                domains,
                docroot: Some(docroot.to_string()),
                proxy_to: None,
                ssl_cert: None,
                ssl_key: None,
            }))
            .await
            .into_response();
            let status = resp.status();
            let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
                .await
                .map_err(|e| e.to_string())?;
            let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
            if status.is_success() {
                v.get("site")
                    .cloned()
                    .and_then(|site| serde_json::from_value(site).ok())
                    .ok_or_else(|| "site created but response unreadable".to_string())
            } else {
                Err(v
                    .get("error")
                    .and_then(|e| e.as_str())
                    .unwrap_or("site creation failed")
                    .to_string())
            }
        }
        Some(prev) => {
            let _guard = SITES_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let mut sites = load_sites();
            let Some(pos) = sites.iter().position(|x| x.id == prev.id) else {
                return Err("site vanished during update".to_string());
            };
            sites[pos].docroot = docroot.to_string();
            sites[pos].domains = domains;
            sites[pos].enabled = true;
            let updated = sites[pos].clone();
            save_sites(&sites)?;
            if let Err(e) = write_site_config(&updated) {
                sites[pos] = prev.clone();
                let _ = save_sites(&sites);
                return Err(e);
            }
            match test_and_reload() {
                Ok(_) => Ok(updated),
                Err(e) if e.contains("not installed") => Ok(updated),
                Err(e) => {
                    sites[pos] = prev.clone();
                    let _ = save_sites(&sites);
                    let _ = write_site_config(&prev);
                    Err(e)
                }
            }
        }
    }
}

pub async fn site_action(AxumPath((id, action)): AxumPath<(String, String)>) -> impl IntoResponse {
    let _guard = SITES_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut sites = load_sites();
    let Some(pos) = sites.iter().position(|s| s.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "site not found" })),
        )
            .into_response();
    };
    match action.as_str() {
        "enable" | "disable" => {
            let enable = action == "enable";
            sites[pos].enabled = enable;
            if enable {
                if let Err(e) = write_site_config(&sites[pos]) {
                    return (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(serde_json::json!({ "error": e })),
                    )
                        .into_response();
                }
            } else {
                remove_site_config(&sites[pos].name);
            }
            let name = sites[pos].name.clone();
            if let Err(e) = save_sites(&sites) {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e })),
                )
                    .into_response();
            }
            let note = test_and_reload().unwrap_or_else(|e| e);
            crate::activity::record("sites", &format!("{action} site {name}"), "ok");
            (
                StatusCode::OK,
                Json(serde_json::json!({ "status": "ok", "enabled": enable, "note": note })),
            )
                .into_response()
        }
        "delete" => {
            let removed = sites.remove(pos);
            remove_site_config(&removed.name);
            if let Err(e) = save_sites(&sites) {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e })),
                )
                    .into_response();
            }
            let note = test_and_reload().unwrap_or_else(|e| e);
            crate::activity::record(
                "sites",
                &format!(
                    "deleted site {} (docroot kept at {})",
                    removed.name, removed.docroot
                ),
                "ok",
            );
            (
                StatusCode::OK,
                Json(
                    serde_json::json!({ "status": "deleted", "name": removed.name, "note": note }),
                ),
            )
                .into_response()
        }
        _ => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "unknown action" })),
        )
            .into_response(),
    }
}

pub async fn site_config(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    match load_sites().into_iter().find(|s| s.id == id) {
        Some(site) => Json(serde_json::json!({
            "id": site.id,
            "file": config_file_name(&site.name),
            "dir": nginx_dir().to_string_lossy(),
            "config": render_nginx_config(&site),
        })),
        None => Json(serde_json::json!({ "error": "site not found" })),
    }
}

/// Update a site's TLS material and (when the site is enabled) re-render the
/// vhost, run `nginx -t` and reload. Rolls back both the vhost file and the
/// registry entry if Nginx rejects the config. Used by ACME issuance/renewal.
pub fn apply_site_ssl(site_id: &str, cert_path: &str, key_path: &str) -> Result<String, String> {
    let _guard = SITES_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut sites = load_sites();
    let Some(pos) = sites.iter().position(|s| s.id == site_id) else {
        return Err("site not found".into());
    };
    let prev_ssl = sites[pos].ssl.clone();
    sites[pos].ssl = Some(SiteSsl {
        cert_path: cert_path.to_string(),
        key_path: key_path.to_string(),
    });
    let site = sites[pos].clone();
    let conf = nginx_dir().join(config_file_name(&site.name));
    let prev_conf = fs::read_to_string(&conf).ok();
    save_sites(&sites)?;
    if !site.enabled {
        return Ok("site disabled; certificate recorded, vhost unchanged".into());
    }
    if let Err(e) = write_site_config(&site) {
        sites[pos].ssl = prev_ssl;
        let _ = save_sites(&sites);
        return Err(e);
    }
    match test_and_reload() {
        Ok(note) => Ok(note),
        Err(e) if e.contains("not installed") => Ok(e),
        Err(e) => {
            // Roll back: restore the previous vhost (or remove a new one) and
            // the old cert paths so a rejected config never lingers.
            match prev_conf {
                Some(c) => {
                    let _ = fs::write(&conf, c);
                }
                None => {
                    let _ = fs::remove_file(&conf);
                }
            }
            sites[pos].ssl = prev_ssl;
            let _ = save_sites(&sites);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(proxy: Option<&str>, ssl: bool) -> Site {
        Site {
            id: "blog-1".into(),
            name: "blog".into(),
            domains: vec!["example.com".into(), "www.example.com".into()],
            docroot: "/home/arduino/sites/blog".into(),
            proxy_to: proxy.map(str::to_string),
            enabled: true,
            ssl: ssl.then(|| SiteSsl {
                cert_path: "/etc/carbon-panel/certs/a.crt".into(),
                key_path: "/etc/carbon-panel/certs/a.key".into(),
            }),
            created_epoch: 1,
        }
    }

    #[test]
    fn domain_validation() {
        assert!(is_valid_domain("example.com"));
        assert!(is_valid_domain("www.example.com"));
        assert!(is_valid_domain("*.example.com"));
        assert!(is_valid_domain("localhost"));
        assert!(is_valid_domain("my-host.internal"));
        assert!(!is_valid_domain(""));
        assert!(!is_valid_domain("bad_domain.com"));
        assert!(!is_valid_domain("-bad.com"));
        assert!(!is_valid_domain("bad-.com"));
        assert!(!is_valid_domain("example..com"));
        assert!(!is_valid_domain("a b.com"));
        assert!(!is_valid_domain("*.bad*.com"));
        assert!(!is_valid_domain(&format!("{}.com", "a".repeat(64))));
    }

    #[test]
    fn proxy_target_validation() {
        assert!(is_valid_proxy_target("http://127.0.0.1:3000"));
        assert!(is_valid_proxy_target("https://app.internal:8443"));
        assert!(is_valid_proxy_target("http://localhost"));
        assert!(!is_valid_proxy_target("ftp://x:21"));
        assert!(!is_valid_proxy_target("http://127.0.0.1:0"));
        assert!(!is_valid_proxy_target("http://127.0.0.1:99999"));
        assert!(!is_valid_proxy_target("http://bad host:3000"));
        assert!(!is_valid_proxy_target("127.0.0.1:3000"));
        assert!(!is_valid_proxy_target("http://"));
    }

    #[test]
    fn site_name_and_slug() {
        assert!(is_valid_site_name("blog"));
        assert!(is_valid_site_name("my-site_1"));
        assert!(!is_valid_site_name(""));
        assert!(!is_valid_site_name("../etc"));
        assert!(!is_valid_site_name("a b"));
        assert!(!is_valid_site_name("-lead"));
        assert!(!is_valid_site_name(&"x".repeat(65)));
        assert_eq!(slugify("My Blog!"), "my-blog");
        assert_eq!(slugify("  ---  "), "site");
        assert_eq!(slugify("Example.COM"), "example-com");
        assert_eq!(config_file_name("blog"), "carbon-blog.conf");
    }

    #[test]
    fn path_validation_rejects_traversal() {
        assert!(is_valid_dir_path("/home/arduino/sites/blog"));
        assert!(is_valid_dir_path("/etc/carbon-panel/certs/a.crt"));
        assert!(!is_valid_dir_path("relative/path"));
        assert!(!is_valid_dir_path("/home/arduino/../etc"));
        assert!(!is_valid_dir_path("C:/windows"));
    }

    #[test]
    fn docroot_refuses_system_roots() {
        assert!(is_valid_docroot("/home/arduino/sites/blog"));
        assert!(is_valid_docroot("/var/www/html"));
        assert!(!is_valid_docroot("/"));
        assert!(!is_valid_docroot("/etc"));
        assert!(!is_valid_docroot("/etc/"));
        assert!(!is_valid_docroot("/home/arduino"));
        assert!(!is_valid_docroot("/"));
    }

    #[test]
    fn render_static_site() {
        let cfg = render_nginx_config(&site(None, false));
        assert!(cfg.contains("# Managed by Carbon Panel - site 'blog'"));
        assert!(cfg.contains("server_name example.com www.example.com;"));
        assert!(cfg.contains("root /home/arduino/sites/blog;"));
        assert!(cfg.contains("listen 80;"));
        assert!(cfg.contains("try_files $uri $uri/ =404;"));
        assert!(!cfg.contains("proxy_pass"));
        assert!(!cfg.contains("443"));
        assert!(!cfg.contains("ssl_certificate"));
        // balanced braces
        assert_eq!(cfg.matches('{').count(), cfg.matches('}').count());
    }

    #[test]
    fn render_proxy_site() {
        let cfg = render_nginx_config(&site(Some("http://127.0.0.1:3000"), false));
        assert!(cfg.contains("proxy_pass http://127.0.0.1:3000;"));
        assert!(cfg.contains("proxy_set_header Host $host;"));
        assert!(cfg.contains("proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;"));
        assert!(!cfg.contains("try_files"));
        // ACME HTTP-01 must stay reachable even on proxied sites.
        assert!(cfg.contains("location ^~ /.well-known/acme-challenge/ {"));
        assert!(cfg.contains("root /home/arduino/sites/blog;"));
        assert_eq!(cfg.matches('{').count(), cfg.matches('}').count());
    }

    #[test]
    fn render_ssl_adds_redirect_and_443() {
        let cfg = render_nginx_config(&site(None, true));
        assert!(cfg.contains("return 301 https://$host$request_uri;"));
        assert!(cfg.contains("listen 443 ssl;"));
        assert!(cfg.contains("ssl_certificate /etc/carbon-panel/certs/a.crt;"));
        assert!(cfg.contains("ssl_certificate_key /etc/carbon-panel/certs/a.key;"));
        assert_eq!(cfg.matches("server {").count(), 2);
        assert_eq!(cfg.matches('{').count(), cfg.matches('}').count());
    }
}
