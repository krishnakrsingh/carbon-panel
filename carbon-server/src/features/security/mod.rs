//! Feature `security` (Phase-1 move; layering split in Phase 3 — see docs/planning/FILE_MAP.md).

pub mod fail2ban;
pub mod security_audit;
pub mod ssh_hardening;
pub mod tamper;
pub mod waf;

/// router routes owned by this feature (assembled in `app::router`).
pub fn router() -> axum::Router<crate::features::identity::auth::AuthState> {
    use axum::routing::{delete, get, post};
    axum::Router::new()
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
        .route(
            "/api/security/ssh",
            get(ssh_hardening::get_ssh_hardening).post(ssh_hardening::apply_ssh_hardening),
        )
}
