//! Feature `identity` (Phase-1 move; layering split in Phase 3 — see docs/planning/FILE_MAP.md).

pub mod auth;
mod auth_access;
mod auth_handlers;
pub mod sshkeys;
pub mod totp;

/// router routes owned by this feature (assembled in `app::router`).
pub fn router() -> axum::Router<crate::features::identity::auth::AuthState> {
    use axum::routing::{delete, get, post};
    axum::Router::new()
        .route("/api/auth/password", post(auth::change_password))
        .route("/api/auth/totp", get(auth::totp_status))
        .route("/api/auth/totp/setup", post(auth::totp_setup))
        .route("/api/auth/totp/enable", post(auth::totp_enable))
        .route("/api/auth/totp/disable", post(auth::totp_disable))
        .route("/api/auth/access", get(auth::get_access))
        .route("/api/auth/access", post(auth::save_access))
        .route("/api/auth/sessions", get(auth::list_sessions))
        .route(
            "/api/auth/sessions/{id}",
            delete(auth::revoke_session_by_id),
        )
        .route(
            "/api/ssh-keys",
            get(sshkeys::get_keys).post(sshkeys::post_key),
        )
        .route("/api/ssh-keys/remove", post(sshkeys::remove_key_handler))
}

/// public_router routes owned by this feature (assembled in `app::router`).
pub fn public_router() -> axum::Router<crate::features::identity::auth::AuthState> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/api/auth/setup/status", get(auth::setup_status))
        .route("/api/auth/setup", post(auth::setup))
        .route("/api/auth/login", post(auth::login))
        .route("/api/auth/logout", post(auth::logout))
        .route("/api/auth/me", get(auth::me))
}
