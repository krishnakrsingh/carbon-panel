//! Unified app publishing layer across Direct VPS (`sites.rs` + Nginx) and
//! Cloudflare Tunnel (`tunnel.rs`). Callers supply a single contract; the
//! backend routes to the chosen mode (or the server's default `exposure_mode`).

use axum::{extract::State, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};

use crate::features::identity::auth::{AuthState, ExposureMode};

#[derive(Deserialize)]
pub struct UnifiedPublishRequest {
    /// Short human name or subdomain label (e.g. `myapp`).
    pub name: String,
    /// Full hostname for `direct` mode (e.g. `app.example.com`). Optional for
    /// `tunnel` mode (falls back to `<name>.<zone_name>`).
    #[serde(default)]
    pub host: Option<String>,
    /// Local upstream URL (e.g. `http://127.0.0.1:3000`).
    pub upstream_url: String,
    /// Optional override: `"direct"` or `"tunnel"`. Defaults to `exposure_mode`.
    #[serde(default)]
    pub mode: Option<ExposureMode>,
    /// Tunnel mode only: create a Cloudflare Access email-OTP policy.
    #[serde(default)]
    pub protect_access: Option<bool>,
    #[serde(default)]
    pub allow_email: Option<String>,
}

#[derive(Serialize)]
pub struct PublishCapabilities {
    pub default_mode: ExposureMode,
    pub cloudflare_enabled: bool,
    pub cf_configured: bool,
    pub available_modes: Vec<&'static str>,
}

pub fn available_modes(cloudflare_enabled: bool) -> Vec<&'static str> {
    if cloudflare_enabled {
        vec!["direct", "tunnel"]
    } else {
        vec!["direct"]
    }
}

/// `GET /api/publish` — returns the effective publishing modes and readiness.
pub async fn get_publish_info(State(auth): State<AuthState>) -> impl IntoResponse {
    let (default_mode, cloudflare_enabled) = {
        let cfg = auth.config.lock().unwrap_or_else(|e| e.into_inner());
        (cfg.exposure_mode.clone(), cfg.cloudflare_enabled)
    };
    Json(PublishCapabilities {
        default_mode,
        cloudflare_enabled,
        cf_configured: crate::features::edge::tunnel::load_cf_config().is_some(),
        available_modes: available_modes(cloudflare_enabled),
    })
}

/// `POST /api/publish` — unified publish entrypoint routing to Nginx (`direct`)
/// or Cloudflare Tunnel (`tunnel`).
pub async fn publish_app(
    State(auth): State<AuthState>,
    Json(req): Json<UnifiedPublishRequest>,
) -> impl IntoResponse {
    let (default_mode, cloudflare_enabled) = {
        let cfg = auth.config.lock().unwrap_or_else(|e| e.into_inner());
        (cfg.exposure_mode.clone(), cfg.cloudflare_enabled)
    };
    publish_with_mode(default_mode, cloudflare_enabled, req).await
}

