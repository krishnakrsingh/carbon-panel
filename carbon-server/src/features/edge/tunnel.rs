use axum::{extract::Query, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use std::{fs, process::Command};

/// Path to the persisted Cloudflare Tunnel config (`<config-dir>/cloudflare.json`).
fn cf_config_path() -> std::path::PathBuf {
    crate::platform::paths::config_file("cloudflare.json")
}

#[derive(Clone, Serialize, Deserialize)]
pub struct CloudflareConfig {
    pub account_id: String,
    pub zone_id: String,
    pub zone_name: String,
    pub tunnel_id: String,
    pub api_token: String,
}

#[derive(Deserialize)]
pub struct PublishRequest {
    pub subdomain: String,
    pub service: String,
    pub protect_access: Option<bool>,
    pub allow_email: Option<String>,
}

#[derive(Deserialize)]
pub struct DeleteRouteQuery {
    pub hostname: String,
}

#[derive(Deserialize)]
pub struct DiscoverRequest {
    pub api_token: String,
}

#[derive(Deserialize)]
pub struct BootstrapRequest {
    pub api_token: String,
    pub account_id: String,
    pub zone_id: String,
    pub zone_name: String,
    #[serde(default)]
    pub tunnel_id: Option<String>,
    #[serde(default)]
    pub tunnel_name: Option<String>,
    #[serde(default)]
    pub expose_panel: Option<bool>,
    #[serde(default)]
    pub allow_email: Option<String>,
}

#[derive(Deserialize)]
pub struct QuickTunnelRequest {
    pub service: String,
}

#[derive(Clone, Serialize)]
pub struct QuickTunnelEntry {
    pub id: String,
    pub service: String,
    pub url: String,
    pub pid: u32,
    pub created_epoch: u64,
}

struct QuickTunnelProcess {
    entry: QuickTunnelEntry,
    child: std::process::Child,
}

static QUICK_TUNNELS: std::sync::OnceLock<std::sync::Mutex<Vec<QuickTunnelProcess>>> =
    std::sync::OnceLock::new();

fn quick_store() -> &'static std::sync::Mutex<Vec<QuickTunnelProcess>> {
    QUICK_TUNNELS.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

/// Extract an assigned `https://*.trycloudflare.com` URL from cloudflared output.
pub fn parse_trycloudflare_url(line: &str) -> Option<String> {
    for tok in line.split_whitespace() {
        let cleaned = tok.trim_matches(|c: char| matches!(c, '|' | '"' | '\'' | ',' | ')' | '('));
        if cleaned.starts_with("https://") && cleaned.contains(".trycloudflare.com") {
            return Some(cleaned.trim_end_matches('/').to_string());
        }
    }
    None
}

/// Translate Cloudflare HTTP errors into actionable token-permission hints.
pub fn cf_permission_hint(err: &str) -> String {
    if err.contains("403") || err.contains("401") {
        format!("{err} — ensure the API token has Account:Cloudflare Tunnel:Edit, Zone:DNS:Edit (and optional Account:Access:Apps and Policies:Edit).")
    } else {
        err.to_string()
    }
}

fn cf_token_request(
    api_token: &str,
    method: &str,
    path: &str,
    body: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let tmp = CloudflareConfig {
        account_id: String::new(),
        zone_id: String::new(),
        zone_name: String::new(),
        tunnel_id: String::new(),
        api_token: api_token.trim().to_string(),
    };
    cf_request(&tmp, method, path, body)
}

pub(crate) fn load_cf_config() -> Option<CloudflareConfig> {
    crate::store::state_db::load("cloudflare", &cf_config_path())
}

fn save_cf_config(cfg: &CloudflareConfig) -> Result<(), String> {
    crate::store::state_db::save("cloudflare", &cf_config_path(), cfg)
}

pub(crate) fn cf_request(
    cfg: &CloudflareConfig,
    method: &str,
    path: &str,
    body: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    use std::io::Write;
    use std::process::Stdio;

    // Overridable for local/mock testing (mirrors CARBON_ACME_DIRECTORY);
    // production default is the real Cloudflare API.
    let base = std::env::var("CARBON_CLOUDFLARE_API_BASE")
        .ok()
        .map(|v| v.trim().trim_end_matches('/').to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "https://api.cloudflare.com/client/v4".to_string());
    let url = format!("{base}{path}");
    let mut args = vec![
        "-sS".to_string(),
        "--max-time".to_string(),
        "15".to_string(),
        "-X".to_string(),
        method.to_string(),
        "--config".to_string(),
        "-".to_string(),
        "-w".to_string(),
        "\n%{http_code}".to_string(),
        url,
    ];
    let mut stdin_cfg = format!("header = \"Authorization: Bearer {}\"\n", cfg.api_token);
    if let Some(v) = body {
        let json_str = serde_json::to_string(&v).map_err(|e| e.to_string())?;
        stdin_cfg.push_str("header = \"Content-Type: application/json\"\n");
        args.push("--data-binary".to_string());
        args.push(json_str);
    }

    let mut child = Command::new("curl")
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to invoke curl: {e}"))?;

    if let Some(mut sin) = child.stdin.take() {
        sin.write_all(stdin_cfg.as_bytes())
            .map_err(|e| format!("curl stdin write failed: {e}"))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("curl wait failed: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "curl failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let raw = String::from_utf8_lossy(&out.stdout);
    let (body_txt, code_txt) = raw.rsplit_once('\n').unwrap_or((&raw, "500"));
    let code: u16 = code_txt.trim().parse().unwrap_or(500);
    if code >= 400 {
        return Err(format!("Cloudflare HTTP {code}: {}", body_txt.trim()));
    }
    serde_json::from_str::<serde_json::Value>(body_txt)
        .map_err(|e| format!("invalid Cloudflare JSON: {e}"))
}

fn cloudflared_active() -> String {
    Command::new("systemctl")
        .args(["is-active", "cloudflared"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string())
}

pub async fn get_config_status() -> Json<serde_json::Value> {
    let status = cloudflared_active();
    match load_cf_config() {
        Some(cfg) => Json(serde_json::json!({
            "configured": true,
            "cloudflared": status,
            "account_id": cfg.account_id,
            "zone_id": cfg.zone_id,
            "zone_name": cfg.zone_name,
            "tunnel_id": cfg.tunnel_id,
            "has_token": !cfg.api_token.is_empty()
        })),
        None => Json(serde_json::json!({ "configured": false, "cloudflared": status })),
    }
}

pub async fn save_config(Json(mut cfg): Json<CloudflareConfig>) -> impl IntoResponse {
    // Empty token means "keep the stored one": the status endpoint never
    // returns the secret, so the Settings form always submits it blank.
    if cfg.api_token.is_empty() {
        if let Some(old) = load_cf_config() {
            cfg.api_token = old.api_token;
        }
    }
    if cfg.account_id.is_empty()
        || cfg.zone_id.is_empty()
        || cfg.zone_name.is_empty()
        || cfg.tunnel_id.is_empty()
        || cfg.api_token.is_empty()
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "all Cloudflare fields are required" })),
        )
            .into_response();
    }
    match save_cf_config(&cfg) {
        Ok(_) => (
            StatusCode::OK,
            Json(serde_json::json!({ "status": "saved", "zone_name": cfg.zone_name })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn test_connection() -> impl IntoResponse {
    let Some(cfg) = load_cf_config() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Cloudflare not configured yet" })),
        )
            .into_response();
    };
    let res = tokio::task::spawn_blocking(move || {
        let tun = cf_request(
            &cfg,
            "GET",
            &format!("/accounts/{}/cfd_tunnel/{}", cfg.account_id, cfg.tunnel_id),
            None,
        )?;
        let status = tun
            .pointer("/result/status")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        let name = tun
            .pointer("/result/name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let conns = tun
            .pointer("/result/connections")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        Ok::<_, String>((name, status, conns))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));

    match res {
        Ok((name, status, conns)) => (StatusCode::OK, Json(serde_json::json!({ "ok": true, "tunnel_name": name, "tunnel_status": status, "connections": conns }))).into_response(),
        Err(e) => (StatusCode::BAD_GATEWAY, Json(serde_json::json!({ "ok": false, "error": e }))).into_response(),
    }
}

pub async fn list_routes() -> impl IntoResponse {
    let Some(cfg) = load_cf_config() else {
        return (StatusCode::OK, Json(serde_json::json!({ "configured": false, "cloudflared": cloudflared_active(), "routes": [] }))).into_response();
    };
    let cf = cfg.clone();
    let res = tokio::task::spawn_blocking(move || {
        let path = format!(
            "/accounts/{}/cfd_tunnel/{}/configurations",
            cf.account_id, cf.tunnel_id
        );
        let data = cf_request(&cf, "GET", &path, None)?;
        let ingress = data
            .pointer("/result/config/ingress")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let routes: Vec<serde_json::Value> = ingress
            .into_iter()
            .filter(|r| r.get("hostname").is_some())
            .collect();
        let tun = cf_request(
            &cf,
            "GET",
            &format!("/accounts/{}/cfd_tunnel/{}", cf.account_id, cf.tunnel_id),
            None,
        )
        .ok();
        let tunnel_status = tun
            .as_ref()
            .and_then(|t| t.pointer("/result/status"))
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        let conns = tun
            .as_ref()
            .and_then(|t| t.pointer("/result/connections"))
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        Ok::<_, String>((routes, tunnel_status, conns))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));

    match res {
        Ok((routes, tunnel_status, conns)) => (StatusCode::OK, Json(serde_json::json!({
            "configured": true, "cloudflared": cloudflared_active(), "tunnel_status": tunnel_status,
            "connections": conns, "zone_name": cfg.zone_name, "routes": routes
        }))).into_response(),
        Err(e) => (StatusCode::BAD_GATEWAY, Json(serde_json::json!({ "error": e }))).into_response(),
    }
}

pub async fn publish_route(Json(req): Json<PublishRequest>) -> impl IntoResponse {
    let Some(cfg) = load_cf_config() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Cloudflare not configured in Settings yet" })),
        )
            .into_response();
    };
    let sub = req.subdomain.trim().trim_matches('.').to_ascii_lowercase();
    if sub.is_empty() || !sub.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid subdomain" })),
        )
            .into_response();
    }
    let service = req.service.trim().to_string();
    if !service.starts_with("http://") && !service.starts_with("https://") {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "service must start with http:// or https://" })),
        )
            .into_response();
    }
    let hostname = format!("{sub}.{}", cfg.zone_name);
    let protect = req.protect_access.unwrap_or(true);
    let allow_email = req.allow_email.unwrap_or_default().trim().to_string();
    let h_clone = hostname.clone();
    let res = tokio::task::spawn_blocking(move || {
        let cfg_path = format!("/accounts/{}/cfd_tunnel/{}/configurations", cfg.account_id, cfg.tunnel_id);
        let cur = cf_request(&cfg, "GET", &cfg_path, None)?;
        let mut ingress = cur.pointer("/result/config/ingress").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        ingress.retain(|r| r.get("hostname").and_then(|h| h.as_str()) != Some(&h_clone) && r.get("hostname").is_some());
        ingress.push(serde_json::json!({ "hostname": h_clone, "service": service, "originRequest": {} }));
        ingress.push(serde_json::json!({ "service": "http_status:404" }));
        cf_request(&cfg, "PUT", &cfg_path, Some(serde_json::json!({ "config": { "ingress": ingress } })))?;

        let dns_target = format!("{}.cfargotunnel.com", cfg.tunnel_id);
        let existing_dns = cf_request(&cfg, "GET", &format!("/zones/{}/dns_records?name={}", cfg.zone_id, h_clone), None)?;
        let has_record = existing_dns.pointer("/result").and_then(|v| v.as_array()).map(|a| !a.is_empty()).unwrap_or(false);
        if !has_record {
            cf_request(&cfg, "POST", &format!("/zones/{}/dns_records", cfg.zone_id), Some(serde_json::json!({
                "type": "CNAME", "name": sub, "content": dns_target, "proxied": true, "ttl": 1
            })))?;
        }

        let mut access_enabled = false;
        if protect && !allow_email.is_empty() {
            let idps = cf_request(&cfg, "GET", &format!("/accounts/{}/access/identity_providers", cfg.account_id), None)?;
            if let Some(idp_id) = idps.pointer("/result").and_then(|v| v.as_array()).and_then(|arr| arr.iter().find(|i| i.get("type").and_then(|t| t.as_str()) == Some("onetimepin"))).and_then(|i| i.get("id")).and_then(|v| v.as_str()).map(|s| s.to_string()) {
                let pol = cf_request(&cfg, "POST", &format!("/accounts/{}/access/policies", cfg.account_id), Some(serde_json::json!({
                    "name": format!("Allow {h_clone}"), "decision": "allow",
                    "include": [{ "email": { "email": allow_email } }], "session_duration": "24h"
                })))?;
                if let Some(pol_id) = pol.pointer("/result/id").and_then(|v| v.as_str()) {
                    let _ = cf_request(&cfg, "POST", &format!("/accounts/{}/access/apps", cfg.account_id), Some(serde_json::json!({
                        "name": h_clone, "domain": h_clone, "type": "self_hosted",
                        "session_duration": "24h", "allowed_idps": [idp_id],
                        "auto_redirect_to_identity": true, "policies": [pol_id]
                    })));
                    access_enabled = true;
                }
            }
        }
        Ok::<_, String>((h_clone, access_enabled))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));

    match res {
        Ok((host, access)) => (StatusCode::OK, Json(serde_json::json!({ "status": "published", "url": format!("https://{host}"), "hostname": host, "access_protected": access }))).into_response(),
        Err(e) => (StatusCode::BAD_GATEWAY, Json(serde_json::json!({ "error": e }))).into_response(),
    }
}

