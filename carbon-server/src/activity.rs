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

pub fn record(action: &str, detail: &str, status: &str) {
    let Ok(_guard) = ACTIVITY_LOCK.lock() else { return };
    let path = activity_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let mut events = read_all_unlocked();
    events.push(ActivityEvent {
        ts: now_secs(),
        action: action.to_string(),
        detail: detail.to_string(),
        status: status.to_string(),
    });
    if events.len() > MAX_ENTRIES {
        let drop = events.len() - MAX_ENTRIES;
        events.drain(0..drop);
    }
    let mut buf = String::new();
    for ev in &events {
        if let Ok(line) = serde_json::to_string(ev) {
            buf.push_str(&line);
            buf.push('\n');
        }
    }
    let _ = fs::write(&path, buf);
}

fn read_all_unlocked() -> Vec<ActivityEvent> {
    let Ok(raw) = fs::read_to_string(activity_path()) else {
        return Vec::new();
    };
    raw.lines()
        .filter_map(|l| serde_json::from_str::<ActivityEvent>(l).ok())
        .collect()
}

pub async fn list_activity() -> Json<Vec<ActivityEvent>> {
    let Ok(_guard) = ACTIVITY_LOCK.lock() else {
        return Json(Vec::new());
    };
    let mut events = read_all_unlocked();
    events.reverse();
    events.truncate(100);
    Json(events)
}
