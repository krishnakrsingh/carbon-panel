//! Feature `deploys` (Phase-1 move; layering split in Phase 3 — see docs/planning/FILE_MAP.md).

pub mod detect;
pub mod github;
pub mod github_app;
mod github_handlers;
pub mod pipelines;
mod pipelines_engine;
mod pipelines_handlers;
mod pipelines_preview;

/// router routes owned by this feature (assembled in `app::router`).
pub fn router() -> axum::Router<crate::features::identity::auth::AuthState> {
    use axum::routing::{delete, get, post};
    axum::Router::new()
        .route("/api/github/status", get(github_handlers::get_status))
        .route("/api/github/app/status", get(github_app::get_app_status))
        .route("/api/github/app/manifest", get(github_app::get_manifest))
        .route(
            "/api/github/app/callback",
            get(github_app::manifest_callback),
        )
        .route("/api/github/app/setup", get(github_app::app_setup))
        .route("/api/github/app/refresh", post(github_app::refresh_handler))
        .route(
            "/api/github/connect",
            post(github_handlers::connect).delete(github_handlers::disconnect),
        )
        .route(
            "/api/github/device/start",
            post(github_handlers::device_start),
        )
        .route(
            "/api/github/device/poll",
            post(github_handlers::device_poll),
        )
        .route(
            "/api/github/repos",
            get(github_handlers::list_repos).post(github_handlers::create_repo),
        )
        .route(
            "/api/github/repos/{owner}/{repo}/branches",
            get(github_handlers::list_branches),
        )
        .route(
            "/api/github/repos/{owner}/{repo}/pulls",
            get(github_handlers::list_pulls),
        )
        .route(
            "/api/github/repos/{owner}/{repo}/webhooks",
            get(github_handlers::list_webhooks).post(github_handlers::create_webhook),
        )
        .route(
            "/api/github/repos/{owner}/{repo}/webhooks/{hook_id}",
            delete(github_handlers::delete_webhook),
        )
        .route(
            "/api/deploys/{id}/github-webhook",
            post(github_handlers::attach_pipeline_webhook),
        )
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
