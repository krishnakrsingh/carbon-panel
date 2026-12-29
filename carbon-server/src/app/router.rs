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
    let protected = Router::new()
        .merge(crate::features::identity::router())
        .merge(crate::features::containers::router())
        .merge(crate::features::catalog::router())
        .merge(crate::features::deploys::router())
        .merge(crate::features::sites::router())
        .merge(crate::features::edge::router())
        .merge(crate::features::databases::router())
        .merge(crate::features::security::router())
        .merge(crate::features::backups::router())
        .merge(crate::features::observability::router())
        .merge(crate::features::host::router())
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
        .merge(crate::features::deploys::public_router())
        .merge(crate::features::observability::public_router())
        .merge(mcp::public_router(mcp_state.clone()))
        .merge(mcp::router(mcp_state))
        .merge(protected)
        .fallback(ui::static_handler)
        .layer(middleware::from_fn(super::middleware::security_headers))
        .with_state(auth_state)
}
