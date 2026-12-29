//! Background task registry: every long-running loop is spawned from
//! `spawn_all()` here (single ownership point, Phase 2), plus the
//! graceful-shutdown signal future.

use crate::core::log;

/// Spawn all background loops: cron scheduler, metrics sampler,
/// notification checker, backup policy scheduler, ACME renewer,
/// uptime monitor loop.
pub fn spawn_all() {
    crate::features::host::cron::spawn_scheduler();
    crate::features::observability::metrics::spawn_sampler();
    crate::features::observability::notifications::spawn_checker();
    crate::features::backups::local::spawn_scheduler();
    crate::features::edge::acme::spawn_renewer();
    crate::features::observability::monitors::spawn_monitor_loop();
}

pub async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            let _ = sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
    log::info("shutdown", "signal received, draining connections");
}
