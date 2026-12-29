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

use axum::{
    body::Bytes,
    extract::{Path as AxumPath, Query as AxumQuery},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use std::{
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
};

static SITES_LOCK: Mutex<()> = Mutex::new(());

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

fn default_true_site() -> bool {
    true
}

fn sites_path() -> PathBuf {
    crate::platform::paths::config_file("sites.json")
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
        .unwrap_or_else(crate::platform::paths::sites_root_dir)
}

use crate::core::time::now_secs;

pub(crate) fn load_sites() -> Vec<Site> {
    crate::store::state_db::load("sites", &sites_path()).unwrap_or_default()
}

fn save_sites(sites: &[Site]) -> Result<(), String> {
    crate::store::state_db::save("sites", &sites_path(), &sites.to_vec())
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
        || rest
            .chars()
            .any(|c| matches!(c, ';' | '{' | '}' | '"' | '\'' | '\\' | '#'))
        || rest.contains('/') && !rest.ends_with('/')
    {
        return false;
    }
    let authority = rest.trim_end_matches('/');
    if authority.is_empty() {
        return false;
    }
    // host[:port], or [ipv6][:port]. Bracketed hosts must be a real IPv6
    // literal — a blanket `starts_with('[')` bypass let `http://[x;}#]`
    // inject arbitrary nginx config through `proxy_pass`.
    let (host, port): (&str, Option<&str>) = if let Some(stripped) = authority.strip_prefix('[') {
        let Some(close) = stripped.find(']') else {
            return false;
        };
        let inside = &stripped[..close];
        if inside.parse::<std::net::Ipv6Addr>().is_err() {
            return false;
        }
        let after = &stripped[close + 1..];
        if after.is_empty() {
            (inside, None)
        } else if let Some(p) = after.strip_prefix(':') {
            (inside, Some(p))
        } else {
            return false;
        }
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') => (h, Some(p)),
            _ => (authority, None),
        }
    };
    if host.is_empty() {
        return false;
    }
    if let Some(p) = port {
        if p.parse::<u16>().map(|n| n == 0).unwrap_or(true) {
            return false;
        }
    }
    if authority.starts_with('[') {
        // Already validated as an IPv6 literal above.
        return true;
    }
    host.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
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
    // Paths are interpolated unescaped into nginx `root`/`ssl_certificate`
    // lines, so whitespace and nginx metacharacters are config injection.
    if trimmed
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, ';' | '{' | '}' | '"' | '\'' | '#' | '\\'))
    {
        return false;
    }
    // Note: `Path::is_absolute()` is false for "/x" on Windows, so use the
    // same leading-slash policy as the files module.
    let p = Path::new(trimmed);
    trimmed.starts_with('/')
        && !trimmed.contains("..")
        && crate::features::host::files::is_safe_path(p)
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
    out.push_str("    index index.html index.htm;\n");
    // WAF rules (rate limits, bad-bot/SQLi blocks) live in a server-context
    // include; `write_site_config` guarantees the file exists before any
    // vhost that references it is written.
    let _ = writeln!(
        out,
        "    include {};",
        crate::features::security::waf::rules_inc_path().to_string_lossy()
    );
    out.push('\n');
    let _ = writeln!(out, "    access_log {log_base}.access.log;");
    let _ = writeln!(out, "    error_log {log_base}.error.log;");
    if site.max_body_mb > 0 {
        let _ = writeln!(out, "    client_max_body_size {}m;", site.max_body_mb);
    }
    if site.gzip {
        out.push_str("    gzip on;\n");
        out.push_str("    gzip_types text/plain text/css application/json application/javascript text/xml application/xml image/svg+xml;\n");
    }
    if let Some(ref origin) = site.cors_origin {
        if !origin.trim().is_empty() {
            let _ = writeln!(
                out,
                "    add_header Access-Control-Allow-Origin \"{}\" always;",
                origin.trim()
            );
            out.push_str("    add_header Access-Control-Allow-Methods \"GET, POST, PUT, DELETE, OPTIONS\" always;\n");
            out.push_str("    add_header Access-Control-Allow-Headers \"Authorization, Content-Type\" always;\n");
        }
    }
    if let (Some(_), Some(ref htfile)) = (&site.basic_auth_user, &site.basic_auth_file) {
        out.push_str("    auth_basic \"Restricted\";\n");
        let _ = writeln!(out, "    auth_basic_user_file {htfile};");
    }
    if ssl {
        if let Some(ssl_cfg) = &site.ssl {
            let _ = writeln!(out, "    ssl_certificate {};", ssl_cfg.cert_path);
            let _ = writeln!(out, "    ssl_certificate_key {};", ssl_cfg.key_path);
            out.push_str("    ssl_protocols TLSv1.2 TLSv1.3;\n");
            out.push_str("    ssl_session_cache shared:SSL:10m;\n");
            if site.hsts {
                out.push_str("    add_header Strict-Transport-Security \"max-age=63072000; includeSubDomains\" always;\n");
            }
        }
    }
    for rd in &site.redirects {
        let _ = writeln!(
            out,
            "\n    location = {} {{\n        return {} {};\n    }}",
            rd.from, rd.code, rd.to
        );
    }
    // Keep ACME HTTP-01 reachable on proxy sites too: serve the challenge
    // directory from the docroot before proxying everything else.
    if site.proxy_to.is_some() || !site.proxy_rules.is_empty() {
        out.push_str("\n    location ^~ /.well-known/acme-challenge/ {\n");
        let _ = writeln!(out, "        root {};", site.docroot);
        out.push_str("        default_type text/plain;\n    }\n");
    }
    for rule in &site.proxy_rules {
        let _ = writeln!(out, "\n    location {} {{", rule.path);
        let _ = writeln!(out, "        proxy_pass {};", rule.upstream);
        out.push_str("        proxy_http_version 1.1;\n");
        out.push_str("        proxy_set_header Host $host;\n");
        out.push_str("        proxy_set_header X-Real-IP $remote_addr;\n");
        out.push_str("        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;\n");
        out.push_str("        proxy_set_header X-Forwarded-Proto $scheme;\n");
        if rule.websocket {
            out.push_str("        proxy_set_header Upgrade $http_upgrade;\n");
            out.push_str("        proxy_set_header Connection \"upgrade\";\n");
        }
        if site.proxy_timeout_secs > 0 {
            let _ = writeln!(
                out,
                "        proxy_read_timeout {}s;",
                site.proxy_timeout_secs
            );
            let _ = writeln!(
                out,
                "        proxy_send_timeout {}s;",
                site.proxy_timeout_secs
            );
        }
        out.push_str("    }\n");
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
            if site.websocket {
                out.push_str("        proxy_set_header Upgrade $http_upgrade;\n");
                out.push_str("        proxy_set_header Connection \"upgrade\";\n");
            }
            if site.proxy_timeout_secs > 0 {
                let _ = writeln!(
                    out,
                    "        proxy_read_timeout {}s;",
                    site.proxy_timeout_secs
                );
                let _ = writeln!(
                    out,
                    "        proxy_send_timeout {}s;",
                    site.proxy_timeout_secs
                );
            }
        }
        None => {
            if site.spa_fallback {
                out.push_str("        try_files $uri $uri/ /index.html;\n");
            } else {
                out.push_str("        try_files $uri $uri/ =404;\n");
            }
        }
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
    if site.ssl.is_some() && site.force_https {
        let domains = site.domains.join(" ");
        out.push_str("server {\n    listen 80;\n    listen [::]:80;\n");
        let _ = writeln!(out, "    server_name {domains};");
        out.push_str(
            "    location / {\n        return 301 https://$host$request_uri;\n    }\n}\n\n",
        );
        render_server_block(&mut out, site, true);
    } else if site.ssl.is_some() {
        render_server_block(&mut out, site, false);
        out.push('\n');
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

/// Reload nginx, trying every mechanism available on this host. `nginx -s
/// reload` works wherever a master process is running (systemd hosts and
/// containers alike); `systemctl reload` covers hosts where the pid file
/// moved. The previous order (systemctl first, spawn-failure fallback)
/// never reached `nginx -s reload` on systemd-less containers because
/// systemctl *runs* and exits non-zero with a bus error.
pub(crate) fn reload_nginx() -> Result<(), String> {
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
    reload_nginx()?;
    Ok("nginx reloaded".to_string())
}

fn write_site_config(site: &Site) -> Result<(), String> {
    let dir = nginx_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    // Vhosts include the WAF rules file; guarantee both WAF files exist
    // (rendered from the current WAF config) before any vhost referencing
    // them is written, otherwise `nginx -t` fails on the missing include
    // or on undefined WAF variables.
    crate::features::security::waf::ensure_waf_files();
    let path = dir.join(config_file_name(&site.name));
    crate::platform::paths::atomic_write(&path, render_nginx_config(site))
        .map_err(|e| e.to_string())?;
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
    let _guard = SITES_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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
    let _ = fs::remove_file(nginx_dir().join(config_file_name(name)));
}

/// Delete a site by id (registry + vhost file + reload). Used by preview
/// teardown (DEP-04) where the site is ephemeral.
pub fn delete_site_by_id(id: &str) -> Result<String, String> {
    let _guard = SITES_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "at least one domain is required" })),
        )
            .into_response();
    }
    if domains.len() > 32 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "at most 32 domains per site" })),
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
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e })),
                )
                    .into_response();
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
        _ => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "unknown action" })),
        )
            .into_response(),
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
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "config must be non-empty and under 128 KiB" })),
        )
            .into_response();
    }

    let result = tokio::task::spawn_blocking(move || -> Result<String, String> {
        let _guard = SITES_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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
