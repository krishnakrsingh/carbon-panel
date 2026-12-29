//! Feature `sites` (Phase-1 move; layering split in Phase 3 — see docs/planning/FILE_MAP.md).

mod nginx_render;
pub mod site_analytics;
pub mod vhosts;
mod vhosts_options;
pub mod wordpress;

/// router routes owned by this feature (assembled in `app::router`).
pub fn router() -> axum::Router<crate::features::identity::auth::AuthState> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route(
            "/api/sites",
            get(vhosts::list_sites).post(vhosts::create_site),
        )
        .route(
            "/api/sites/{id}/config",
            get(vhosts::site_config).put(vhosts::update_site_config),
        )
        .route(
            "/api/sites/{id}/rules",
            axum::routing::put(vhosts::update_site_rules),
        )
        .route(
            "/api/sites/{id}/options",
            axum::routing::put(vhosts::update_site_options),
        )
        .route(
            "/api/sites/{id}/upload-zip",
            // Axum's default 2 MiB body limit would reject real site zips
            // before the handler's own 100 MiB cap ever runs; raise it only
            // on this route, not globally for JSON endpoints.
            post(vhosts::upload_static_zip)
                .layer(axum::extract::DefaultBodyLimit::max(100 * 1024 * 1024)),
        )
        .route("/api/sites/{id}/{action}", post(vhosts::site_action))
        .route(
            "/api/sites/{name}/analytics",
            get(site_analytics::get_site_analytics),
        )
        .route("/api/sites/{name}/logs", get(site_analytics::get_site_logs))
        .route(
            "/api/wordpress/provision",
            post(wordpress::provision_wordpress),
        )
        .route("/api/wordpress", get(wordpress::list_wordpress))
        .route(
            "/api/wordpress/{domain}",
            axum::routing::delete(wordpress::teardown_wordpress),
        )
        .route(
            "/api/wordpress/{domain}/maintenance",
            post(wordpress::set_maintenance),
        )
        .route(
            "/api/wordpress/{domain}/update-core",
            post(wordpress::update_core),
        )
}