pub async fn delete_route(Query(q): Query<DeleteRouteQuery>) -> impl IntoResponse {
    let Some(cfg) = load_cf_config() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Cloudflare not configured" })),
        )
            .into_response();
    };
    let hostname = q.hostname.trim().to_ascii_lowercase();
    let h_clone = hostname.clone();
    let res = tokio::task::spawn_blocking(move || {
        let cfg_path = format!(
            "/accounts/{}/cfd_tunnel/{}/configurations",
            cfg.account_id, cfg.tunnel_id
        );
        let cur = cf_request(&cfg, "GET", &cfg_path, None)?;
        let mut ingress = cur
            .pointer("/result/config/ingress")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        ingress.retain(|r| {
            r.get("hostname").and_then(|h| h.as_str()) != Some(&h_clone)
                && r.get("hostname").is_some()
        });
        ingress.push(serde_json::json!({ "service": "http_status:404" }));
        cf_request(
            &cfg,
            "PUT",
            &cfg_path,
            Some(serde_json::json!({ "config": { "ingress": ingress } })),
        )?;
        if let Ok(dns) = cf_request(
            &cfg,
            "GET",
            &format!("/zones/{}/dns_records?name={}", cfg.zone_id, h_clone),
            None,
        ) {
            if let Some(arr) = dns.pointer("/result").and_then(|v| v.as_array()) {
                for rec in arr {
                    if let Some(id) = rec.get("id").and_then(|v| v.as_str()) {
                        let _ = cf_request(
                            &cfg,
                            "DELETE",
                            &format!("/zones/{}/dns_records/{}", cfg.zone_id, id),
                            None,
                        );
                    }
                }
            }
        }
        Ok::<_, String>(())
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));

    match res {
        Ok(_) => (
            StatusCode::OK,
            Json(serde_json::json!({ "status": "deleted", "hostname": hostname })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// `POST /api/tunnels/discover` — 1-token onboarding: auto-discovers
/// Cloudflare accounts, zones, and existing tunnels without making the user
/// copy 4 separate IDs.
pub async fn discover(Json(req): Json<DiscoverRequest>) -> impl IntoResponse {
    let token = req.api_token.trim().to_string();
    if token.len() < 16 || token.contains(char::is_whitespace) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "a valid Cloudflare API token is required" })),
        )
            .into_response();
    }
    let res = tokio::task::spawn_blocking(move || {
        let accts_raw = cf_token_request(&token, "GET", "/accounts?per_page=20", None)
            .map_err(|e| cf_permission_hint(&e))?;
        let accounts: Vec<serde_json::Value> = accts_raw
            .pointer("/result")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|a| {
                serde_json::json!({
                    "id": a.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                    "name": a.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                })
            })
            .collect();

        let zones_raw = cf_token_request(&token, "GET", "/zones?per_page=50", None)
            .map_err(|e| cf_permission_hint(&e))?;
        let zones: Vec<serde_json::Value> = zones_raw
            .pointer("/result")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|z| {
                serde_json::json!({
                    "id": z.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                    "name": z.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                    "account_id": z.pointer("/account/id").and_then(|v| v.as_str()).unwrap_or(""),
                })
            })
            .collect();

        let mut tunnels: Vec<serde_json::Value> = Vec::new();
        if let Some(aid) = accounts
            .first()
            .and_then(|a| a.get("id"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            if let Ok(t_raw) = cf_token_request(
                &token,
                "GET",
                &format!("/accounts/{aid}/cfd_tunnel?is_deleted=false"),
                None,
            ) {
                for t in t_raw
                    .pointer("/result")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default()
                {
                    tunnels.push(serde_json::json!({
                        "id": t.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                        "name": t.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                        "status": t.get("status").and_then(|v| v.as_str()).unwrap_or("unknown"),
                    }));
                }
            }
        }
        Ok::<_, String>(serde_json::json!({
            "accounts": accounts,
            "zones": zones,
            "tunnels": tunnels,
        }))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));

    match res {
        Ok(data) => (StatusCode::OK, Json(data)).into_response(),
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// Extract the expected lowercase SHA-256 hex digest for a release asset
/// from GitHub's `/releases/latest` JSON payload (`digest: "sha256:..."`).
pub fn extract_asset_sha256(release_json: &serde_json::Value, asset_name: &str) -> Option<String> {
    let assets = release_json.get("assets")?.as_array()?;
    let asset = assets
        .iter()
        .find(|a| a.get("name").and_then(|n| n.as_str()) == Some(asset_name))?;
    let digest = asset.get("digest")?.as_str()?;
    let hex_part = digest.strip_prefix("sha256:")?.trim().to_ascii_lowercase();
    if hex_part.len() == 64 && hex_part.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(hex_part)
    } else {
        None
    }
}

