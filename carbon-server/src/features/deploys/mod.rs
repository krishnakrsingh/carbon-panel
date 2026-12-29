//! Feature `deploys` (Phase-1 move; layering split in Phase 3 — see docs/planning/FILE_MAP.md).

pub mod detect;
pub mod pipelines;
mod pipelines_engine;
mod pipelines_handlers;
mod pipelines_preview;

/// router routes owned by this feature (assembled in `app::router`).
pub fn router() -> axum::Router<crate::features::identity::auth::AuthState> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route(
            "/api/deploys",
            get(pipelines::list_deploys).post(pipelines::create_deploy),
        )
        .route("/api/deploys/branches", get(pipelines::list_branches))
        .route("/api/deploys/detect", post(pipelines::detect_deploy))
        .route(
            "/api/deploys/{id}",
            axum::routing::put(pipelines::update_deploy).delete(pipelines::delete_deploy),
        )
        .route("/api/deploys/{id}/preview", post(pipelines::upsert_preview))
        .route("/api/deploys/{id}/trigger", post(pipelines::trigger_deploy))
        .route("/api/deploys/{id}/cancel", post(pipelines::cancel_deploy))
        .route(
            "/api/deploys/{id}/deploy-key",
            get(pipelines::get_deploy_key)
                .post(pipelines::generate_deploy_key)
                .delete(pipelines::delete_deploy_key),
        )
        .route(
            "/api/deploys/{id}/trigger/async",
            post(pipelines::trigger_deploy_async),
        )
        .route(
            "/api/deploys/{id}/logs/stream",
            get(pipelines::stream_deploy_logs),
        )
        .route(
            "/api/deploys/{id}/rollback",
            post(pipelines::rollback_deploy),
        )
}

/// public_router routes owned by this feature (assembled in `app::router`).
pub fn public_router() -> axum::Router<crate::features::identity::auth::AuthState> {
    use axum::routing::post;
    axum::Router::new().route("/api/hooks/deploy/{id}", post(pipelines::webhook_deploy))
}
