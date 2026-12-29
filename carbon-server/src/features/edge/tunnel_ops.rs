//! cloudflared installation, bootstrap, quick tunnels, and DNS record CRUD.
//! Extracted from `edge/tunnel.rs`.

use axum::{http::StatusCode, response::IntoResponse, Json};
use serde::Deserialize;
use std::{fs, process::Command};

use super::tunnel::{
    cf_permission_hint, cf_request, cf_token_request, cloudflared_active, load_cf_config,
    parse_trycloudflare_url, quick_store, save_cf_config, BootstrapRequest, CloudflareConfig,
    QuickTunnelEntry, QuickTunnelProcess, QuickTunnelRequest,
};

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
