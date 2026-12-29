//! Feature `databases` (Phase-1 move; layering split in Phase 3 — see docs/planning/FILE_MAP.md).

pub mod db_ops;
mod db_ops_users;
pub mod engines;
mod engines_dump;

/// router routes owned by this feature (assembled in `app::router`).
pub fn router() -> axum::Router<crate::features::identity::auth::AuthState> {
    use axum::routing::{delete, get, post};
    axum::Router::new()
        .route("/api/databases", get(engines::list_databases))
        .route(
            "/api/databases/{id}/names",
            get(engines::list_database_names),
        )
        .route(
            "/api/databases/{id}/databases",
            post(engines::create_database),
        )
        .route(
            "/api/databases/{id}/databases/{name}",
            delete(engines::drop_database),
        )
        .route("/api/databases/{id}/dump", post(engines::dump_database))
        .route(
            "/api/databases/{id}/restore",
            post(engines::restore_database),
        )
        .route(
            "/api/databases/{id}/users",
            get(db_ops::list_users).post(db_ops::create_user),
        )
        .route(
            "/api/databases/{id}/users/{username}",
            delete(db_ops::drop_user),
        )
        .route(
            "/api/databases/{id}/users/{username}/password",
            post(db_ops::rotate_user_password),
        )
        .route("/api/databases/{id}/stats", get(db_ops::get_stats))
        .route("/api/databases/{id}/processes", get(db_ops::list_processes))
        .route(
            "/api/databases/{id}/processes/{pid}/kill",
            post(db_ops::kill_process),
        )
        .route("/api/databases/{id}/slow-log", get(db_ops::get_slow_log))
        .route("/api/databases/{id}/tuning", get(db_ops::get_tuning))
        .route("/api/databases/{id}/query", post(db_ops::run_query))
        .route(
            "/api/databases/{id}/admin-ui",
            get(db_ops::get_admin_ui_recommendation),
        )
}
