//! Feature `observability`: telemetry, monitors, notifications, logs, activity, diagnostics.

pub mod activity;
pub mod doctor;
pub mod journal;
pub mod metrics;
pub mod monitors;
pub mod notifications;
pub mod search;
pub mod telemetry;

/// router routes owned by this feature (assembled in `app::router`).
pub fn router() -> axum::Router<crate::features::identity::auth::AuthState> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/api/telemetry/history", get(metrics::get_history))
        .route("/api/telemetry", get(telemetry::get_telemetry))
        .route("/api/telemetry/stream", get(telemetry::stream_telemetry))
        .route("/api/activity", get(activity::list_activity))
        .route("/api/activity/export", get(activity::export_activity))
        .route("/api/activity/verify", get(activity::verify_activity))
        .route("/api/logs/units", get(journal::list_units))
        .route("/api/logs/journal", get(journal::get_journal))
        .route("/api/logs/journal/ws", get(journal::journal_ws))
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
        .route("/api/system/doctor", get(doctor::get_doctor))
        .route("/api/system/diagnostics", get(doctor::get_diagnostics))
        .route("/api/search", get(search::global_search))
}

/// public_router routes owned by this feature (assembled in `app::router`).
pub fn public_router() -> axum::Router<crate::features::identity::auth::AuthState> {
    use axum::routing::get;
    axum::Router::new()
        .route(
            "/api/monitors/status-config",
            get(monitors::get_status_config).put(monitors::update_status_config),
        )
        .route("/status", get(monitors::public_status))
        .route("/status.xml", get(monitors::public_status_rss))
}
