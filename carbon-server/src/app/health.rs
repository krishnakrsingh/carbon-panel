//! Liveness/readiness probes (`/livez`, `/healthz`, `/readyz`).

use axum::{extract::State, response::IntoResponse, Json};
use serde::Serialize;

use crate::features::identity::auth;

#[derive(Serialize)]
struct HealthResponse {
    service: &'static str,
    version: &'static str,
    status: &'static str,
    arch: &'static str,
    pid: u32,
    ready: bool,
    config_ready: bool,
    docker_ready: bool,
}

pub async fn livez() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "status": "ok" }))
}

/// Readiness: config file present + parseable, config dir present, and (on
/// Linux) the Docker socket reachable. 503 when not ready so systemd /
/// uptime probes don't send traffic at a half-broken panel. Docker absence
/// alone only degrades `status` — the panel core still serves.
pub async fn healthz(State(_auth): State<auth::AuthState>) -> impl IntoResponse {
    // DB-aware (ARC-01): ready when the config exists in state.redb or as
    // a parseable legacy JSON file.
    let config_ready = auth::is_initialized();
    #[cfg(unix)]
    let docker_ready = std::path::Path::new("/var/run/docker.sock").exists();
    #[cfg(not(unix))]
    let docker_ready = false;
    let ready = config_ready;
    let status = if ready && docker_ready {
        "ok"
    } else if ready {
        "degraded"
    } else {
        "not_ready"
    };
    let code = if ready {
        axum::http::StatusCode::OK
    } else {
        axum::http::StatusCode::SERVICE_UNAVAILABLE
    };
    (
        code,
        Json(HealthResponse {
            service: "carbon",
            version: env!("CARGO_PKG_VERSION"),
            status,
            arch: std::env::consts::ARCH,
            pid: std::process::id(),
            ready,
            config_ready,
            docker_ready,
        }),
    )
}
