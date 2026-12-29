//! Router assembly: the single composition point. Feature routers own
//! their registrations (`features::<x>::router()` / `public_router()`,
//! Phase 2); this module only decides public vs auth-protected mounting,
//! the MCP merges, the SPA fallback, and cross-cutting layers.

use axum::{middleware, routing::get, Router};

use crate::app::state::AppState;
use crate::app::static_ui as ui;
use crate::features::identity::auth;
use crate::features::mcp;

pub fn build(state: AppState) -> Router<()> {
    let auth_state = state.auth;
    let mcp_state = state.mcp;
    let terminal_slots = state.terminal_slots;
    let quick_tunnels = state.quick_tunnels;
    let live_builds = state.live_builds;
    let protected = Router::new()
        .merge(crate::features::identity::router())
        .merge(crate::features::containers::router())
        .merge(crate::features::catalog::router())
        .merge(crate::features::deploys::router().layer(axum::Extension(live_builds.clone())))
        .merge(crate::features::sites::router())
        .merge(crate::features::edge::router().layer(axum::Extension(quick_tunnels)))
        .merge(crate::features::databases::router())
        .merge(crate::features::security::router())
        .merge(crate::features::backups::router())
        .merge(crate::features::observability::router())
        .merge(crate::features::host::router().layer(axum::Extension(terminal_slots)))
        // MCP token management (operator-only; inherits the session guard below)
        .merge(mcp::rest_router(mcp_state.clone()))
        .route_layer(middleware::from_fn_with_state(
            auth_state.clone(),
            auth::require_auth,
        ));

    Router::new()
        .route("/healthz", get(super::health::healthz))
        .route("/readyz", get(super::health::healthz))
        .route("/livez", get(super::health::livez))
        .merge(crate::features::identity::public_router())
        .merge(crate::features::deploys::public_router().layer(axum::Extension(live_builds)))
        .merge(crate::features::observability::public_router())
        .merge(mcp::public_router(mcp_state.clone()))
        .merge(mcp::router(mcp_state))
        .merge(protected)
        .fallback(ui::static_handler)
        .layer(middleware::from_fn(super::middleware::security_headers))
        .with_state(auth_state)
}

#[cfg(test)]
mod tests {
    use super::super::health;
    use super::super::static_ui;
    use axum::{http::StatusCode, http::Uri, response::IntoResponse};

    #[tokio::test]
    async fn livez_returns_ok() {
        let resp = health::livez().await.into_response();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn unknown_api_and_mcp_paths_return_json_404() {
        for path in ["/api/nope", "/api", "/mcp/nope", "/mcp", "/ws/nope"] {
            let uri: Uri = path.parse().unwrap();
            let resp = static_ui::static_handler(uri).await;
            assert_eq!(resp.status(), StatusCode::NOT_FOUND, "path {path}");
            let ct = resp
                .headers()
                .get(axum::http::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            assert!(
                ct.contains("application/json"),
                "expected json 404 for {path}, got {ct}"
            );
        }
    }

    #[tokio::test]
    async fn hashed_assets_get_immutable_cache_when_present() {
        // Unknown asset path falls back to index.html (no-store)
        let uri: Uri = "/nonexistent-client-route".parse().unwrap();
        let resp = static_ui::static_handler(uri).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let cc = resp
            .headers()
            .get(axum::http::header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(cc.contains("no-store"), "got {cc}");
    }
}
