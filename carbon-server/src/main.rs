mod app;
mod core;
mod features;
mod platform;
mod store;

use std::net::SocketAddr;

#[tokio::main]
async fn main() {
    if let Some(code) = app::cli::run_cli() {
        std::process::exit(code);
    }

    // Seal any legacy plaintext credentials at rest before anything reads
    // panel state (idempotent; no-op once sealed).
    core::secrets::migrate_at_rest();

    let auth_state = features::identity::auth::AuthState::load_or_default();
    let cfg_bind = auth_state
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .bind
        .clone();
    let bind = match std::env::var("CARBON_BIND") {
        Ok(b) => b,
        Err(_) if !features::identity::auth::is_initialized() => {
            core::log::info("setup", "first-run setup mode: listening on 127.0.0.1:18080 (forward via SSH or set CARBON_BIND explicitly) — enter the one-time setup token logged above in the web wizard");
            "127.0.0.1:18080".to_string()
        }
        Err(_) => cfg_bind,
    };
    let addr: SocketAddr = match bind.parse() {
        Ok(a) => a,
        Err(e) => {
            core::log::error("startup", &format!("invalid bind address '{bind}': {e}"));
            std::process::exit(2);
        }
    };

    app::tasks::spawn_all();

    // Install the MCP control plane: shared scoped-token store, guarded exec
    // limits and the agent workspace. Must run before any /mcp route is served.
    let live_builds = features::deploys::pipelines::LiveBuildStore::default();
    let mcp_state = std::sync::Arc::new(features::mcp::McpState::new(
        features::mcp::TokenStore::load(),
        auth_state.clone(),
        live_builds.clone(),
    ));

    let state = app::state::AppState::new(auth_state, mcp_state, live_builds);
    let app = app::router::build(state);

    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            core::log::error("startup", &format!("failed to bind {addr}: {e}"));
            std::process::exit(2);
        }
    };
    core::log::info(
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
        Ok(()) => core::log::info("shutdown", "server stopped cleanly"),
        Err(e) => {
            core::log::error("server", &format!("server error: {e}"));
            std::process::exit(1);
        }
    }
}
