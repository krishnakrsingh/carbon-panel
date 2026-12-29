//! Feature `containers` (Phase-1 move; layering split in Phase 3 — see docs/planning/FILE_MAP.md).

pub mod docker;

/// router routes owned by this feature (assembled in `app::router`).
pub fn router() -> axum::Router<crate::auth::AuthState> {
    use axum::routing::{delete, get, post};
    axum::Router::new()
        .route("/api/docker/containers", get(docker::list_containers))
        .route(
            "/api/docker/containers/updates",
            get(docker::check_container_updates),
        )
        .route(
            "/api/docker/containers/{id}/update",
            post(docker::update_container_resources),
        )
        .route(
            "/api/docker/containers/{id}/upgrade",
            post(docker::upgrade_container_image),
        )
        .route(
            "/api/docker/containers/create",
            post(docker::create_container),
        )
        .route(
            "/api/docker/containers/{id}/{action}",
            post(docker::container_action),
        )
        .route(
            "/api/docker/containers/{id}/inspect",
            get(docker::inspect_container),
        )
        .route(
            "/api/docker/containers/{id}/stats",
            get(docker::container_stats),
        )
        .route(
            "/api/docker/containers/{id}/logs",
            get(docker::container_logs),
        )
        .route(
            "/api/docker/containers/{id}/logs/ws",
            get(docker::container_logs_ws),
        )
        .route("/api/docker/stacks", get(docker::list_stacks))
        .route("/api/docker/stacks/{name}", delete(docker::delete_stack))
        .route(
            "/api/docker/stacks/{name}/env",
            post(docker::set_stack_env).get(docker::stack_env_keys),
        )
        .route(
            "/api/docker/stacks/{name}/publish",
            post(docker::publish_stack_site),
        )
        .route(
            "/api/docker/stacks/{name}/yaml",
            axum::routing::put(docker::update_stack_yaml),
        )
        .route(
            "/api/docker/stacks/{name}/{action}",
            post(docker::stack_action),
        )
        .route(
            "/api/docker/registries",
            get(docker::list_registries).post(docker::add_registry),
        )
        .route(
            "/api/docker/registries/{id}",
            delete(docker::delete_registry),
        )
        .route(
            "/api/docker/log-rotation",
            get(docker::get_log_rotation).post(docker::save_log_rotation),
        )
        .route("/api/docker/system/df", get(docker::system_df))
        .route("/api/docker/images", get(docker::list_images))
        .route("/api/docker/images/pull", post(docker::pull_image))
        .route("/api/docker/images/prune", post(docker::prune_images))
        .route("/api/docker/images/{id}", delete(docker::delete_image))
        .route("/api/docker/volumes", get(docker::list_volumes))
        .route("/api/docker/volumes/{name}", delete(docker::delete_volume))
        .route("/api/docker/networks", get(docker::list_networks))
        .route("/api/docker/networks/{id}", delete(docker::delete_network))
        .route("/api/docker/compose/deploy", post(docker::compose_deploy))
        .route("/api/docker/templates", get(docker::list_templates))
}
