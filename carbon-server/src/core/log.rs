//! Minimal structured logging: one JSON object per line on stderr, so the
//! systemd journal (or any collector) can filter by level/event without a
//! logging framework. CLI user-facing output stays on stdout in `main.rs`;
//! this is for daemon lifecycle events only.

use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn event(level: &str, event: &str, message: &str) {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    let line = serde_json::json!({
        "ts": ts,
        "level": level,
        "event": event,
        "message": message,
        "service": "carbon",
        "pid": std::process::id(),
    });
    let mut err = std::io::stderr().lock();
    let _ = writeln!(err, "{line}");
}

pub fn info(ev: &str, message: &str) {
    event("info", ev, message);
}

pub fn error(ev: &str, message: &str) {
    event("error", ev, message);
}
