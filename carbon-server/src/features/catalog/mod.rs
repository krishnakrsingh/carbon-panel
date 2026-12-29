//! Feature `catalog` (Phase-1 move; layering split in Phase 3 — see docs/planning/FILE_MAP.md).

pub mod data;
pub mod templates;

/// router routes owned by this feature (assembled in `app::router`).
pub fn router() -> axum::Router<crate::features::identity::auth::AuthState> {
    use axum::routing::{delete, post};
    axum::Router::new()
        .route(
            "/api/docker/templates/custom",
            post(templates::create_custom_template),
        )
        .route(
            "/api/docker/templates/custom/{id}",
            delete(templates::delete_custom_template),
        )
}
