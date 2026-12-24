use axum::{extract::Query, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use std::{fs, process::Command};

/// Path to the persisted Cloudflare Tunnel config (`<config-dir>/cloudflare.json`).
fn cf_config_path() -> std::path::PathBuf {
    crate::paths::config_file("cloudflare.json")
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

pub(crate) fn load_cf_config() -> Option<CloudflareConfig> {
    let path = cf_config_path();
    if !path.exists() {
        return None;
    }
    fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
}

fn save_cf_config(cfg: &CloudflareConfig) -> Result<(), String> {
    let path = cf_config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    crate::paths::atomic_write(&path, json).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub(crate) fn cf_request(
    cfg: &CloudflareConfig,
    method: &str,
    path: &str,
    body: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    use std::io::Write;
    use std::process::Stdio;

    let url = format!("https://api.cloudflare.com/client/v4{path}");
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

pub async fn save_config(Json(cfg): Json<CloudflareConfig>) -> impl IntoResponse {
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