fn ensure_cloudflared_installed() -> Result<(), String> {
    if Command::new("cloudflared")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
    {
        return Ok(());
    }
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => return Err(format!("unsupported arch for cloudflared: {other}")),
    };
    let asset_name = format!("cloudflared-linux-{arch}");
    let meta_out = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "15",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: carbon-panel",
            "https://api.github.com/repos/cloudflare/cloudflared/releases/latest",
        ])
        .output()
        .map_err(|e| format!("failed to fetch cloudflared release metadata: {e}"))?;
    if !meta_out.status.success() {
        return Err("failed to fetch cloudflared release metadata for SHA-256 verification".into());
    }
    let meta_json: serde_json::Value = serde_json::from_slice(&meta_out.stdout)
        .map_err(|e| format!("invalid cloudflared release metadata JSON: {e}"))?;
    let expected_sha = extract_asset_sha256(&meta_json, &asset_name)
        .ok_or_else(|| format!("missing SHA-256 digest for {asset_name}; aborting install"))?;

    let bin_url =
        format!("https://github.com/cloudflare/cloudflared/releases/latest/download/{asset_name}");
    let tmp = "/tmp/cloudflared.carbon.download";
    let dl = Command::new("curl")
        .args(["-fsSL", "--retry", "3", "-o", tmp, &bin_url])
        .output()
        .map_err(|e| format!("failed to download cloudflared: {e}"))?;
    if !dl.status.success() {
        let _ = fs::remove_file(tmp);
        return Err(format!(
            "cloudflared download failed: {}",
            String::from_utf8_lossy(&dl.stderr).trim()
        ));
    }

    let bytes = fs::read(tmp).map_err(|e| {
        let _ = fs::remove_file(tmp);
        format!("failed to read downloaded cloudflared: {e}")
    })?;
    use sha2::{Digest, Sha256};
    let actual_sha = hex::encode(Sha256::digest(&bytes));
    if !crate::features::identity::auth::constant_time_eq(
        actual_sha.as_bytes(),
        expected_sha.as_bytes(),
    ) {
        let _ = fs::remove_file(tmp);
        return Err(format!(
            "cloudflared SHA-256 mismatch (expected {expected_sha}, got {actual_sha}); aborting install"
        ));
    }

    let install = Command::new("install")
        .args(["-m", "0755", tmp, "/usr/local/bin/cloudflared"])
        .output()
        .map_err(|e| format!("failed to install cloudflared: {e}"))?;
    let _ = fs::remove_file(tmp);
    if !install.status.success() {
        return Err(format!(
            "cloudflared install failed: {}",
            String::from_utf8_lossy(&install.stderr).trim()
        ));
    }
    Ok(())
}

