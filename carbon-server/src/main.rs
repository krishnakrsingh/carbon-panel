// Reorganisation Phase 1: kernel modules live in app/core/platform/store.
// Re-exported at the crate root so existing `crate::log::` / `crate::paths::`
// / `crate::state_db::` / `crate::ui::` call sites stay untouched during the
// moves; Phase 2 rewires them to the owning modules directly.
mod app;
mod core;
mod features;
mod platform;
mod store;

pub(crate) use app::static_ui as ui;
pub(crate) use core::log;
pub(crate) use features::backups::cloud_backup;
pub(crate) use features::backups::local as backups;
pub(crate) use features::backups::migration;
pub(crate) use features::catalog::templates as catalog;
pub(crate) use features::containers::docker;
pub(crate) use features::databases::db_ops;
pub(crate) use features::databases::engines as databases;
pub(crate) use features::deploys::detect;
pub(crate) use features::deploys::pipelines as deploys;
pub(crate) use features::edge::acme;
pub(crate) use features::edge::certs;
pub(crate) use features::edge::dns_check;
pub(crate) use features::edge::profile;
pub(crate) use features::edge::publish;
pub(crate) use features::edge::tunnel;
pub(crate) use features::host::cron;
pub(crate) use features::host::distro;
pub(crate) use features::host::files;
pub(crate) use features::host::hosts;
pub(crate) use features::host::network;
pub(crate) use features::host::packages;
pub(crate) use features::host::processes;
pub(crate) use features::host::services;
pub(crate) use features::host::terminal;
pub(crate) use features::host::updater;
pub(crate) use features::host::vpn;
pub(crate) use features::identity::auth;
pub(crate) use features::identity::sshkeys;
pub(crate) use features::identity::totp;
pub(crate) use features::mcp;
pub(crate) use features::observability::activity;
pub(crate) use features::observability::doctor;
pub(crate) use features::observability::journal;
pub(crate) use features::observability::metrics;
pub(crate) use features::observability::monitors;
pub(crate) use features::observability::notifications;
pub(crate) use features::observability::search;
pub(crate) use features::observability::telemetry;
pub(crate) use features::security::fail2ban;
pub(crate) use features::security::security_audit;
pub(crate) use features::security::ssh_hardening;
pub(crate) use features::security::tamper;
pub(crate) use features::security::waf;
pub(crate) use features::sites::site_analytics;
pub(crate) use features::sites::vhosts as sites;
pub(crate) use features::sites::wordpress;
pub(crate) use platform::paths;
pub(crate) use store::state_db;

use axum::{
    extract::DefaultBodyLimit,
    middleware,
    routing::{delete, get, post},
    Router,
};
use std::net::SocketAddr;

