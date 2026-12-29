// Reorganisation Phase 1: kernel modules live in app/core/platform/store.
// Re-exported at the crate root so existing `crate::log::` / `crate::paths::`
// / `crate::state_db::` / `crate::ui::` call sites stay untouched during the
// moves; Phase 2 rewires them to the owning modules directly.
mod app;
mod core;
mod features;
mod platform;
mod store;

pub(crate) use app::static_ui as ui;
pub(crate) use core::log;
pub(crate) use features::backups::cloud_backup;
pub(crate) use features::backups::local as backups;
pub(crate) use features::backups::migration;
pub(crate) use features::catalog::templates as catalog;
pub(crate) use features::containers::docker;
pub(crate) use features::databases::db_ops;
pub(crate) use features::databases::engines as databases;
pub(crate) use features::deploys::detect;
pub(crate) use features::deploys::pipelines as deploys;
pub(crate) use features::edge::acme;
pub(crate) use features::edge::certs;
pub(crate) use features::edge::dns_check;
pub(crate) use features::edge::profile;
pub(crate) use features::edge::publish;
pub(crate) use features::edge::tunnel;
pub(crate) use features::host::cron;
pub(crate) use features::host::distro;
pub(crate) use features::host::files;
pub(crate) use features::host::network;
pub(crate) use features::host::packages;
pub(crate) use features::host::processes;
pub(crate) use features::host::services;
pub(crate) use features::identity::auth;
pub(crate) use features::identity::totp;
pub(crate) use features::mcp;
pub(crate) use features::observability::activity;
pub(crate) use features::observability::journal;
pub(crate) use features::observability::metrics;
pub(crate) use features::observability::monitors;
pub(crate) use features::observability::notifications;
pub(crate) use features::observability::telemetry;
pub(crate) use features::security::fail2ban;
pub(crate) use features::security::security_audit;
pub(crate) use features::security::ssh_hardening;
pub(crate) use features::security::tamper;
pub(crate) use features::security::waf;
pub(crate) use features::sites::site_analytics;
pub(crate) use features::sites::vhosts as sites;
pub(crate) use platform::paths;
pub(crate) use store::state_db;

use axum::{middleware, routing::get, Router};
use std::net::SocketAddr;

#[tokio::main]
async fn main() {
    if let Some(code) = app::cli::run_cli() {
        std::process::exit(code);
    }

    let auth_state = auth::AuthState::load_or_default();
    let cfg_bind = auth_state
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .bind
        .clone();
    let bind = match std::env::var("CARBON_BIND") {
        Ok(b) => b,
        Err(_) if !auth::is_initialized() => {
            log::info("setup", "first-run setup mode: listening on 127.0.0.1:18080 (forward via SSH or set CARBON_BIND explicitly) — enter the one-time setup token logged above in the web wizard");
            "127.0.0.1:18080".to_string()
        }
        Err(_) => cfg_bind,
    };
    let addr: SocketAddr = match bind.parse() {
        Ok(a) => a,
        Err(e) => {
            log::error("startup", &format!("invalid bind address '{bind}': {e}"));
            std::process::exit(2);
        }
    };

    app::tasks::spawn_all();

    // Install the MCP control plane: shared scoped-token store, guarded exec
    // limits and the agent workspace. Must run before any /mcp route is served.
    let mcp_state = std::sync::Arc::new(mcp::McpState::new(
        mcp::TokenStore::load(),
        auth_state.clone(),
    ));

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

    let app = Router::new()
        .route("/healthz", get(app::health::healthz))
        .route("/readyz", get(app::health::healthz))
        .route("/livez", get(app::health::livez))
        .merge(crate::features::identity::public_router())
        .merge(crate::features::deploys::public_router())
        .merge(crate::features::observability::public_router())
        .merge(mcp::public_router(mcp_state.clone()))
        .merge(mcp::router(mcp_state))
        .merge(protected)
        .fallback(ui::static_handler)
        .layer(middleware::from_fn(app::middleware::security_headers))
        .with_state(auth_state);

    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            log::error("startup", &format!("failed to bind {addr}: {e}"));
            std::process::exit(2);
        }
    };
    log::info(
        "startup",
        &format!(
            "carbon v{} listening on http://{addr}",
            env!("CARGO_PKG_VERSION")
        ),
    );
    let server = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(app::tasks::shutdown_signal());
    match server.await {
        Ok(()) => log::info("shutdown", "server stopped cleanly"),
        Err(e) => {
            log::error("server", &format!("server error: {e}"));
            std::process::exit(1);
        }
    }
}