/// Core 1-click bootstrap reused by REST and MCP (`tunnel_bootstrap`).
pub fn bootstrap_blocking(req: BootstrapRequest) -> Result<serde_json::Value, String> {
    let token = req.api_token.trim().to_string();
    let account_id = req.account_id.trim().to_string();
    let zone_id = req.zone_id.trim().to_string();
    let zone_name = req.zone_name.trim().to_ascii_lowercase();
    if token.is_empty() || account_id.is_empty() || zone_id.is_empty() || zone_name.is_empty() {
        return Err("api_token, account_id, zone_id, and zone_name are required".to_string());
    }

    ensure_cloudflared_installed()?;

    let tunnel_id = if let Some(tid) = req
        .tunnel_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        tid.to_string()
    } else {
        let tname = req
            .tunnel_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("carbon-panel");
        let created = cf_token_request(
            &token,
            "POST",
            &format!("/accounts/{account_id}/cfd_tunnel"),
            Some(serde_json::json!({
                "name": tname,
                "config_src": "cloudflare",
            })),
        )
        .map_err(|e| cf_permission_hint(&e))?;
        created
            .pointer("/result/id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "Cloudflare did not return a tunnel id".to_string())?
            .to_string()
    };

    let run_token_raw = cf_token_request(
        &token,
        "GET",
        &format!("/accounts/{account_id}/cfd_tunnel/{tunnel_id}/token"),
        None,
    )
    .map_err(|e| cf_permission_hint(&e))?;
    let run_token = run_token_raw
        .pointer("/result")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Cloudflare did not return a tunnel run token".to_string())?;

    // Write tunnel run token to a 0600 env file (never in systemd ExecStart argv).
    let env_path = crate::platform::paths::config_file("cloudflared.env");
    crate::platform::paths::atomic_write(&env_path, format!("TUNNEL_TOKEN={run_token}\n"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&env_path, fs::Permissions::from_mode(0o600));
    }

    let unit = format!(
        "[Unit]\nDescription=Cloudflare Tunnel (Carbon Panel)\nAfter=network-online.target\nWants=network-online.target\n\n[Service]\nType=simple\nEnvironmentFile={}\nExecStart=/usr/local/bin/cloudflared tunnel --no-autoupdate run\nRestart=on-failure\nRestartSec=3\n\n[Install]\nWantedBy=multi-user.target\n",
        env_path.display()
    );
    crate::platform::paths::atomic_write(
        std::path::Path::new("/etc/systemd/system/cloudflared.service"),
        unit,
    )?;
    let _ = Command::new("systemctl").args(["daemon-reload"]).status();
    let _ = Command::new("systemctl")
        .args(["enable", "--now", "cloudflared"])
        .status();

    let cf_cfg = CloudflareConfig {
        account_id: account_id.clone(),
        zone_id: zone_id.clone(),
        zone_name: zone_name.clone(),
        tunnel_id: tunnel_id.clone(),
        api_token: token,
    };
    save_cf_config(&cf_cfg)?;

    let mut panel_url: Option<String> = None;
    if req.expose_panel.unwrap_or(false) {
        let host = format!("panel.{zone_name}");
        let cfg_path = format!("/accounts/{account_id}/cfd_tunnel/{tunnel_id}/configurations");
        let ingress = serde_json::json!([
            { "hostname": host, "service": "http://127.0.0.1:18080", "originRequest": {} },
            { "service": "http_status:404" }
        ]);
        let _ = cf_request(
            &cf_cfg,
            "PUT",
            &cfg_path,
            Some(serde_json::json!({ "config": { "ingress": ingress } })),
        );
        let _ = cf_request(
            &cf_cfg,
            "POST",
            &format!("/zones/{zone_id}/dns_records"),
            Some(serde_json::json!({
                "type": "CNAME",
                "name": "panel",
                "content": format!("{tunnel_id}.cfargotunnel.com"),
                "proxied": true,
                "ttl": 1
            })),
        );
        if let Some(email) = req
            .allow_email
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Ok(idps) = cf_request(
                &cf_cfg,
                "GET",
                &format!("/accounts/{account_id}/access/identity_providers"),
                None,
            ) {
                if let Some(idp_id) = idps
                    .pointer("/result")
                    .and_then(|v| v.as_array())
                    .and_then(|arr| {
                        arr.iter()
                            .find(|i| i.get("type").and_then(|t| t.as_str()) == Some("onetimepin"))
                    })
                    .and_then(|i| i.get("id"))
                    .and_then(|v| v.as_str())
                {
                    if let Ok(pol) = cf_request(
                        &cf_cfg,
                        "POST",
                        &format!("/accounts/{account_id}/access/policies"),
                        Some(serde_json::json!({
                            "name": format!("Allow {host}"),
                            "decision": "allow",
                            "include": [{ "email": { "email": email } }],
                            "session_duration": "24h"
                        })),
                    ) {
                        if let Some(pol_id) = pol.pointer("/result/id").and_then(|v| v.as_str()) {
                            let _ = cf_request(
                                &cf_cfg,
                                "POST",
                                &format!("/accounts/{account_id}/access/apps"),
                                Some(serde_json::json!({
                                    "name": host,
                                    "domain": host,
                                    "type": "self_hosted",
                                    "session_duration": "24h",
                                    "allowed_idps": [idp_id],
                                    "auto_redirect_to_identity": true,
                                    "policies": [pol_id]
                                })),
                            );
                        }
                    }
                }
            }
        }
        panel_url = Some(format!("https://{host}"));
    }

    crate::features::observability::activity::record(
        "tunnel.bootstrap",
        &format!("bootstrapped cloudflared tunnel {tunnel_id} on {zone_name}"),
        "ok",
    );
    Ok(serde_json::json!({
        "status": "ok",
        "tunnel_id": tunnel_id,
        "zone_name": zone_name,
        "cloudflared": cloudflared_active(),
        "panel_url": panel_url,
    }))
}

