//! Feature `edge` (Phase-1 move; layering split in Phase 3 — see docs/planning/FILE_MAP.md).

pub mod acme;
mod acme_handlers;
mod acme_proto;
pub mod certs;
mod certs_pem;
pub mod cf_zone;
pub mod dns_check;
pub mod profile;
pub mod publish;
pub mod tunnel;
mod tunnel_ops;

/// router routes owned by this feature (assembled in `app::router`).
pub fn router() -> axum::Router<crate::features::identity::auth::AuthState> {
    use axum::routing::{delete, get, post};
    axum::Router::new()
        .route(
            "/api/certs",
            get(certs::list_certs).post(certs::upload_cert),
        )
        .route("/api/certs/{id}", delete(certs::delete_cert))
        .route(
            "/api/certs/acme/account",
            get(acme::get_acme_account).post(acme::save_acme_account),
        )
        .route("/api/certs/acme/issue", post(acme::issue_acme))
        .route("/api/certs/acme/renew", post(acme::renew_acme))
        .route("/api/certs/acme/revoke", post(acme::revoke_acme))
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
        .route(
            "/api/tunnels/config",
            get(tunnel::get_config_status).post(tunnel::save_config),
        )
        .route("/api/tunnels/test", post(tunnel::test_connection))
        .route(
            "/api/tunnels/dns",
            get(tunnel::list_dns_records).post(tunnel::create_dns_record),
        )
        .route("/api/tunnels/dns/upsert", post(cf_zone::upsert_dns_handler))
        .route("/api/tunnels/dns/{id}", delete(tunnel::delete_dns_record))
        .route("/api/tunnels/zone", get(cf_zone::get_zone_handler))
        .route(
            "/api/tunnels/zone/ssl-mode",
            post(cf_zone::set_ssl_mode_handler),
        )
        .route(
            "/api/tunnels/zone/purge-cache",
            post(cf_zone::purge_cache_handler),
        )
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
}
