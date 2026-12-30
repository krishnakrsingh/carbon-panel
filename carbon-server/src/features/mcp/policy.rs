//! Granular per-token policy engine, global agent kill-switch, and live
//! MCP session tracker.

use serde::{Deserialize, Serialize};
use std::{collections::HashMap, path::PathBuf, sync::Mutex};

// ---------- Global Panic Kill-Switch ----------

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct McpGlobalSettings {
    #[serde(default)]
    pub paused_all: bool,
    #[serde(default)]
    pub wait_for_approval_secs: u64,
}

fn settings_path() -> PathBuf {
    crate::platform::paths::config_file("mcp-settings.json")
}

pub fn load_settings() -> McpGlobalSettings {
    crate::store::state_db::load("mcp-settings", &settings_path()).unwrap_or(McpGlobalSettings {
        paused_all: false,
        wait_for_approval_secs: 60,
    })
}

pub fn save_settings(s: &McpGlobalSettings) -> Result<(), String> {
    let path = settings_path();
    crate::platform::paths::with_file_lock(&path, || {
        crate::store::state_db::save("mcp-settings", &path, s)
    })
}

pub fn is_globally_paused() -> bool {
    load_settings().paused_all
}

// ---------- Live Session Tracker ----------

#[derive(Clone, Serialize)]
pub struct LiveSession {
    pub token_id: String,
    pub token_name: String,
    pub client_ua: String,
    pub last_tool: String,
    pub calls: u64,
    pub first_seen_epoch: u64,
    pub last_seen_epoch: u64,
}

/// Per-`McpState` live session tracker for active MCP bearer tokens.
#[derive(Default)]
pub struct SessionTracker {
    sessions: Mutex<HashMap<String, LiveSession>>,
}

use crate::core::time::now_secs;

impl SessionTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_request(&self, token_id: &str, token_name: &str, ua: &str) {
        let now = now_secs();
        let mut map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let entry = map
            .entry(token_id.to_string())
            .or_insert_with(|| LiveSession {
                token_id: token_id.to_string(),
                token_name: token_name.to_string(),
                client_ua: ua.chars().take(80).collect(),
                last_tool: String::new(),
                calls: 0,
                first_seen_epoch: now,
                last_seen_epoch: now,
            });
        entry.last_seen_epoch = now;
        entry.calls = entry.calls.saturating_add(1);
        if !ua.is_empty() {
            entry.client_ua = ua.chars().take(80).collect();
        }
    }

    pub fn record_tool(&self, token_id: &str, tool: &str) {
        let now = now_secs();
        let mut map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = map.get_mut(token_id) {
            entry.last_tool = tool.to_string();
            entry.last_seen_epoch = now;
        }
    }

    pub fn list_sessions(&self) -> Vec<LiveSession> {
        let map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let mut list: Vec<LiveSession> = map.values().cloned().collect();
        list.sort_by_key(|s| std::cmp::Reverse(s.last_seen_epoch));
        list
    }
}
