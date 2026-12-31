use axum::{extract::Query, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use std::process::Command;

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
    #[serde(with = "crate::core::secrets::sealed_string")]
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

pub(super) struct QuickTunnelProcess {
    pub(super) entry: QuickTunnelEntry,
    pub(super) child: std::process::Child,
}

/// Shared handle to active ephemeral `trycloudflare.com` child processes, owned by `AppState`.
#[derive(Clone, Default)]
pub struct QuickTunnelStore(pub(super) std::sync::Arc<std::sync::Mutex<Vec<QuickTunnelProcess>>>);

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

pub(super) fn cf_token_request(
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

pub(super) fn save_cf_config(cfg: &CloudflareConfig) -> Result<(), String> {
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

pub(super) fn cloudflared_active() -> String {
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
        return crate::core::error::CarbonError::bad_request("all Cloudflare fields are required")
            .into_response();
    }
    match save_cf_config(&cfg) {
        Ok(_) => (
            StatusCode::OK,
            Json(serde_json::json!({ "status": "saved", "zone_name": cfg.zone_name })),
        )
            .into_response(),
        Err(e) => crate::core::error::CarbonError::internal(e).into_response(),
    }
}

pub async fn test_connection() -> impl IntoResponse {
    let Some(cfg) = load_cf_config() else {
        return crate::core::error::CarbonError::bad_request("Cloudflare not configured yet")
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
        Err(e) => crate::core::error::CarbonError::new(StatusCode::BAD_GATEWAY, e).into_response(),
    }
}

/// Tunnel origins must point at loopback services on this host.
fn valid_local_service(service: &str) -> bool {
    if service.len() > 512 || service.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let Some((scheme, rest)) = service.split_once("://") else {
        return false;
    };
    if !matches!(scheme, "http" | "https") {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = if let Some(after) = authority.strip_prefix('[') {
        after.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    matches!(
        host.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1"
    )
}

pub async fn publish_route(Json(req): Json<PublishRequest>) -> impl IntoResponse {
    let Some(cfg) = load_cf_config() else {
        return crate::core::error::CarbonError::bad_request(
            "Cloudflare not configured in Settings yet",
        )
        .into_response();
    };
    let sub = req.subdomain.trim().trim_matches('.').to_ascii_lowercase();
    if sub.is_empty() || !sub.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return crate::core::error::CarbonError::bad_request("invalid subdomain").into_response();
    }
    let service = req.service.trim().to_string();
    if !service.starts_with("http://") && !service.starts_with("https://") {
        return crate::core::error::CarbonError::bad_request(
            "service must start with http:// or https://",
        )
        .into_response();
    }
    // Cloudflare Tunnel ingress must target a service on this host. Allowing
    // arbitrary origins turns the tunnel into an SSRF/egress proxy and can
    // expose internal or cloud-metadata endpoints publicly.
    if !valid_local_service(&service) {
        return crate::core::error::CarbonError::bad_request(
            "service must be a local URL (http://localhost:<port>, http://127.0.0.1:<port>, or http://[::1]:<port>)",
        )
        .into_response();
    }
    let hostname = format!("{sub}.{}", cfg.zone_name);
    let protect = req.protect_access.unwrap_or(true);
    let allow_email = req.allow_email.unwrap_or_default().trim().to_string();
    if allow_email.len() > 254
        || allow_email
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
        || (!allow_email.is_empty() && (!allow_email.contains('@') || !allow_email.contains('.')))
    {
        return crate::core::error::CarbonError::bad_request("invalid allow_email").into_response();
    }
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
        Err(e) => crate::core::error::CarbonError::new(StatusCode::BAD_GATEWAY, e).into_response(),
    }
}

pub async fn delete_route(Query(q): Query<DeleteRouteQuery>) -> impl IntoResponse {
    let Some(cfg) = load_cf_config() else {
        return crate::core::error::CarbonError::bad_request("Cloudflare not configured")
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
        Err(e) => crate::core::error::CarbonError::bad_gateway(e).into_response(),
    }
}

/// `POST /api/tunnels/discover` — 1-token onboarding: auto-discovers
/// Cloudflare accounts, zones, and existing tunnels without making the user
/// copy 4 separate IDs.
pub async fn discover(Json(req): Json<DiscoverRequest>) -> impl IntoResponse {
    let token = req.api_token.trim().to_string();
    if token.len() < 16 || token.contains(char::is_whitespace) {
        return crate::core::error::CarbonError::bad_request(
            "a valid Cloudflare API token is required",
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
        Err(e) => crate::core::error::CarbonError::bad_gateway(e).into_response(),
    }
}

#[cfg(test)]
use super::tunnel_ops::extract_asset_sha256;
pub use super::tunnel_ops::{
    bootstrap, create_dns_record, delete_dns_record, list_dns_records, list_quick_tunnels,
    start_quick_tunnel, stop_quick_tunnel,
};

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

    #[test]
    fn tunnel_origin_must_be_local() {
        assert!(valid_local_service("http://localhost:3000"));
        assert!(valid_local_service("http://127.0.0.1:8080/app"));
        assert!(valid_local_service("http://[::1]:3000"));
        assert!(!valid_local_service("http://169.254.169.254/latest"));
        assert!(!valid_local_service("https://evil.example.com"));
        assert!(!valid_local_service("ftp://localhost:21"));
        assert!(!valid_local_service("http://localhost:3000\nX: y"));
    }
}
