mod acme;
mod activity;
mod auth;
mod backups;
mod certs;
mod cron;
mod databases;
mod deploys;
mod doctor;
mod docker;
mod files;
mod journal;
mod mcp;
mod metrics;
mod network;
mod notifications;
mod packages;
mod paths;
mod processes;
mod services;
mod sites;
mod sshkeys;
mod telemetry;
mod terminal;
mod totp;
mod tunnel;
mod ui;

use axum::{
    middleware,
    routing::{delete, get, post},
    Json, Router,
};
use serde::Serialize;
use std::net::SocketAddr;

#[derive(Serialize)]
struct HealthResponse {
    service: &'static str,
    version: &'static str,
    status: &'static str,
    arch: &'static str,
    pid: u32,
}

async fn healthz() -> Json<HealthResponse> {
    Json(HealthResponse {
        service: "carbon",
        version: env!("CARGO_PKG_VERSION"),
        status: "ok",
        arch: std::env::consts::ARCH,
        pid: std::process::id(),
    })
}

fn run_cli() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("serve");
    match cmd {
        "serve" => None,
        "version" => {
            println!("carbon v{}", env!("CARGO_PKG_VERSION"));
            Some(0)
        }
        "init" => {
            let mut user = "admin".to_string();
            let mut password = String::new();
            let mut bind = "0.0.0.0:18080".to_string();
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--user" if i + 1 < args.len() => { user = args[i + 1].clone(); i += 2; }
                    "--password" if i + 1 < args.len() => { password = args[i + 1].clone(); i += 2; }
                    "--bind" if i + 1 < args.len() => { bind = args[i + 1].clone(); i += 2; }
                    _ => i += 1,
                }
            }
            if password.len() < 6 {
                eprintln!("error: --password must be at least 6 characters");
                return Some(1);
            }
            let mut cfg = auth::default_config(&user, &password);
            cfg.bind = bind;
            match auth::save_config(&cfg) {
                Ok(_) => { println!("Initialized Carbon Panel config for '{user}' at {}", auth::config_path().display()); Some(0) }
                Err(e) => { eprintln!("failed to save config: {e}"); Some(1) }
            }
        }
        "reset-password" => {
            let mut password = String::new();
            let mut i = 2;
            while i < args.len() {
                if args[i] == "--password" && i + 1 < args.len() { password = args[i + 1].clone(); i += 2; } else { i += 1; }
            }
            if password.len() < 6 {
                eprintln!("error: --password must be at least 6 characters");
                return Some(1);
            }
            let state = auth::AuthState::load_or_default();
            let mut cfg = state.config.lock().unwrap().clone();
            cfg.password_hash = auth::hash_password(&password).expect("hash password");
            cfg.session_secret = auth::random_hex(32);
            match auth::save_config(&cfg) {
                Ok(_) => { println!("Password updated for '{}'", cfg.username); Some(0) }
                Err(e) => { eprintln!("failed to save config: {e}"); Some(1) }
            }
        }
        "mcp-token" => Some(run_mcp_token_cli(&args)),
        _ => {
            eprintln!("Usage: carbon [serve | version | init --user U --password P --bind ADDR | reset-password --password P | mcp-token <create|list|revoke>]");
            Some(1)
        }
    }
}

