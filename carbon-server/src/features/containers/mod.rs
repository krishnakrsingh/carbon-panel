//! Feature `containers`: Docker containers, images, stacks, volumes,
//! networks, registries, and log-rotation policy. Split from the monolithic
//! `docker.rs` in Phase 3 (E3.1); the socket client lives in
//! `crate::platform::docker_client`, the bounded runner in `crate::core::exec`.
//!
//! The glob re-exports below are the transitional facade: existing
//! `crate::*` call sites (mcp tools, deploys, databases, sites)
//! keep resolving through the `main.rs` shim (`features::containers as
//! docker`) until Phase 4 rewires them to the owning modules directly.

pub mod images;
pub mod lifecycle;
pub mod log_rotation;
pub mod logs;
pub mod networks;
pub mod registries;
pub mod stacks;
pub mod validate;
pub mod volumes;

pub use images::*;
pub use lifecycle::*;
pub use log_rotation::*;
pub use logs::*;
pub use networks::*;
pub use registries::*;
pub use stacks::*;
pub use volumes::*;

pub use crate::core::exec::run_bounded;
pub use crate::platform::docker_client::{docker_http_raw, strip_docker_stream_headers};

/// router routes owned by this feature (assembled in `app::router`).
pub fn router() -> axum::Router<crate::features::identity::auth::AuthState> {
    use axum::routing::{delete, get, post};
    axum::Router::new()
        .route("/api/docker/containers", get(list_containers))
        .route(
            "/api/docker/containers/updates",
            get(check_container_updates),
        )
        .route(
            "/api/docker/containers/{id}/update",
            post(update_container_resources),
        )
        .route(
            "/api/docker/containers/{id}/upgrade",
            post(upgrade_container_image),
        )
        .route("/api/docker/containers/create", post(create_container))
        .route(
            "/api/docker/containers/{id}/{action}",
            post(container_action),
        )
        .route(
            "/api/docker/containers/{id}/inspect",
            get(inspect_container),
        )
        .route("/api/docker/containers/{id}/stats", get(container_stats))
        .route("/api/docker/containers/{id}/logs", get(container_logs))
        .route(
            "/api/docker/containers/{id}/logs/ws",
            get(container_logs_ws),
        )
        .route("/api/docker/stacks", get(list_stacks))
        .route("/api/docker/stacks/{name}", delete(delete_stack))
        .route(
            "/api/docker/stacks/{name}/env",
            post(set_stack_env).get(stack_env_keys),
        )
        .route(
            "/api/docker/stacks/{name}/publish",
            post(publish_stack_site),
        )
        .route(
            "/api/docker/stacks/{name}/yaml",
            axum::routing::put(update_stack_yaml),
        )
        .route("/api/docker/stacks/{name}/{action}", post(stack_action))
        .route(
            "/api/docker/registries",
            get(list_registries).post(add_registry),
        )
        .route("/api/docker/registries/{id}", delete(delete_registry))
        .route(
            "/api/docker/log-rotation",
            get(get_log_rotation).post(save_log_rotation),
        )
        .route("/api/docker/system/df", get(system_df))
        .route("/api/docker/images", get(list_images))
        .route("/api/docker/images/pull", post(pull_image))
        .route("/api/docker/images/prune", post(prune_images))
        .route("/api/docker/images/{id}", delete(delete_image))
        .route("/api/docker/volumes", get(list_volumes))
        .route("/api/docker/volumes/{name}", delete(delete_volume))
        .route("/api/docker/networks", get(list_networks))
        .route("/api/docker/networks/{id}", delete(delete_network))
        .route("/api/docker/compose/deploy", post(compose_deploy))
        .route("/api/docker/templates", get(list_templates))
}
