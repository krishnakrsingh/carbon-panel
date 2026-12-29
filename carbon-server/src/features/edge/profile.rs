//! Server exposure profile & capability discovery (`direct` VPS vs `tunnel`
//! behind-NAT, plus the independent `cloudflare_enabled` toggle so operators
//! can use both Nginx/ACME and Cloudflare Tunnel side by side).

use axum::{extract::State, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use std::process::Command;

use crate::features::identity::auth::{save_config, AuthState, ExposureMode};

#[derive(Serialize)]
pub struct ProfileResponse {
    pub exposure_mode: ExposureMode,
    pub cloudflare_enabled: bool,
    pub public_url: Option<String>,
    pub public_ip_v4: Option<String>,
    pub panel_https_configured: bool,
    pub onboarding_done: bool,
    pub bind: String,
    pub nginx_installed: bool,
    pub docker_ready: bool,
    pub cloudflared_installed: bool,
    pub cloudflared_active: String,
    pub cf_configured: bool,
}

#[derive(Deserialize)]
pub struct PanelDomainRequest {
    pub domain: String,
    #[serde(default)]
    pub email: Option<String>,
}

#[derive(Deserialize)]
pub struct UpdateProfileRequest {
    #[serde(default)]
    pub exposure_mode: Option<ExposureMode>,
    #[serde(default)]
    pub cloudflare_enabled: Option<bool>,
    #[serde(default)]
    pub public_url: Option<String>,
    #[serde(default)]
    pub onboarding_done: Option<bool>,
}

/// Validate an optional public origin URL (`http://` or `https://`).
pub fn validate_public_url(raw: &str) -> Result<Option<String>, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Ok(None);
    }
    if (!trimmed.starts_with("https://") && !trimmed.starts_with("http://"))
        || trimmed.contains(char::is_whitespace)
        || trimmed.len() > 256
    {
        return Err("public_url must start with http:// or https://".to_string());
    }
    Ok(Some(trimmed.to_string()))
}

fn command_exists(bin: &str) -> bool {
    Command::new(bin)
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn cloudflared_active() -> String {
    Command::new("systemctl")
        .args(["is-active", "cloudflared"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|_| "unknown".to_string())
}

pub fn build_profile(auth: &AuthState) -> ProfileResponse {
    let cfg = auth
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    #[cfg(unix)]
    let docker_ready = std::path::Path::new("/var/run/docker.sock").exists();
    #[cfg(not(unix))]
    let docker_ready = false;

    let panel_https_configured = cfg
        .public_url
        .as_deref()
        .map(|u| u.starts_with("https://"))
        .unwrap_or(false);

    ProfileResponse {
        exposure_mode: cfg.exposure_mode,
        cloudflare_enabled: cfg.cloudflare_enabled,
        public_url: cfg.public_url,
        public_ip_v4: None,
        panel_https_configured,
        onboarding_done: cfg.onboarding_done,
        bind: cfg.bind,
        nginx_installed: command_exists("nginx"),
        docker_ready,
        cloudflared_installed: command_exists("cloudflared"),
        cloudflared_active: cloudflared_active(),
        cf_configured: crate::features::edge::tunnel::load_cf_config().is_some(),
    }
}

/// `GET /api/system/profile` — current exposure profile and host capabilities.
pub async fn get_profile(State(auth): State<AuthState>) -> impl IntoResponse {
    let mut profile = build_profile(&auth);
    profile.public_ip_v4 =
        tokio::task::spawn_blocking(crate::features::edge::dns_check::detect_public_ipv4)
            .await
            .ok()
            .flatten();
    Json(profile)
}

/// `POST /api/system/panel-domain` — configures Nginx reverse proxy for the
/// panel itself (`TLS-05`) and updates `public_url` to `https://<domain>`.
pub async fn set_panel_domain(
    State(auth): State<AuthState>,
    Json(body): Json<PanelDomainRequest>,
) -> impl IntoResponse {
    let domain = body.domain.trim().to_ascii_lowercase();
    if !crate::features::sites::vhosts::is_valid_domain(&domain) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid domain name" })),
        )
            .into_response();
    }
    let dns = crate::features::edge::dns_check::check_host(&domain)
        .await
        .ok();
    let bind = auth
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .bind
        .clone();
    let port = bind.rsplit(':').next().unwrap_or("18080");
    // Reach the panel via its bind IP when bound to a specific interface;
    // wildcard/loopback binds are reached through loopback.
    let upstream_host = match bind.parse::<std::net::SocketAddr>() {
        Ok(addr) if !addr.ip().is_unspecified() && !addr.ip().is_loopback() => {
            if addr.ip().is_ipv6() {
                format!("[{}]", addr.ip())
            } else {
                addr.ip().to_string()
            }
        }
        _ => "127.0.0.1".to_string(),
    };
    let upstream = format!("http://{upstream_host}:{port}");

    let site_body = crate::features::sites::vhosts::CreateSiteBody {
        name: Some("carbon-panel".to_string()),
        domains: vec![domain.clone()],
        docroot: None,
        proxy_to: Some(upstream),
        ssl_cert: None,
        ssl_key: None,
    };
    let site_resp = crate::features::sites::vhosts::create_site(Json(site_body))
        .await
        .into_response();
    if !site_resp.status().is_success() {
        return site_resp;
    }

    let url = format!("https://{domain}");
    {
        let mut cfg = auth
            .config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        cfg.public_url = Some(url.clone());
        if let Err(e) = save_config(&cfg) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response();
        }
        *auth.config.lock().unwrap_or_else(|e| e.into_inner()) = cfg;
    }

    let dns_matches = dns.as_ref().map(|d| d.matches).unwrap_or(false);
    let mut acme_issued = false;
    let acme_note = if let Some(email) = body
        .email
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if dns_matches {
            let domain_for_acme = domain.clone();
            let issue_res = tokio::task::spawn_blocking(move || {
                // site_id: None — `create_site` generates a suffixed ID
                // (`carbon-panel-<n>`), so a hardcoded "carbon-panel" never
                // matches. Omitting it lets ACME resolve the site by domain.
                crate::features::edge::acme::issue_certificate(
                    crate::features::edge::acme::IssueBody {
                        domains: vec![domain_for_acme],
                        challenge: "http-01".to_string(),
                        site_id: None,
                        staging: false,
                    },
                )
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
            match issue_res {
                Ok(v) if v.pointer("/applied/ok").and_then(|x| x.as_bool()) == Some(true) => {
                    acme_issued = true;
                    format!("HTTPS certificate issued via Let's Encrypt for {domain}.")
                }
                Ok(v) => {
                    let why = v
                        .pointer("/applied/error")
                        .and_then(|x| x.as_str())
                        .unwrap_or("certificate could not be attached to the site");
                    format!("Certificate issued for {domain}, but attaching it to the Nginx site failed ({why}). Retry from Websites → Issue TLS.")
                }
                Err(e) => format!(
                    "Nginx site created for {domain}, but auto-ACME failed ({e}). Retry from Websites → Issue TLS with {email}."
                ),
            }
        } else {
            format!("Nginx site created for {domain}. DNS does not point to this VPS yet — issue ACME HTTP-01 in Websites once propagated.")
        }
    } else {
        format!(
            "Nginx site created for {domain}. Issue a Let's Encrypt cert from Websites to activate HTTPS."
        )
    };
    crate::features::observability::activity::record("profile.panel_domain", &domain, "ok");
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "status": "ok",
            "domain": domain,
            "public_url": url,
            "dns": dns,
            "acme_issued": acme_issued,
            "note": acme_note,
        })),
    )
        .into_response()
}