/// Manage MCP bearer tokens from the CLI, mirroring the Settings UI.
fn run_mcp_token_cli(args: &[String]) -> i32 {
    let store = mcp::TokenStore::load();
    match args.get(2).map(|s| s.as_str()).unwrap_or("") {
        "create" => {
            let mut name = String::new();
            let mut scopes: Vec<String> = Vec::new();
            let mut days: Option<u64> = None;
            let mut i = 3;
            while i < args.len() {
                match args[i].as_str() {
                    "--name" if i + 1 < args.len() => { name = args[i + 1].clone(); i += 2; }
                    "--scopes" if i + 1 < args.len() => {
                        scopes = args[i + 1]
                            .split(',')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                        i += 2;
                    }
                    "--days" if i + 1 < args.len() => { days = args[i + 1].parse().ok(); i += 2; }
                    _ => i += 1,
                }
            }
            if scopes.is_empty() {
                scopes = vec!["read".to_string()];
            }
            let expires = mcp::TokenStore::expiry_from_days(days);
            match store.create(&name, scopes, expires) {
                Ok((record, token)) => {
                    activity::record(
                        "mcp.token.create",
                        &format!("CLI created MCP token '{}'", record.name),
                        "ok",
                    );
                    println!("MCP token created for '{}'", record.name);
                    println!("  id:      {}", record.id);
                    println!("  scopes:  {}", record.scopes.join(", "));
                    match record.expires_epoch {
                        Some(exp) => println!("  expires: {exp} (epoch)"),
                        None => println!("  expires: never"),
                    }
                    println!("\nToken (shown once, store it securely):\n{token}\n");
                    0
                }
                Err(e) => { eprintln!("error: {e}"); 1 }
            }
        }
        "list" => {
            let tokens = store.list();
            if tokens.is_empty() {
                println!("No MCP tokens yet.");
                println!("Create one with: carbon mcp-token create --name \"agent\" --scopes read,deploy");
                return 0;
            }
            println!("{:<14} {:<20} {:<28} {:<8} {}", "ID", "NAME", "SCOPES", "ACTIVE", "DISPLAY");
            for t in tokens {
                println!(
                    "{:<14} {:<20} {:<28} {:<8} {}",
                    t.id, t.name, t.scopes.join(","), t.is_active(), t.display
                );
            }
            0
        }
        "revoke" => {
            let mut id = String::new();
            let mut i = 3;
            while i < args.len() {
                if args[i] == "--id" && i + 1 < args.len() {
                    id = args[i + 1].clone();
                    i += 2;
                } else {
                    if id.is_empty() && !args[i].starts_with("--") {
                        id = args[i].clone();
                    }
                    i += 1;
                }
            }
            if id.is_empty() {
                eprintln!("error: --id is required");
                return 1;
            }
            match store.revoke(&id) {
                Ok(true) => {
                    activity::record("mcp.token.revoke", &format!("CLI revoked MCP token {id}"), "ok");
                    println!("Revoked MCP token {id}");
                    0
                }
                Ok(false) => { eprintln!("token not found: {id}"); 1 }
                Err(e) => { eprintln!("error: {e}"); 1 }
            }
        }
        _ => {
            eprintln!("Usage: carbon mcp-token <create|list|revoke>");
            eprintln!("  create --name NAME [--scopes read,deploy] [--days N]");
            eprintln!("  list");
            eprintln!("  revoke --id ID");
            1
        }
    }
}

