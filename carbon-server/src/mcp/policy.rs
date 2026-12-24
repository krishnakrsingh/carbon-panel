//! Granular per-token policy engine, global agent kill-switch, and live
//! MCP session tracker.

use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    net::IpAddr,
    path::PathBuf,
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

#[allow(dead_code)]
fn default_mode() -> String {
    "privileged".to_string()
}

#[allow(dead_code)]
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TokenPolicy {
    /// `"strict"` | `"privileged"` (default) | `"auto"` | `"read_only"`
    #[serde(default = "default_mode")]
    pub approval_mode: String,
    #[serde(default)]
    pub allowed_paths: Vec<String>,
    #[serde(default)]
    pub allowed_command_prefixes: Vec<String>,
    #[serde(default)]
    pub forced_approval_patterns: Vec<String>,
    #[serde(default)]
    pub allowed_cidrs: Vec<String>,
    #[serde(default)]
    pub paused: bool,
}

impl Default for TokenPolicy {
    fn default() -> Self {
        Self {
            approval_mode: default_mode(),
            allowed_paths: Vec::new(),
            allowed_command_prefixes: Vec::new(),
            forced_approval_patterns: Vec::new(),
            allowed_cidrs: Vec::new(),
            paused: false,
        }
    }
}

#[allow(dead_code)]
impl TokenPolicy {
    pub fn path_allowed(&self, path: &str) -> bool {
        if self.allowed_paths.is_empty() {
            return true;
        }
        let norm = path.trim().replace('\\', "/");
        self.allowed_paths.iter().any(|prefix| {
            let p = prefix.trim().trim_end_matches('/');
            !p.is_empty() && (norm == p || norm.starts_with(&format!("{p}/")))
        })
    }

    pub fn cidr_allowed(&self, ip: IpAddr) -> bool {
        if self.allowed_cidrs.is_empty() {
            return true;
        }
        self.allowed_cidrs
            .iter()
            .any(|entry| ip_matches_cidr(ip, entry.trim()))
    }

    pub fn command_forced_approval(&self, cmd: &str) -> bool {
        let low = cmd.to_ascii_lowercase();
        self.forced_approval_patterns
            .iter()
            .any(|pat| !pat.trim().is_empty() && low.contains(&pat.trim().to_ascii_lowercase()))
    }

    pub fn command_auto_allowed(&self, cmd: &str) -> bool {
        if self.allowed_command_prefixes.is_empty() || self.command_forced_approval(cmd) {
            return false;
        }
        let t = cmd.trim();
        self.allowed_command_prefixes
            .iter()
            .any(|pref| !pref.is_empty() && t.starts_with(pref))
    }
}

#[allow(dead_code)]
pub fn ip_matches_cidr(ip: IpAddr, entry: &str) -> bool {
    if let Some((net_s, bits_s)) = entry.split_once('/') {
        let (Ok(net), Ok(bits)) = (net_s.parse::<IpAddr>(), bits_s.parse::<u32>()) else {
            return false;
        };
        match (ip, net) {
            (IpAddr::V4(a), IpAddr::V4(b)) if bits <= 32 => {
                if bits == 0 {
                    return true;
                }
                let mask = u32::MAX << (32 - bits);
                (u32::from(a) & mask) == (u32::from(b) & mask)
            }
            (IpAddr::V6(a), IpAddr::V6(b)) if bits <= 128 => {
                if bits == 0 {
                    return true;
                }
                let mask = u128::MAX << (128 - bits);
                (u128::from(a) & mask) == (u128::from(b) & mask)
            }
            _ => false,
        }
    } else {
        entry.parse::<IpAddr>().is_ok_and(|target| target == ip)
    }
}

// ---------- Global Panic Kill-Switch ----------

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct McpGlobalSettings {
    #[serde(default)]
    pub paused_all: bool,
    #[serde(default)]
    pub wait_for_approval_secs: u64,
}

fn settings_path() -> PathBuf {
    crate::paths::config_file("mcp-settings.json")
}

pub fn load_settings() -> McpGlobalSettings {
    fs::read_to_string(settings_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(McpGlobalSettings {
            paused_all: false,
            wait_for_approval_secs: 60,
        })
}

pub fn save_settings(s: &McpGlobalSettings) -> Result<(), String> {
    let path = settings_path();
    crate::paths::with_file_lock(&path, || {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        crate::paths::atomic_write(
            &path,
            serde_json::to_string_pretty(s).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }
        Ok(())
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

static SESSIONS: OnceLock<Mutex<HashMap<String, LiveSession>>> = OnceLock::new();

fn sessions_map() -> &'static Mutex<HashMap<String, LiveSession>> {
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn record_request(token_id: &str, token_name: &str, ua: &str) {
    let now = now_secs();
    let mut map = sessions_map().lock().unwrap_or_else(|e| e.into_inner());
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

pub fn record_tool(token_id: &str, tool: &str) {
    let now = now_secs();
    let mut map = sessions_map().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(entry) = map.get_mut(token_id) {
        entry.last_tool = tool.to_string();
        entry.last_seen_epoch = now;
    }
}

pub fn list_sessions() -> Vec<LiveSession> {
    let map = sessions_map().lock().unwrap_or_else(|e| e.into_inner());
    let mut list: Vec<LiveSession> = map.values().cloned().collect();
    list.sort_by_key(|s| std::cmp::Reverse(s.last_seen_epoch));
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_and_command_policies() {
        let p = TokenPolicy {
            allowed_paths: vec!["/home/arduino/sites/app".into()],
            allowed_command_prefixes: vec!["git ".into(), "docker compose ps".into()],
            forced_approval_patterns: vec!["rm -rf".into()],
            allowed_cidrs: vec!["10.0.0.0/8".into(), "127.0.0.1".into()],
            ..Default::default()
        };
        assert!(p.path_allowed("/home/arduino/sites/app/index.html"));
        assert!(!p.path_allowed("/etc/passwd"));
        assert!(p.command_auto_allowed("git status"));
        assert!(!p.command_auto_allowed("git clean && rm -rf /"));
        assert!(!p.command_auto_allowed("curl evil.sh"));
        assert!(p.cidr_allowed("10.1.2.3".parse().unwrap()));
        assert!(p.cidr_allowed("127.0.0.1".parse().unwrap()));
        assert!(!p.cidr_allowed("8.8.8.8".parse().unwrap()));
    }
}
