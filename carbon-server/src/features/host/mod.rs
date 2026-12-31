//! Feature `host`: files, processes, services, packages, cron, terminal, hardware.

pub mod cron;
pub mod files;
mod files_guard;
pub(crate) mod files_trash;
mod firewall_rules;
pub mod hosts;
pub mod network;
pub mod packages;
pub mod processes;
pub mod services;
pub mod terminal;
pub mod updater;
pub mod vpn;

/// router routes owned by this feature (assembled in `app::router`).
pub fn router() -> axum::Router<crate::features::identity::auth::AuthState> {
    use axum::routing::{delete, get, post};
    axum::Router::new()
        .route("/api/files/list", get(files::list_files))
        .route("/api/files/read", get(files::read_file))
        .route("/api/files/write", post(files::write_file))
        .route("/api/files/upload", post(files::upload_file))
        .route("/api/files/mkdir", post(files::mkdir))
        .route("/api/files/rename", post(files::rename_path))
        .route("/api/files/search", get(files::search_files))
        .route("/api/files/disk-usage", get(files::disk_usage))
        .route("/api/files/download", get(files::download_file))
        .route("/api/files/compress", post(files::compress_files))
        .route("/api/files/extract", post(files::extract_archive))
        .route("/api/files/delete", delete(files::delete_path))
        .route("/api/files/bulk-delete", post(files::bulk_delete))
        .route(
            "/api/files/trash",
            get(files::list_trash).delete(files::empty_trash),
        )
        .route("/api/files/trash/{id}/restore", post(files::restore_trash))
        .route("/api/files/trash/{id}", delete(files::purge_trash_item))
        .route("/api/files/chmod", post(files::chmod_path))
        .route("/api/processes", get(processes::list_processes))
        .route(
            "/api/processes/{pid}/signal",
            post(processes::signal_process),
        )
        .route("/api/network/ports", get(network::list_ports))
        .route("/api/network/firewall", get(network::get_firewall))
        .route(
            "/api/network/firewall/presets",
            get(network::firewall_presets),
        )
        .route(
            "/api/network/firewall/rule",
            post(network::apply_firewall_rule),
        )
        .route("/api/network/wifi", get(network::get_wifi))
        .route("/api/vpn/status", get(vpn::get_status))
        .route("/api/vpn/tailscale/up", post(vpn::tailscale_up))
        .route("/api/vpn/tailscale/down", post(vpn::tailscale_down))
        .route("/api/hosts", get(hosts::list_hosts).post(hosts::add_host))
        .route("/api/hosts/{id}", delete(hosts::delete_host))
        .route("/api/packages/updates", get(packages::list_updates))
        .route("/api/packages/installed", get(packages::list_installed))
        .route("/api/packages/refresh", post(packages::refresh_updates))
        .route("/api/packages/install", post(packages::install_package))
        .route("/api/packages/remove", post(packages::remove_package))
        .route("/api/system/host", get(packages::get_host))
        .route("/api/system/hostname", post(packages::set_hostname))
        .route("/api/system/timezone", post(packages::set_timezone))
        .route("/api/system/power", post(packages::system_power))
        .route("/api/system/version", get(updater::get_version))
        .route("/api/system/update", post(updater::perform_update))
        .route("/api/services", get(services::list_services))
        .route(
            "/api/services/{name}/{action}",
            post(services::service_action),
        )
        .route("/api/crons", get(cron::list_crons).post(cron::create_cron))
        .route(
            "/api/crons/{id}",
            axum::routing::put(cron::update_cron).delete(cron::delete_cron),
        )
        .route("/api/crons/{id}/toggle", post(cron::toggle_cron))
        .route("/api/crons/{id}/run", post(cron::run_cron_now))
        .route("/api/terminal/ws", get(terminal::terminal_ws))
}