/// `POST /api/tunnels/bootstrap` — 1-click install `cloudflared`, create/reuse
/// tunnel, configure `0600` systemd unit, and optionally expose the panel.
pub async fn bootstrap(
    axum::extract::State(auth): axum::extract::State<crate::features::identity::auth::AuthState>,
    Json(req): Json<BootstrapRequest>,
) -> impl IntoResponse {
    let res = tokio::task::spawn_blocking(move || bootstrap_blocking(req))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(data) => {
            let mut cfg = auth
                .config
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            cfg.cloudflare_enabled = true;
            if let Some(pu) = data.get("panel_url").and_then(|v| v.as_str()) {
                cfg.public_url = Some(pu.to_string());
            }
            if crate::features::identity::auth::save_config(&cfg).is_ok() {
                *auth.config.lock().unwrap_or_else(|e| e.into_inner()) = cfg;
            }
            (StatusCode::OK, Json(data)).into_response()
        }
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// `GET /api/tunnels/quick` — list active ephemeral `trycloudflare.com` tunnels.
pub async fn list_quick_tunnels() -> impl IntoResponse {
    let mut store = quick_store().lock().unwrap_or_else(|e| e.into_inner());
    store.retain_mut(|p| matches!(p.child.try_wait(), Ok(None)));
    let list: Vec<QuickTunnelEntry> = store.iter().map(|p| p.entry.clone()).collect();
    Json(list)
}

/// `POST /api/tunnels/quick` — spawn a temporary zero-account preview URL.
pub async fn start_quick_tunnel(Json(req): Json<QuickTunnelRequest>) -> impl IntoResponse {
    let service = req.service.trim().to_string();
    if !crate::features::sites::vhosts::is_valid_proxy_target(&service) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "service must be a valid http:// or https:// URL" })),
        )
            .into_response();
    }
    {
        let mut store = quick_store().lock().unwrap_or_else(|e| e.into_inner());
        store.retain_mut(|p| matches!(p.child.try_wait(), Ok(None)));
        if store.len() >= 3 {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(serde_json::json!({ "error": "max 3 active quick tunnels" })),
            )
                .into_response();
        }
    }

    let res = tokio::task::spawn_blocking(move || {
        use std::io::{BufRead, BufReader};
        use std::process::Stdio;
        let mut child = Command::new("cloudflared")
            .args(["tunnel", "--no-autoupdate", "--url", &service])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("failed to spawn cloudflared (is it installed?): {e}"))?;

        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| "missing cloudflared stderr".to_string())?;
        let reader = BufReader::new(stderr);
        let mut found_url: Option<String> = None;
        for line in reader.lines().take(60).flatten() {
            if let Some(u) = parse_trycloudflare_url(&line) {
                found_url = Some(u);
                break;
            }
        }
        let Some(url) = found_url else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("cloudflared did not report a trycloudflare.com URL".to_string());
        };
        let pid = child.id();
        let entry = QuickTunnelEntry {
            id: crate::features::identity::auth::random_hex(6),
            service,
            url,
            pid,
            created_epoch: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        };
        quick_store()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(QuickTunnelProcess {
                entry: entry.clone(),
                child,
            });
        crate::features::observability::activity::record("tunnel.quick.start", &entry.url, "ok");
        Ok::<_, String>(entry)
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));

    match res {
        Ok(entry) => (StatusCode::OK, Json(entry)).into_response(),
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// `DELETE /api/tunnels/quick/{id}` — terminate a temporary quick tunnel.
pub async fn stop_quick_tunnel(
    axum::extract::Path(id): axum::extract::Path<String>,
) -> impl IntoResponse {
    let mut store = quick_store().lock().unwrap_or_else(|e| e.into_inner());
    let Some(idx) = store.iter().position(|p| p.entry.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "quick tunnel not found" })),
        )
            .into_response();
    };
    let mut proc = store.remove(idx);
    let _ = proc.child.kill();
    let _ = proc.child.wait();
    crate::features::observability::activity::record("tunnel.quick.stop", &proc.entry.url, "ok");
    (
        StatusCode::OK,
        Json(serde_json::json!({ "status": "stopped", "id": id })),
    )
        .into_response()
}

