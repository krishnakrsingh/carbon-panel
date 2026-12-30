//! Feature `backups`: local and cloud backups, policies, encryption, restore.

pub mod cloud_backup;
pub mod local;
pub mod migration;
pub mod policies;

/// router routes owned by this feature (assembled in `app::router`).
pub fn router() -> axum::Router<crate::features::identity::auth::AuthState> {
    use axum::routing::{delete, get, post};
    axum::Router::new()
        .route("/api/backups", get(local::list_backups))
        .route("/api/backups/create", post(local::create_backup))
        .route("/api/backups/{name}/download", get(local::download_backup))
        .route("/api/backups/{name}", delete(local::delete_backup))
        .route("/api/backups/{name}/restore", post(local::restore_backup))
        .route(
            "/api/backups/{name}/restore-db",
            post(local::restore_db_backup_handler),
        )
        .route(
            "/api/backups/policies",
            get(local::list_policies).post(local::create_policy),
        )
        .route("/api/backups/policies/{id}", delete(local::delete_policy))
        .route(
            "/api/backups/policies/{id}/run",
            post(local::run_policy_now),
        )
        .route(
            "/api/backups/cloud",
            get(cloud_backup::list_destinations).post(cloud_backup::add_destination),
        )
        .route(
            "/api/backups/cloud/{id}",
            delete(cloud_backup::delete_destination),
        )
        .route(
            "/api/backups/cloud/{id}/test",
            post(cloud_backup::test_destination),
        )
        .route(
            "/api/backups/{name}/encrypt",
            post(cloud_backup::encrypt_backup),
        )
        .route(
            "/api/backups/{name}/decrypt",
            post(cloud_backup::decrypt_backup),
        )
        .route(
            "/api/backups/cloud/{id}/files",
            get(cloud_backup::list_remote_files),
        )
        .route(
            "/api/backups/cloud/{id}/download",
            post(cloud_backup::download_remote_file),
        )
        .route(
            "/api/backups/cloud/{id}/upload",
            post(cloud_backup::upload_backup_to_destination),
        )
        .route(
            "/api/backups/migration/export",
            post(migration::export_migration_bundle),
        )
        .route(
            "/api/backups/migration/import",
            post(migration::import_migration_bundle),
        )
}