/// Service entrypoint behind [`publish_app`]: publishing needs only the
/// exposure defaults, not the full auth state. Internal callers (deploys)
/// invoke this directly with a config snapshot — no process-global auth
/// handle (reorganisation Phase 2, E2.5a).
pub async fn publish_with_mode(
    default_mode: ExposureMode,
    cloudflare_enabled: bool,
    req: UnifiedPublishRequest,
) -> axum::response::Response {
    let mode = req.mode.unwrap_or(default_mode);
    let upstream = req.upstream_url.trim().to_string();
    if !crate::features::sites::vhosts::is_valid_proxy_target(&upstream) {
        return crate::core::error::CarbonError::bad_request(
            "upstream_url must be a valid http:// or https:// URL",
        )
        .into_response();
    }

    match mode {
        ExposureMode::Direct => {
            let domain = req
                .host
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| req.name.trim());
            if !crate::features::sites::vhosts::is_valid_domain(domain) {
                return crate::core::error::CarbonError::bad_request(
                    "a valid domain is required for direct mode",
                )
                .into_response();
            }
            // Reverse-proxy coexistence: detect what actually owns :80/:443
            // on a box that may already run Caddy/Apache with live sites.
            let proxy = crate::features::edge::proxy_coexist::detect_host_proxy().await;
            match proxy {
                crate::features::edge::proxy_coexist::HostProxy::Caddy => {
                    let caddy_name = req.name.clone();
                    let caddy_domain = domain.to_string();
                    let caddy_upstream = upstream.clone();
                    let installed = tokio::task::spawn_blocking(move || {
                        crate::features::edge::proxy_coexist::upsert_caddy_site(
                            &caddy_name,
                            &caddy_domain,
                            &caddy_upstream,
                        )
                    })
                    .await;
                    return match installed {
                        Ok(Ok(path)) => {
                            crate::features::observability::activity::record(
                                "publish.direct",
                                &format!("published {domain} via caddy"),
                                "ok",
                            );
                            (
                                StatusCode::OK,
                                Json(serde_json::json!({
                                    "proxy": "caddy",
                                    "site": { "name": req.name, "domains": [domain] },
                                    "config_path": path.to_string_lossy(),
                                    "note": "published via Caddy; Caddy manages TLS automatically",
                                    "url": format!("https://{domain}"),
                                })),
                            )
                                .into_response()
                        }
                        Ok(Err(e)) => {
                            crate::core::error::CarbonError::bad_request(e).into_response()
                        }
                        Err(e) => {
                            crate::core::error::CarbonError::internal(e.to_string()).into_response()
                        }
                    };
                }
                crate::features::edge::proxy_coexist::HostProxy::Apache
                | crate::features::edge::proxy_coexist::HostProxy::Other => {
                    return crate::core::error::CarbonError::new(
                        StatusCode::CONFLICT,
                        crate::features::edge::proxy_coexist::occupied_proxy_guidance(proxy),
                    )
                    .into_response();
                }
                // Nginx owns the ports, or nothing is listening yet: use the
                // existing Nginx path (it writes config and reloads).
                crate::features::edge::proxy_coexist::HostProxy::Nginx
                | crate::features::edge::proxy_coexist::HostProxy::None => {}
            }
            // Upsert (not create-only): re-publishing the same domain —
            // every blue/green upstream flip and every redeploy with
            // auto-publish — must update the existing site's upstream
            // instead of failing with "site already exists".
            let site_name = crate::features::sites::vhosts::slugify(&req.name);
            let domain_owned = domain.to_string();
            let result = tokio::task::spawn_blocking(move || {
                crate::features::sites::vhosts::upsert_proxy_site(
                    &site_name,
                    vec![domain_owned],
                    &upstream,
                )
            })
            .await;
            match result {
                Ok(Ok(site)) => {
                    crate::features::observability::activity::record(
                        "publish.direct",
                        &format!("published {domain} via nginx"),
                        "ok",
                    );
                    (
                        StatusCode::OK,
                        Json(serde_json::json!({
                            "site": site,
                            "note": "published via nginx",
                            "url": format!("https://{domain}"),
                        })),
                    )
                        .into_response()
                }
                Ok(Err(e)) => crate::core::error::CarbonError::bad_request(e).into_response(),
                Err(_) => {
                    crate::core::error::CarbonError::internal("publish task failed").into_response()
                }
            }
        }
        ExposureMode::Tunnel => {
            if !cloudflare_enabled {
                return crate::core::error::CarbonError::bad_request(
                    "Cloudflare Tunnel is disabled — enable it in Settings to publish via tunnel",
                )
                .into_response();
            }
            let subdomain = req
                .host
                .as_deref()
                .and_then(|h| h.split('.').next())
                .unwrap_or(&req.name)
                .trim()
                .to_ascii_lowercase();
            let cf_req = crate::features::edge::tunnel::PublishRequest {
                subdomain: subdomain.clone(),
                service: upstream,
                protect_access: req.protect_access,
                allow_email: req.allow_email,
            };
            let resp = crate::features::edge::tunnel::publish_route(Json(cf_req))
                .await
                .into_response();
            if resp.status().is_success() {
                crate::features::observability::activity::record(
                    "publish.tunnel",
                    &format!("published {subdomain} via cloudflare tunnel"),
                    "ok",
                );
            }
            resp
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn available_modes_reflects_cloudflare_toggle() {
        assert_eq!(available_modes(false), vec!["direct"]);
        assert_eq!(available_modes(true), vec!["direct", "tunnel"]);
    }

    #[tokio::test]
    async fn publish_rejects_tunnel_when_cloudflare_disabled() {
        let mut cfg =
            crate::features::identity::auth::default_config("tester", "strong-password-123");
        cfg.exposure_mode = ExposureMode::Direct;
        cfg.cloudflare_enabled = false;
        let auth = crate::features::identity::auth::AuthState::from_config_for_test(cfg);
        let resp = publish_app(
            axum::extract::State(auth),
            Json(UnifiedPublishRequest {
                name: "app".into(),
                host: Some("app.example.com".into()),
                upstream_url: "http://127.0.0.1:3000".into(),
                mode: Some(ExposureMode::Tunnel),
                protect_access: None,
                allow_email: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn publish_rejects_invalid_upstream_url() {
        let cfg = crate::features::identity::auth::default_config("tester", "strong-password-123");
        let auth = crate::features::identity::auth::AuthState::from_config_for_test(cfg);
        let resp = publish_app(
            axum::extract::State(auth),
            Json(UnifiedPublishRequest {
                name: "app".into(),
                host: Some("app.example.com".into()),
                upstream_url: "ftp://127.0.0.1:21".into(),
                mode: Some(ExposureMode::Direct),
                protect_access: None,
                allow_email: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }
}