// ---------- Cloudflare DNS Zone Record Editor (WEB-U09) ----------

fn valid_dns_type(t: &str) -> bool {
    matches!(t, "A" | "AAAA" | "CNAME" | "TXT" | "MX")
}

#[derive(Deserialize)]
pub struct DnsRecordBody {
    pub rtype: String,
    pub name: String,
    pub content: String,
    #[serde(default = "default_ttl")]
    pub ttl: u32,
    #[serde(default)]
    pub proxied: bool,
    #[serde(default)]
    pub priority: Option<u16>,
}

fn default_ttl() -> u32 {
    1 // automatic
}

pub async fn list_dns_records() -> impl IntoResponse {
    let Some(cfg) = load_cf_config() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Cloudflare API is not configured" })),
        )
            .into_response();
    };
    let res = tokio::task::spawn_blocking(move || {
        cf_request(
            &cfg,
            "GET",
            &format!("/zones/{}/dns_records?per_page=100", cfg.zone_id),
            None,
        )
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(v) => {
            let records = v
                .get("result")
                .cloned()
                .unwrap_or_else(|| serde_json::json!([]));
            Json(serde_json::json!({ "records": records })).into_response()
        }
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": cf_permission_hint(&e) })),
        )
            .into_response(),
    }
}

pub async fn create_dns_record(Json(body): Json<DnsRecordBody>) -> impl IntoResponse {
    let rtype = body.rtype.trim().to_ascii_uppercase();
    if !valid_dns_type(&rtype) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "type must be A, AAAA, CNAME, TXT, or MX" })),
        )
            .into_response();
    }
    if body.name.trim().is_empty() || body.content.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "name and content are required" })),
        )
            .into_response();
    }
    let Some(cfg) = load_cf_config() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Cloudflare API is not configured" })),
        )
            .into_response();
    };
    let mut payload = serde_json::json!({
        "type": rtype,
        "name": body.name.trim(),
        "content": body.content.trim(),
        "ttl": body.ttl,
    });
    if matches!(rtype.as_str(), "A" | "AAAA" | "CNAME") {
        payload["proxied"] = serde_json::json!(body.proxied);
    }
    if rtype == "MX" {
        payload["priority"] = serde_json::json!(body.priority.unwrap_or(10));
    }
    let res = tokio::task::spawn_blocking(move || {
        cf_request(
            &cfg,
            "POST",
            &format!("/zones/{}/dns_records", cfg.zone_id),
            Some(payload),
        )
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(v) => (
            StatusCode::CREATED,
            Json(serde_json::json!({ "ok": true, "record": v.get("result") })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": cf_permission_hint(&e) })),
        )
            .into_response(),
    }
}

pub async fn delete_dns_record(
    axum::extract::Path(id): axum::extract::Path<String>,
) -> impl IntoResponse {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid DNS record id" })),
        )
            .into_response();
    }
    let Some(cfg) = load_cf_config() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Cloudflare API is not configured" })),
        )
            .into_response();
    };
    let res = tokio::task::spawn_blocking(move || {
        cf_request(
            &cfg,
            "DELETE",
            &format!("/zones/{}/dns_records/{id}", cfg.zone_id),
            None,
        )
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(_) => (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response(),
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": cf_permission_hint(&e) })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_trycloudflare_url_cases() {
        let log = "INF |  https://warm-river-1234.trycloudflare.com  |";
        assert_eq!(
            parse_trycloudflare_url(log).as_deref(),
            Some("https://warm-river-1234.trycloudflare.com")
        );
        assert_eq!(parse_trycloudflare_url("INF Starting tunnel"), None);
    }

    #[test]
    fn discover_permission_diagnostic() {
        let msg = cf_permission_hint("Cloudflare HTTP 403: forbidden");
        assert!(msg.contains("Cloudflare Tunnel:Edit"));
        assert_eq!(cf_permission_hint("timeout"), "timeout");
    }

    #[test]
    fn extract_cloudflared_sha256_validates_digest() {
        let valid_sha = "a".repeat(64);
        let json = serde_json::json!({
            "assets": [
                { "name": "cloudflared-linux-amd64", "digest": format!("sha256:{valid_sha}") },
                { "name": "cloudflared-linux-arm64", "digest": "sha256:bad" }
            ]
        });
        assert_eq!(
            extract_asset_sha256(&json, "cloudflared-linux-amd64").as_deref(),
            Some(valid_sha.as_str())
        );
        assert_eq!(extract_asset_sha256(&json, "cloudflared-linux-arm64"), None);
        assert_eq!(extract_asset_sha256(&json, "missing"), None);
    }
}
