//! Background task registry: every long-running loop is spawned from
//! `spawn_all()` here (single ownership point, Phase 2), plus the
//! graceful-shutdown signal future.

use crate::log;

/// Spawn all background loops: cron scheduler, metrics sampler,
/// notification checker, backup policy scheduler, ACME renewer,
/// uptime monitor loop.
pub fn spawn_all() {
    crate::cron::spawn_scheduler();
    crate::metrics::spawn_sampler();
    crate::notifications::spawn_checker();
    crate::backups::spawn_scheduler();
    crate::acme::spawn_renewer();
    crate::monitors::spawn_monitor_loop();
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