/// `POST /api/system/profile` — update default `exposure_mode`, toggle
/// `cloudflare_enabled`, set `public_url`, or mark onboarding complete.
pub async fn update_profile(
    State(auth): State<AuthState>,
    Json(body): Json<UpdateProfileRequest>,
) -> impl IntoResponse {
    let mut cfg = auth
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();

    if let Some(mode) = body.exposure_mode {
        cfg.exposure_mode = mode;
    }
    if let Some(cf) = body.cloudflare_enabled {
        cfg.cloudflare_enabled = cf;
    }
    if let Some(ref raw_url) = body.public_url {
        match validate_public_url(raw_url) {
            Ok(parsed) => cfg.public_url = parsed,
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": e })),
                )
                    .into_response();
            }
        }
    }
    if let Some(done) = body.onboarding_done {
        cfg.onboarding_done = done;
    }

    if let Err(e) = save_config(&cfg) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    let detail = format!(
        "mode={:?} cloudflare_enabled={} onboarding_done={}",
        cfg.exposure_mode, cfg.cloudflare_enabled, cfg.onboarding_done
    );
    *auth.config.lock().unwrap_or_else(|e| e.into_inner()) = cfg;
    crate::features::observability::activity::record("profile.update", &detail, "ok");
    (StatusCode::OK, Json(build_profile(&auth))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_url_validation() {
        assert_eq!(validate_public_url("").unwrap(), None);
        assert_eq!(
            validate_public_url("https://panel.example.com/").unwrap(),
            Some("https://panel.example.com".to_string())
        );
        assert!(validate_public_url("ftp://panel.example.com").is_err());
        assert!(validate_public_url("https://bad host.com").is_err());
    }

    #[test]
    fn old_config_json_defaults_to_direct_without_cloudflare() {
        let legacy = r#"{
            "username": "admin",
            "password_hash": "$argon2id$stub",
            "session_secret": "abc",
            "bind": "127.0.0.1:18080"
        }"#;
        let cfg: crate::features::identity::auth::PanelConfig =
            serde_json::from_str(legacy).unwrap();
        assert_eq!(cfg.exposure_mode, ExposureMode::Direct);
        assert!(!cfg.cloudflare_enabled);
        assert_eq!(cfg.public_url, None);
        assert!(!cfg.onboarding_done);
    }
}
