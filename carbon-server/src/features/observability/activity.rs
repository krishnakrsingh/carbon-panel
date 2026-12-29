use axum::Json;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

/// Path to the bounded JSONL activity log (`<config-dir>/activity.log`).
fn activity_path() -> std::path::PathBuf {
    crate::paths::config_file("activity.log")
}

const MAX_ENTRIES: usize = 200;

static ACTIVITY_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Serialize, Deserialize)]
pub struct ActivityEvent {
    pub ts: u64,
    pub action: String,
    pub detail: String,
    pub status: String,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Append-only audit log (one JSON line per event) with single-generation
/// rotation at ~1 MiB. Appending avoids rewriting the whole history on
/// every mutating action and a torn write can only lose the last line.
const ROTATE_BYTES: u64 = 1024 * 1024;

fn rotated_path() -> std::path::PathBuf {
    let mut p = activity_path();
    p.set_extension("log.1");
    p
}

pub fn record(action: &str, detail: &str, status: &str) {
    let Ok(_guard) = ACTIVITY_LOCK.lock() else {
        return;
    };
    let path = activity_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let event = ActivityEvent {
        ts: now_secs(),
        action: action.to_string(),
        detail: detail.to_string(),
        status: status.to_string(),
    };
    let Ok(line) = serde_json::to_string(&event) else {
        return;
    };
    use std::io::Write;
    let append = |p: &std::path::Path| -> std::io::Result<()> {
        let mut f = fs::OpenOptions::new().create(true).append(true).open(p)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = f.set_permissions(fs::Permissions::from_mode(0o600));
        }
        writeln!(f, "{line}")
    };
    if append(&path).is_err() {
        return;
    }
    if fs::metadata(&path).map(|m| m.len()).unwrap_or(0) > ROTATE_BYTES {
        let _ = fs::rename(&path, rotated_path());
    }
}

fn read_all_unlocked() -> Vec<ActivityEvent> {
    let mut events = Vec::new();
    // Oldest (rotated) generation first, then the live file; keep memory
    // bounded by retaining only the newest MAX_ENTRIES*5 events.
    for p in [rotated_path(), activity_path()] {
        let Ok(raw) = fs::read_to_string(&p) else {
            continue;
        };
        events.extend(
            raw.lines()
                .filter_map(|l| serde_json::from_str::<ActivityEvent>(l).ok()),
        );
        if events.len() > MAX_ENTRIES * 5 {
            events.drain(0..events.len() - MAX_ENTRIES * 5);
        }
    }
    events
}

pub fn recent(limit: usize) -> Vec<ActivityEvent> {
    let Ok(_guard) = ACTIVITY_LOCK.lock() else {
        return Vec::new();
    };
    let mut events = read_all_unlocked();
    events.reverse();
    events.truncate(limit);
    events
}

pub async fn list_activity() -> Json<Vec<ActivityEvent>> {
    Json(recent(100))
}