#[tokio::main]
async fn main() {
    if let Some(code) = run_cli() {
        std::process::exit(code);
    }

    let auth_state = auth::AuthState::load_or_default();
    let cfg_bind = auth_state.config.lock().unwrap().bind.clone();
    let bind = std::env::var("CARBON_BIND").unwrap_or(cfg_bind);
    let addr: SocketAddr = bind.parse().expect("invalid bind address");

    cron::spawn_scheduler();
    metrics::spawn_sampler();
    notifications::spawn_checker();
    backups::spawn_scheduler();
    acme::spawn_renewer();

    // Install the MCP control plane: shared scoped-token store, guarded exec
    // limits and the agent workspace. Must run before any /mcp route is served.
    mcp::init(std::sync::Arc::new(mcp::McpState::new(mcp::TokenStore::load())));

    let protected = Router::new()
        .route("/api/auth/password", post(auth::change_password))
        .route("/api/auth/totp", get(auth::totp_status))
        .route("/api/auth/totp/setup", post(auth::totp_setup))
        .route("/api/auth/totp/enable", post(auth::totp_enable))
        .route("/api/auth/totp/disable", post(auth::totp_disable))
        .route("/api/auth/access", get(auth::get_access))
        .route("/api/auth/access", post(auth::save_access))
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
        .route("/api/files/download", get(files::download_file))
        .route("/api/files/compress", post(files::compress_files))
        .route("/api/files/extract", post(files::extract_archive))
        .route("/api/files/delete", delete(files::delete_path))
        .route("/api/files/bulk-delete", post(files::bulk_delete))
        .route("/api/files/chmod", post(files::chmod_path))
        // Docker & Compose
        .route("/api/docker/containers", get(docker::list_containers))
        .route("/api/docker/containers/create", post(docker::create_container))
        .route("/api/docker/containers/{id}/{action}", post(docker::container_action))
        .route("/api/docker/containers/{id}/inspect", get(docker::inspect_container))
        .route("/api/docker/containers/{id}/stats", get(docker::container_stats))
        .route("/api/docker/containers/{id}/logs", get(docker::container_logs))
        .route("/api/docker/containers/{id}/logs/ws", get(docker::container_logs_ws))
        .route("/api/docker/stacks", get(docker::list_stacks))
        .route("/api/docker/stacks/{name}", delete(docker::delete_stack))
        // Websites (Nginx vhosts managed by Carbon)
        .route("/api/sites", get(sites::list_sites).post(sites::create_site))
        .route("/api/sites/{id}/config", get(sites::site_config))
        .route("/api/sites/{id}/{action}", post(sites::site_action))
        // Databases
        .route("/api/databases", get(databases::list_databases))
        // Processes & System Logs
        .route("/api/processes", get(processes::list_processes))
        .route("/api/processes/{pid}/signal", post(processes::signal_process))
        .route("/api/logs/units", get(journal::list_units))
        .route("/api/logs/journal", get(journal::get_journal))
        .route("/api/logs/journal/ws", get(journal::journal_ws))
        // Network, Firewall & Hardware/Wi-Fi
        .route("/api/network/ports", get(network::list_ports))
        .route("/api/network/firewall", get(network::get_firewall))
        .route("/api/network/wifi", get(network::get_wifi))
        // Backups & Snapshots
        .route("/api/backups", get(backups::list_backups))
        .route("/api/backups/create", post(backups::create_backup))
        .route("/api/backups/{name}/download", get(backups::download_backup))
        .route("/api/backups/{name}", delete(backups::delete_backup))
        .route("/api/backups/{name}/restore", post(backups::restore_backup))
        .route("/api/backups/policies", get(backups::list_policies).post(backups::create_policy))
        .route("/api/backups/policies/{id}", delete(backups::delete_policy))
        .route("/api/backups/policies/{id}/run", post(backups::run_policy_now))
        // TLS certificates
        .route("/api/certs", get(certs::list_certs).post(certs::upload_cert))
        .route("/api/certs/{id}", delete(certs::delete_cert))
        // ACME / Let's Encrypt
        .route("/api/certs/acme/account", get(acme::get_acme_account).post(acme::save_acme_account))
        .route("/api/certs/acme/issue", post(acme::issue_acme))
        .route("/api/certs/acme/renew", post(acme::renew_acme))
        // Notifications & alert channels
        .route("/api/notifications", get(notifications::list_notifications))
        .route("/api/notifications/check", post(notifications::check_now))
        .route("/api/notifications/test", post(notifications::test_send))
        .route("/api/notifications/settings", get(notifications::get_settings).post(notifications::save_settings))
        .route("/api/notifications/{id}/read", post(notifications::mark_read))
        // SSH authorised keys (current user)
        .route("/api/ssh-keys", get(sshkeys::get_keys).post(sshkeys::post_key))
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
        // Git Webhook Auto-Deploy
        .route("/api/deploys", get(deploys::list_deploys).post(deploys::create_deploy))
        .route("/api/deploys/{id}", delete(deploys::delete_deploy))
        .route("/api/deploys/{id}/trigger", post(deploys::trigger_deploy))
        // Services
        .route("/api/services", get(services::list_services))
        .route("/api/services/{name}/{action}", post(services::service_action))
        // 1-Click Cloudflare Tunnel Publisher
        .route("/api/tunnels/config", get(tunnel::get_config_status).post(tunnel::save_config))
        .route("/api/tunnels/test", post(tunnel::test_connection))
        .route("/api/tunnels/routes", get(tunnel::list_routes))
        .route("/api/tunnels/publish", post(tunnel::publish_route))
        .route("/api/tunnels/route", delete(tunnel::delete_route))
        // Cron Scheduler
        .route("/api/crons", get(cron::list_crons).post(cron::create_cron))
        .route("/api/crons/{id}", delete(cron::delete_cron))
        .route("/api/crons/{id}/run", post(cron::run_cron_now))
        // PTY Terminal (xterm.js)
        .route("/api/terminal/ws", get(terminal::terminal_ws))
        // MCP token management (operator-only; inherits the session guard below)
        .merge(mcp::rest_router())
        .route_layer(middleware::from_fn_with_state(auth_state.clone(), auth::require_auth));

    let app = Router::new()
        .route("/healthz", get(healthz))
        .route("/api/auth/login", post(auth::login))
        .route("/api/auth/logout", post(auth::logout))
        .route("/api/auth/me", get(auth::me))
        // Public HMAC-verified GitHub webhook endpoint
        .route("/api/hooks/deploy/{id}", post(deploys::webhook_deploy))
        // MCP Streamable-HTTP endpoint — carries its own bearer-token middleware.
        .merge(mcp::router(mcp::state()))
        .merge(protected)
        .fallback(ui::static_handler)
        .with_state(auth_state);

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind carbon listener");
    println!("carbon v{} listening on http://{addr}", env!("CARGO_PKG_VERSION"));
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
        .await
        .expect("server error");
}
