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
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub(super) fn sites_lock() -> std::sync::Arc<std::sync::Mutex<()>> {
    crate::platform::paths::named_lock("sites-vhosts")
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SiteSsl {
    pub cert_path: String,
    pub key_path: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ProxyRule {
    pub path: String,
    pub upstream: String,
    #[serde(default)]
    pub websocket: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct RedirectRule {
    pub from: String,
    pub to: String,
    #[serde(default = "default_301")]
    pub code: u16,
}

fn default_301() -> u16 {
    301
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Site {
    pub id: String,
    pub name: String,
    pub domains: Vec<String>,
    pub docroot: String,
    #[serde(default)]
    pub proxy_to: Option<String>,
    #[serde(default)]
    pub proxy_rules: Vec<ProxyRule>,
    #[serde(default)]
    pub redirects: Vec<RedirectRule>,
    #[serde(default)]
    pub websocket: bool,
    #[serde(default)]
    pub max_body_mb: u32,
    #[serde(default)]
    pub proxy_timeout_secs: u32,
    #[serde(default = "default_true_site")]
    pub force_https: bool,
    #[serde(default)]
    pub hsts: bool,
    #[serde(default)]
    pub cors_origin: Option<String>,
    #[serde(default)]
    pub gzip: bool,
    #[serde(default)]
    pub spa_fallback: bool,
    #[serde(default)]
    pub basic_auth_user: Option<String>,
    #[serde(default)]
    pub basic_auth_file: Option<String>,
    pub enabled: bool,
    #[serde(default)]
    pub ssl: Option<SiteSsl>,
    pub created_epoch: u64,
}

pub(super) fn default_true_site() -> bool {
    true
}

fn sites_path() -> PathBuf {
    crate::platform::paths::config_file("sites.json")
}

pub(super) fn nginx_dir() -> PathBuf {
    std::env::var("CARBON_NGINX_DIR")
        .ok()
        .map(|v| PathBuf::from(v.trim()))
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from("/etc/nginx/conf.d"))
}

pub(super) fn sites_root() -> PathBuf {
    std::env::var("CARBON_SITES_ROOT")
        .ok()
        .map(|v| PathBuf::from(v.trim()))
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(crate::platform::paths::sites_root_dir)
}

use crate::core::time::now_secs;

pub(crate) fn load_sites() -> Vec<Site> {
    crate::store::state_db::load("sites", &sites_path()).unwrap_or_default()
}

pub(super) fn save_sites(sites: &[Site]) -> Result<(), String> {
    crate::store::state_db::save("sites", &sites_path(), &sites.to_vec())
}

// ---------- validation (pure) ----------

pub use super::nginx_render::{
    config_file_name, is_valid_domain, is_valid_proxy_target, is_valid_site_name,
    render_nginx_config, slugify,
};
use super::nginx_render::{is_valid_dir_path, is_valid_docroot};
#[cfg(test)]
use super::vhosts_options::{is_safe_zip_entry, valid_cors_origin, valid_redirect_target};
pub use super::vhosts_options::{update_site_options, update_site_rules, upload_static_zip};

pub(super) fn nginx_installed() -> bool {
    Command::new("nginx")
        .arg("-v")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Reload nginx, trying every mechanism available on this host. `nginx -s
/// reload` works wherever a master process is running (systemd hosts and
/// containers alike); `systemctl reload` covers hosts where the pid file
/// moved. The previous order (systemctl first, spawn-failure fallback)
/// never reached `nginx -s reload` on systemd-less containers because
/// systemctl *runs* and exits non-zero with a bus error.
pub(crate) fn reload_nginx() -> Result<(), String> {
    // Hardened non-root deployment: delegate to the root helper (it validates).
    if crate::platform::privileged::uses_helper() {
        return crate::platform::privileged::nginx_reload();
    }
    let direct = Command::new("nginx").args(["-s", "reload"]).output();
    match direct {
        Ok(o) if o.status.success() => return Ok(()),
        _ => {}
    }
    let sysd = Command::new("systemctl").args(["reload", "nginx"]).output();
    match sysd {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!(
            "nginx reload failed: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        )),
        Err(e) => Err(format!("nginx reload failed to run: {e}")),
    }
}

pub(super) fn test_and_reload() -> Result<String, String> {
    if !nginx_installed() {
        return Err("nginx not installed; config written only".to_string());
    }
    // The privileged helper runs `nginx -t` itself as root.
    if crate::platform::privileged::uses_helper() {
        crate::platform::privileged::nginx_reload()?;
        return Ok("nginx config tested and reloaded via privileged helper".to_string());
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
    reload_nginx()?;
    Ok("nginx reloaded".to_string())
}

/// Bounded on-disk history of replaced vhost files (last 10 per site). This is
/// the always-on safety net: every overwrite/removal preserves the previous
/// config before Nginx is touched, independent of the MCP undo store.
fn history_dir_for(name: &str) -> PathBuf {
    crate::platform::paths::config_dir()
        .join("nginx-history")
        .join(slugify(name))
}

fn history_save(path: &std::path::Path, name: &str) {
    let Ok(meta) = fs::metadata(path) else {
        return;
    };
    if !meta.is_file() {
        return;
    }
    let dir = history_dir_for(name);
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let dest = dir.join(format!("{}.conf", now_secs()));
    if fs::copy(path, &dest).is_err() {
        return;
    }
    // Keep the 10 newest snapshots (epoch-prefixed names sort chronologically).
    if let Ok(entries) = fs::read_dir(&dir) {
        let mut files: Vec<PathBuf> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        files.sort();
        while files.len() > 10 {
            let old = files.remove(0);
            let _ = fs::remove_file(old);
        }
    }
}

/// Copy the current vhost config for `name` into the explicit undo snapshot
/// store. Returns `None` when no config file exists yet (new site).
pub fn snapshot_site_config(name: &str) -> Option<String> {
    let src = nginx_dir().join(config_file_name(name));
    if !src.is_file() {
        return None;
    }
    let dir = crate::platform::paths::config_dir()
        .join("undo-snapshots")
        .join("nginx");
    fs::create_dir_all(&dir).ok()?;
    let dest = dir.join(format!("{}-{}.conf", now_secs(), slugify(name)));
    fs::copy(&src, &dest).ok()?;
    Some(dest.to_string_lossy().into_owned())
}

/// Restore a vhost config from an undo snapshot. `snapshot == None` means the
/// config did not exist before the action, so undo removes it. Validates and
/// reloads Nginx when installed.
pub fn restore_site_config_snapshot(name: &str, snapshot: Option<&str>) -> Result<(), String> {
    let target = nginx_dir().join(config_file_name(name));
    match snapshot {
        Some(src) => {
            let src_path = PathBuf::from(src);
            let root = crate::platform::paths::config_dir()
                .join("undo-snapshots")
                .join("nginx");
            let root_canon = root.canonicalize().unwrap_or_default();
            let src_canon = src_path
                .canonicalize()
                .map_err(|e| format!("snapshot unreadable: {e}"))?;
            if root_canon.as_os_str().is_empty() || !src_canon.starts_with(&root_canon) {
                return Err("snapshot path is outside the undo store".into());
            }
            if let Some(parent) = target.parent() {
                let _ = fs::create_dir_all(parent);
            }
            fs::copy(&src_canon, &target).map_err(|e| format!("failed to restore vhost: {e}"))?;
        }
        None => {
            let _ = fs::remove_file(&target);
        }
    }
    match test_and_reload() {
        Ok(_) => Ok(()),
        Err(e) if e.contains("not installed") => Ok(()),
        Err(e) => Err(e),
    }
}

pub(super) fn write_site_config(site: &Site) -> Result<(), String> {
    let dir = nginx_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    // Vhosts include the WAF rules file; guarantee both WAF files exist
    // (rendered from the current WAF config) before any vhost referencing
    // them is written, otherwise `nginx -t` fails on the missing include
    // or on undefined WAF variables.
    crate::features::security::waf::ensure_waf_files();
    let path = dir.join(config_file_name(&site.name));
    history_save(&path, &site.name);
    let rendered = render_nginx_config(site);
    if crate::platform::privileged::uses_helper() {
        // Hardened non-root service: the root helper writes /etc/nginx.
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        crate::platform::privileged::nginx_install_conf(file_name, &rendered)?;
    } else {
        crate::platform::paths::atomic_write(&path, rendered).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Rewrite every enabled site's vhost file (used after WAF changes so
/// existing sites pick up the rules include). Returns how many were written.
pub fn refresh_all_site_configs() -> usize {
    let sites = load_sites();
    let mut count = 0;
    for site in sites.iter().filter(|s| s.enabled) {
        if write_site_config(site).is_ok() {
            count += 1;
        }
    }
    count
}

/// Create a proxy site, or update the existing one's upstream in place.
/// Used by the unified publisher (direct mode) and blue/green upstream
/// flips, which must be idempotent — previously every re-publish failed
/// with "site already exists". Returns the stored site.
pub fn upsert_proxy_site(name: &str, domains: Vec<String>, proxy_to: &str) -> Result<Site, String> {
    let _lock = sites_lock();
    let _guard = _lock.lock().unwrap_or_else(|e| e.into_inner());
    let slug = slugify(name);
    let mut sites = load_sites();
    if let Some(pos) = sites
        .iter()
        .position(|s| s.name == slug || s.domains.iter().any(|d| domains.contains(d)))
    {
        sites[pos].proxy_to = Some(proxy_to.to_string());
        for d in &domains {
            if !sites[pos].domains.contains(d) {
                sites[pos].domains.push(d.clone());
            }
        }
        sites[pos].enabled = true;
        write_site_config(&sites[pos])?;
        match test_and_reload() {
            Ok(_) => {}
            Err(e) if e.contains("not installed") => {}
            Err(e) => return Err(e),
        }
        save_sites(&sites)?;
        return Ok(sites[pos].clone());
    }
    let docroot = sites_root().join(&slug).to_string_lossy().into_owned();
    let _ = fs::create_dir_all(&docroot);
    let site = Site {
        id: format!("{}-{}", slug, now_secs() % 100_000),
        name: slug.clone(),
        domains,
        docroot: docroot.clone(),
        proxy_to: Some(proxy_to.to_string()),
        proxy_rules: Vec::new(),
        redirects: Vec::new(),
        websocket: false,
        max_body_mb: 0,
        proxy_timeout_secs: 0,
        force_https: true,
        hsts: false,
        cors_origin: None,
        gzip: false,
        spa_fallback: false,
        basic_auth_user: None,
        basic_auth_file: None,
        enabled: true,
        ssl: None,
        created_epoch: now_secs(),
    };
    write_site_config(&site)?;
    match test_and_reload() {
        Ok(_) => {}
        Err(e) if e.contains("not installed") => {}
        Err(e) => {
            remove_site_config(&site.name);
            return Err(e);
        }
    }
    sites.push(site.clone());
    save_sites(&sites)?;
    Ok(site)
}

fn remove_site_config(name: &str) {
    let path = nginx_dir().join(config_file_name(name));
    history_save(&path, name);
    if crate::platform::privileged::uses_helper() {
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let _ = crate::platform::privileged::nginx_remove_conf(file_name);
    } else {
        let _ = fs::remove_file(path);
    }
}

/// Delete a site by id (registry + vhost file + reload). Used by preview
/// teardown (DEP-04) where the site is ephemeral.
pub fn delete_site_by_id(id: &str) -> Result<String, String> {
    let _lock = sites_lock();
    let _guard = _lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut sites = load_sites();
    let Some(pos) = sites.iter().position(|s| s.id == id) else {
        return Err("site not found".to_string());
    };
    let removed = sites.remove(pos);
    remove_site_config(&removed.name);
    save_sites(&sites)?;
    let _ = test_and_reload();
    Ok(removed.name)
}

/// Delete the site serving `domain` (preview teardown).
pub fn delete_site_by_domain(domain: &str) -> bool {
    let id = load_sites()
        .iter()
        .find(|s| s.domains.iter().any(|d| d.eq_ignore_ascii_case(domain)))
        .map(|s| s.id.clone());
    match id {
        Some(id) => delete_site_by_id(&id).is_ok(),
        None => false,
    }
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
        return crate::core::error::CarbonError::bad_request("at least one domain is required")
            .into_response();
    }
    if domains.len() > 32 {
        return crate::core::error::CarbonError::bad_request("at most 32 domains per site")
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
        return crate::core::error::CarbonError::bad_request("invalid site name").into_response();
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

    let _lock = sites_lock();
    let _guard = _lock.lock().unwrap_or_else(|e| e.into_inner());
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
        proxy_rules: Vec::new(),
        redirects: Vec::new(),
        websocket: false,
        max_body_mb: 0,
        proxy_timeout_secs: 0,
        force_https: true,
        hsts: false,
        cors_origin: None,
        gzip: false,
        spa_fallback: false,
        basic_auth_user: None,
        basic_auth_file: None,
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
        return crate::core::error::CarbonError::internal(e).into_response();
    }
    let note = match test_and_reload() {
        Ok(note) => note,
        Err(e) if e.contains("not installed") => e,
        Err(e) => {
            // Roll back: never leave a vhost that breaks nginx.
            remove_site_config(&site.name);
            return crate::core::error::CarbonError::internal(e).into_response();
        }
    };
    sites.push(site.clone());
    if let Err(e) = save_sites(&sites) {
        remove_site_config(&site.name);
        return crate::core::error::CarbonError::internal(e).into_response();
    }
    crate::features::observability::activity::record(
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
            let _lock = sites_lock();
            let _guard = _lock.lock().unwrap_or_else(|e| e.into_inner());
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
    let _lock = sites_lock();
    let _guard = _lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut sites = load_sites();
    let Some(pos) = sites.iter().position(|s| s.id == id) else {
        return crate::core::error::CarbonError::not_found("site not found").into_response();
    };
    match action.as_str() {
        "enable" | "disable" => {
            let enable = action == "enable";
            sites[pos].enabled = enable;
            if enable {
                if let Err(e) = write_site_config(&sites[pos]) {
                    return crate::core::error::CarbonError::internal(e).into_response();
                }
            } else {
                remove_site_config(&sites[pos].name);
            }
            let name = sites[pos].name.clone();
            if let Err(e) = save_sites(&sites) {
                return crate::core::error::CarbonError::internal(e).into_response();
            }
            let note = test_and_reload().unwrap_or_else(|e| e);
            crate::features::observability::activity::record(
                "sites",
                &format!("{action} site {name}"),
                "ok",
            );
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
                return crate::core::error::CarbonError::internal(e).into_response();
            }
            let note = test_and_reload().unwrap_or_else(|e| e);
            crate::features::observability::activity::record(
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
        _ => crate::core::error::CarbonError::bad_request("unknown action").into_response(),
    }
}

#[derive(Deserialize)]
pub struct UpdateSiteRulesBody {
    #[serde(default)]
    pub proxy_rules: Vec<ProxyRule>,
    #[serde(default)]
    pub websocket: bool,
    #[serde(default)]
    pub max_body_mb: u32,
    #[serde(default)]
    pub proxy_timeout_secs: u32,
}

pub async fn site_config(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    match load_sites().into_iter().find(|s| s.id == id) {
        Some(site) => {
            let file = config_file_name(&site.name);
            let dir = nginx_dir();
            let live = fs::read_to_string(dir.join(&file)).ok();
            Json(serde_json::json!({
                "id": site.id,
                "file": file,
                "dir": dir.to_string_lossy(),
                "config": live.unwrap_or_else(|| render_nginx_config(&site)),
            }))
        }
        None => Json(serde_json::json!({ "error": "site not found" })),
    }
}

#[derive(Deserialize)]
pub struct UpdateSiteConfigBody {
    pub config: String,
}

/// Saves a custom Nginx vhost file, runs `nginx -t` + reload when Nginx is
/// installed, and automatically reverts the previous file on syntax error (`WEB-U04`).
pub async fn update_site_config(
    AxumPath(id): AxumPath<String>,
    Json(body): Json<UpdateSiteConfigBody>,
) -> impl IntoResponse {
    if body.config.trim().is_empty() || body.config.len() > 128 * 1024 {
        return crate::core::error::CarbonError::bad_request(
            "config must be non-empty and under 128 KiB",
        )
        .into_response();
    }

    let result = tokio::task::spawn_blocking(move || -> Result<String, String> {
        let _lock = sites_lock();
        let _guard = _lock.lock().unwrap_or_else(|e| e.into_inner());
        let site = load_sites()
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| "site not found".to_string())?;
        let dir = nginx_dir();
        fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        let path = dir.join(config_file_name(&site.name));
        let prev = fs::read_to_string(&path).ok();

        crate::platform::paths::atomic_write(&path, &body.config).map_err(|e| e.to_string())?;

        if nginx_installed() {
            if let Err(e) = test_and_reload() {
                match prev {
                    Some(old) => {
                        let _ = crate::platform::paths::atomic_write(&path, old);
                    }
                    None => {
                        let _ = fs::remove_file(&path);
                    }
                }
                return Err(format!("{e} (reverted previous config)"));
            }
        }
        crate::features::observability::activity::record(
            "sites",
            &format!("updated nginx config for {}", site.name),
            "ok",
        );
        Ok(if nginx_installed() {
            "Config tested with nginx -t and reloaded".to_string()
        } else {
            "Config saved (nginx not installed on this host)".to_string()
        })
    })
    .await;

    match result {
        Ok(Ok(message)) => (
            StatusCode::OK,
            Json(serde_json::json!({ "ok": true, "message": message })),
        )
            .into_response(),
        Ok(Err(err)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": err })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": e.to_string() })),
        )
            .into_response(),
    }
}

/// Update a site's TLS material and (when the site is enabled) re-render the
/// vhost, run `nginx -t` and reload. Rolls back both the vhost file and the
/// registry entry if Nginx rejects the config. Used by ACME issuance/renewal.
pub fn apply_site_ssl(site_id: &str, cert_path: &str, key_path: &str) -> Result<String, String> {
    let _lock = sites_lock();
    let _guard = _lock.lock().unwrap_or_else(|e| e.into_inner());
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
            docroot: "/var/www/blog".into(),
            proxy_to: proxy.map(str::to_string),
            proxy_rules: Vec::new(),
            redirects: Vec::new(),
            websocket: false,
            max_body_mb: 0,
            proxy_timeout_secs: 0,
            force_https: true,
            hsts: false,
            cors_origin: None,
            gzip: false,
            spa_fallback: false,
            basic_auth_user: None,
            basic_auth_file: None,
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
    fn site_options_and_zip_edge_cases() {
        // Redirect target validation
        assert!(valid_redirect_target("https://example.com/new"));
        assert!(valid_redirect_target("/pricing"));
        assert!(!valid_redirect_target("javascript:alert(1)"));
        assert!(!valid_redirect_target("//evil.example"));
        assert!(!valid_redirect_target(
            "https://ok.com;\nadd_header X-Bad 1"
        ));
        // CORS origin validation
        assert!(valid_cors_origin("*"));
        assert!(valid_cors_origin("https://app.example.com"));
        assert!(!valid_cors_origin("https://bad.com; evil"));
        // Zip-Slip protection
        assert!(is_safe_zip_entry("dist/index.html"));
        assert!(is_safe_zip_entry("assets/app.js"));
        assert!(!is_safe_zip_entry("../etc/passwd"));
        assert!(!is_safe_zip_entry("/etc/shadow"));
        assert!(!is_safe_zip_entry("dist\\..\\evil"));
        assert!(!is_safe_zip_entry("C:/Windows/win.ini"));
        // HSTS only on SSL block; SPA fallback only on static
        let mut s = site(None, false);
        s.hsts = true;
        s.gzip = true;
        s.spa_fallback = true;
        s.redirects.push(RedirectRule {
            from: "/old".into(),
            to: "/new".into(),
            code: 301,
        });
        let http_cfg = render_nginx_config(&s);
        assert!(!http_cfg.contains("Strict-Transport-Security"));
        assert!(http_cfg.contains("gzip on;"));
        assert!(http_cfg.contains("try_files $uri $uri/ /index.html;"));
        assert!(http_cfg.contains("return 301 /new;"));
        let mut ssl_s = site(None, true);
        ssl_s.hsts = true;
        let ssl_cfg = render_nginx_config(&ssl_s);
        assert!(ssl_cfg.contains("Strict-Transport-Security"));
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
        assert!(cfg.contains("root /var/www/blog;"));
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
        assert!(cfg.contains("root /var/www/blog;"));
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