#[tokio::main]
async fn main() {
    if let Some(code) = app::cli::run_cli() {
        std::process::exit(code);
    }

    let auth_state = auth::AuthState::load_or_default();
    let cfg_bind = auth_state
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .bind
        .clone();
    let bind = match std::env::var("CARBON_BIND") {
        Ok(b) => b,
        Err(_) if !auth::is_initialized() => {
            log::info("setup", "first-run setup mode: listening on 127.0.0.1:18080 (forward via SSH or set CARBON_BIND explicitly) — enter the one-time setup token logged above in the web wizard");
            "127.0.0.1:18080".to_string()
        }
        Err(_) => cfg_bind,
    };
    let addr: SocketAddr = match bind.parse() {
        Ok(a) => a,
        Err(e) => {
            log::error("startup", &format!("invalid bind address '{bind}': {e}"));
            std::process::exit(2);
        }
    };

    app::tasks::spawn_all();

    // Install the MCP control plane: shared scoped-token store, guarded exec
    // limits and the agent workspace. Must run before any /mcp route is served.
    let mcp_state = std::sync::Arc::new(mcp::McpState::new(
        mcp::TokenStore::load(),
        auth_state.clone(),
    ));

    let protected = Router::new()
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
        .route("/api/telemetry/history", get(metrics::get_history))
        .route("/api/telemetry", get(telemetry::get_telemetry))
        .route("/api/telemetry/stream", get(telemetry::stream_telemetry))
        .route("/api/activity", get(activity::list_activity))
        // File Manager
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
        // Docker & Compose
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
        // Websites (Nginx vhosts managed by Carbon)
        .route(
            "/api/sites",
            get(sites::list_sites).post(sites::create_site),
        )
        .route(
            "/api/sites/{id}/config",
            get(sites::site_config).put(sites::update_site_config),
        )
        .route(
            "/api/sites/{id}/rules",
            axum::routing::put(sites::update_site_rules),
        )
        .route(
            "/api/sites/{id}/options",
            axum::routing::put(sites::update_site_options),
        )
        .route(
            "/api/sites/{id}/upload-zip",
            // Axum's default 2 MiB body limit would reject real site zips
            // before the handler's own 100 MiB cap ever runs; raise it only
            // on this route, not globally for JSON endpoints.
            post(sites::upload_static_zip).layer(DefaultBodyLimit::max(100 * 1024 * 1024)),
        )
        .route("/api/sites/{id}/{action}", post(sites::site_action))
        .route(
            "/api/sites/{name}/analytics",
            get(site_analytics::get_site_analytics),
        )
        .route("/api/sites/{name}/logs", get(site_analytics::get_site_logs))
        // Databases
        .route("/api/databases", get(databases::list_databases))
        .route(
            "/api/databases/{id}/names",
            get(databases::list_database_names),
        )
        .route(
            "/api/databases/{id}/databases",
            post(databases::create_database),
        )
        .route(
            "/api/databases/{id}/databases/{name}",
            delete(databases::drop_database),
        )
        .route("/api/databases/{id}/dump", post(databases::dump_database))
        .route(
            "/api/databases/{id}/restore",
            post(databases::restore_database),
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
        // Processes & System Logs
        .route("/api/processes", get(processes::list_processes))
        .route(
            "/api/processes/{pid}/signal",
            post(processes::signal_process),
        )
        .route("/api/logs/units", get(journal::list_units))
        .route("/api/logs/journal", get(journal::get_journal))
        .route("/api/logs/journal/ws", get(journal::journal_ws))
        // Network, Firewall & Hardware/Wi-Fi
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
        // Backups & Snapshots
        .route("/api/backups", get(backups::list_backups))
        .route("/api/backups/create", post(backups::create_backup))
        .route(
            "/api/backups/{name}/download",
            get(backups::download_backup),
        )
        .route("/api/backups/{name}", delete(backups::delete_backup))
        .route("/api/backups/{name}/restore", post(backups::restore_backup))
        .route(
            "/api/backups/policies",
            get(backups::list_policies).post(backups::create_policy),
        )
        .route("/api/backups/policies/{id}", delete(backups::delete_policy))
        .route(
            "/api/backups/policies/{id}/run",
            post(backups::run_policy_now),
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
        // Security Suite (WAF, Fail2ban, Tamper, Audit, SSH Hardening)
        .route("/api/security/waf", get(waf::get_waf).post(waf::save_waf))
        .route("/api/security/waf/block", post(waf::block_ip))
        .route("/api/security/waf/hits", get(waf::get_waf_hits))
        .route("/api/security/fail2ban", get(fail2ban::get_status))
        .route("/api/security/fail2ban/ban", post(fail2ban::ban_ip))
        .route(
            "/api/security/fail2ban/ban/{ip}",
            delete(fail2ban::unban_ip),
        )
        .route(
            "/api/security/tamper",
            get(tamper::list_watches).post(tamper::add_watch),
        )
        .route("/api/security/tamper/{id}", delete(tamper::delete_watch))
        .route("/api/security/tamper/{id}/scan", post(tamper::scan_watch))
        .route(
            "/api/security/tamper/{id}/rebaseline",
            post(tamper::rebaseline_watch),
        )
        .route("/api/security/tamper/{id}/lock", post(tamper::set_lock))
        .route("/api/security/audit", get(security_audit::run_audit))
        .route(
            "/api/security/audit/fix/{id}",
            post(security_audit::apply_fix),
        )
        .route("/api/vpn/status", get(vpn::get_status))
        .route("/api/vpn/tailscale/up", post(vpn::tailscale_up))
        .route("/api/vpn/tailscale/down", post(vpn::tailscale_down))
        .route(
            "/api/security/ssh",
            get(ssh_hardening::get_ssh_hardening).post(ssh_hardening::apply_ssh_hardening),
        )
        // Uptime Monitors
        .route(
            "/api/monitors",
            get(monitors::list_monitors).post(monitors::create_monitor),
        )
        .route(
            "/api/monitors/{id}",
            axum::routing::put(monitors::update_monitor).delete(monitors::delete_monitor),
        )
        .route(
            "/api/monitors/{id}/check",
            post(monitors::check_monitor_now),
        )
        // Multi-host switcher (single operator)
        .route("/api/hosts", get(hosts::list_hosts).post(hosts::add_host))
        .route("/api/hosts/{id}", delete(hosts::delete_host))
        // TLS certificates
        .route(
            "/api/certs",
            get(certs::list_certs).post(certs::upload_cert),
        )
        .route("/api/certs/{id}", delete(certs::delete_cert))
        // ACME / Let's Encrypt
        .route(
            "/api/certs/acme/account",
            get(acme::get_acme_account).post(acme::save_acme_account),
        )
        .route("/api/certs/acme/issue", post(acme::issue_acme))
        .route("/api/certs/acme/renew", post(acme::renew_acme))
        .route("/api/certs/acme/revoke", post(acme::revoke_acme))
        // Notifications & alert channels
        .route("/api/notifications", get(notifications::list_notifications))
        .route("/api/notifications/check", post(notifications::check_now))
        .route("/api/notifications/test", post(notifications::test_send))
        .route(
            "/api/notifications/settings",
            get(notifications::get_settings).post(notifications::save_settings),
        )
        .route(
            "/api/notifications/{id}/read",
            post(notifications::mark_read),
        )
        // SSH authorised keys (current user)
        .route(
            "/api/ssh-keys",
            get(sshkeys::get_keys).post(sshkeys::post_key),
        )
        .route("/api/ssh-keys/remove", post(sshkeys::remove_key_handler))
        // Packages & Power
        .route("/api/packages/updates", get(packages::list_updates))
        .route("/api/packages/installed", get(packages::list_installed))
        .route("/api/packages/refresh", post(packages::refresh_updates))
        .route("/api/packages/install", post(packages::install_package))
        .route("/api/packages/remove", post(packages::remove_package))
        .route("/api/system/host", get(packages::get_host))
        .route("/api/system/hostname", post(packages::set_hostname))
        .route("/api/system/timezone", post(packages::set_timezone))
        .route("/api/system/power", post(packages::system_power))
        .route("/api/system/doctor", get(doctor::get_doctor))
        .route("/api/system/diagnostics", get(doctor::get_diagnostics))
        .route("/api/system/version", get(updater::get_version))
        .route("/api/system/update", post(updater::perform_update))
        .route(
            "/api/system/profile",
            get(profile::get_profile).post(profile::update_profile),
        )
        .route("/api/system/panel-domain", post(profile::set_panel_domain))
        .route("/api/domains/check", get(dns_check::check_dns))
        .route(
            "/api/publish",
            get(publish::get_publish_info).post(publish::publish_app),
        )
        .route("/api/search", get(search::global_search))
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
        .route(
            "/api/docker/templates/custom",
            post(catalog::create_custom_template),
        )
        .route(
            "/api/docker/templates/custom/{id}",
            delete(catalog::delete_custom_template),
        )
        // Git Webhook Auto-Deploy
        .route(
            "/api/deploys",
            get(deploys::list_deploys).post(deploys::create_deploy),
        )
        .route("/api/deploys/branches", get(deploys::list_branches))
        .route("/api/deploys/detect", post(deploys::detect_deploy))
        .route(
            "/api/deploys/{id}",
            axum::routing::put(deploys::update_deploy).delete(deploys::delete_deploy),
        )
        .route("/api/deploys/{id}/preview", post(deploys::upsert_preview))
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
        .route("/api/deploys/{id}/trigger", post(deploys::trigger_deploy))
        .route("/api/deploys/{id}/cancel", post(deploys::cancel_deploy))
        .route(
            "/api/deploys/{id}/deploy-key",
            get(deploys::get_deploy_key)
                .post(deploys::generate_deploy_key)
                .delete(deploys::delete_deploy_key),
        )
        .route(
            "/api/deploys/{id}/trigger/async",
            post(deploys::trigger_deploy_async),
        )
        .route(
            "/api/deploys/{id}/logs/stream",
            get(deploys::stream_deploy_logs),
        )
        .route("/api/deploys/{id}/rollback", post(deploys::rollback_deploy))
        // Services
        .route("/api/services", get(services::list_services))
        .route(
            "/api/services/{name}/{action}",
            post(services::service_action),
        )
        // 1-Click Cloudflare Tunnel Publisher
        .route(
            "/api/tunnels/config",
            get(tunnel::get_config_status).post(tunnel::save_config),
        )
        .route("/api/tunnels/test", post(tunnel::test_connection))
        .route(
            "/api/tunnels/dns",
            get(tunnel::list_dns_records).post(tunnel::create_dns_record),
        )
        .route("/api/tunnels/dns/{id}", delete(tunnel::delete_dns_record))
        .route("/api/tunnels/routes", get(tunnel::list_routes))
        .route("/api/tunnels/publish", post(tunnel::publish_route))
        .route("/api/tunnels/route", delete(tunnel::delete_route))
        .route("/api/tunnels/discover", post(tunnel::discover))
        .route("/api/tunnels/bootstrap", post(tunnel::bootstrap))
        .route(
            "/api/tunnels/quick",
            get(tunnel::list_quick_tunnels).post(tunnel::start_quick_tunnel),
        )
        .route("/api/tunnels/quick/{id}", delete(tunnel::stop_quick_tunnel))
        // Cron Scheduler
        .route("/api/crons", get(cron::list_crons).post(cron::create_cron))
        .route(
            "/api/crons/{id}",
            axum::routing::put(cron::update_cron).delete(cron::delete_cron),
        )
        .route("/api/crons/{id}/toggle", post(cron::toggle_cron))
        .route("/api/crons/{id}/run", post(cron::run_cron_now))
        // PTY Terminal (xterm.js)
        .route("/api/terminal/ws", get(terminal::terminal_ws))
        // MCP token management (operator-only; inherits the session guard below)
        .merge(mcp::rest_router(mcp_state.clone()))
        .route_layer(middleware::from_fn_with_state(
            auth_state.clone(),
            auth::require_auth,
        ));

    let app = Router::new()
        .route("/healthz", get(app::health::healthz))
        .route("/readyz", get(app::health::healthz))
        .route("/livez", get(app::health::livez))
        .route(
            "/api/monitors/status-config",
            get(monitors::get_status_config).put(monitors::update_status_config),
        )
        .route("/status", get(monitors::public_status))
        .route("/status.xml", get(monitors::public_status_rss))
        .route("/api/auth/setup/status", get(auth::setup_status))
        .route("/api/auth/setup", post(auth::setup))
        .route("/api/auth/login", post(auth::login))
        .route("/api/auth/logout", post(auth::logout))
        .route("/api/auth/me", get(auth::me))
        // Public HMAC-verified GitHub webhook endpoint
        .route("/api/hooks/deploy/{id}", post(deploys::webhook_deploy))
        // MCP discovery, OAuth 2.1, magic pairing, and Streamable-HTTP endpoint.
        .merge(mcp::public_router(mcp_state.clone()))
        .merge(mcp::router(mcp_state))
        .merge(protected)
        .fallback(ui::static_handler)
        .layer(middleware::from_fn(app::middleware::security_headers))
        .with_state(auth_state);

    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            log::error("startup", &format!("failed to bind {addr}: {e}"));
            std::process::exit(2);
        }
    };
    log::info(
        "startup",
        &format!(
            "carbon v{} listening on http://{addr}",
            env!("CARGO_PKG_VERSION")
        ),
    );
    let server = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(app::tasks::shutdown_signal());
    match server.await {
        Ok(()) => log::info("shutdown", "server stopped cleanly"),
        Err(e) => {
            log::error("server", &format!("server error: {e}"));
            std::process::exit(1);
        }
    }
}
