//! Notifications & alerting (DASH-06 + AUTO-07 core).
//!
//! A checker loop evaluates a small fixed rule set (memory/disk pressure,
//! stale backups, panel bound to all interfaces without 2FA) against live
//! telemetry every minute. New alerts land in an in-panel inbox
//! (`notifications.json`, bounded, `0600` — it also holds channel secrets)
//! and are dispatched to the configured channels: generic webhook and
//! Telegram, both via system `curl` with the config passed on stdin
//! (same secret-hygiene pattern as `tunnel.rs` — tokens never hit argv).
//! Email relay is intentionally deferred (needs an MTA/relay decision).

use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
    time::{Duration, SystemTime},
};

fn store_lock() -> std::sync::Arc<std::sync::Mutex<()>> {
    crate::platform::paths::named_lock("observability-notifications")
}
const MAX_ITEMS: usize = 200;
const DEDUPE_WINDOW_SECS: u64 = 24 * 3600;
fn backup_dir() -> std::path::PathBuf {
    crate::platform::paths::backup_dir()
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct NotifySettings {
    #[serde(default, with = "crate::core::secrets::sealed_string")]
    pub webhook_url: String,
    #[serde(default, with = "crate::core::secrets::sealed_string")]
    pub telegram_bot_token: String,
    #[serde(default)]
    pub telegram_chat_id: String,
    #[serde(default, with = "crate::core::secrets::sealed_string")]
    pub discord_webhook_url: String,
    #[serde(default, with = "crate::core::secrets::sealed_string")]
    pub slack_webhook_url: String,
    #[serde(default, with = "crate::core::secrets::sealed_string")]
    pub gotify_url: String,
    #[serde(default, with = "crate::core::secrets::sealed_string")]
    pub gotify_token: String,
    #[serde(default, with = "crate::core::secrets::sealed_string")]
    pub ntfy_url: String,
    #[serde(default, with = "crate::core::secrets::sealed_string")]
    pub ntfy_token: String,
    /// Optional event key filter (e.g. `["memory", "disk", "backups", "exposure"]`).
    /// Empty means send all events.
    #[serde(default)]
    pub events: Vec<String>,
}

pub fn valid_channel_url(url: &str) -> bool {
    let t = url.trim();
    if t.is_empty() {
        return true;
    }
    (t.starts_with("https://") || t.starts_with("http://"))
        && !t
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '\r' | '\n' | '"'))
}

pub fn event_allowed(settings: &NotifySettings, key: &str) -> bool {
    settings.events.is_empty() || settings.events.iter().any(|e| e == key || e == "*")
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Notification {
    pub id: String,
    pub ts: u64,
    pub key: String,
    pub title: String,
    pub detail: String,
    pub read: bool,
}

#[derive(Clone, Serialize, Deserialize, Default)]
struct Store {
    #[serde(default)]
    settings: NotifySettings,
    #[serde(default)]
    items: Vec<Notification>,
}

fn store_path() -> std::path::PathBuf {
    crate::platform::paths::config_file("notifications.json")
}

use crate::core::time::now_secs;

fn load() -> Store {
    crate::store::state_db::load("notifications", &store_path()).unwrap_or_default()
}

fn save(store: &Store) -> Result<(), String> {
    crate::store::state_db::save("notifications", &store_path(), store)
}

// ---------- pure alert logic ----------

#[derive(Clone)]
pub struct AlertInputs {
    pub mem_pct: f64,
    pub disk_pct: f64,
    pub disk_mount: String,
    pub backup_age_days: Option<u64>,
    pub panel_bind_all_interfaces: bool,
    pub totp_enabled: bool,
}

/// Conditions that currently hold. Pure — thresholds live here only.
pub fn active_conditions(i: &AlertInputs) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    if i.mem_pct > 95.0 {
        out.push((
            "memory".into(),
            "Memory pressure".into(),
            format!(
                "Memory at {:.0}% — top processes may need attention.",
                i.mem_pct
            ),
        ));
    }
    if i.disk_pct > 90.0 {
        out.push((
            "disk".into(),
            "Disk almost full".into(),
            format!("{} at {:.0}% used.", i.disk_mount, i.disk_pct),
        ));
    }
    match i.backup_age_days {
        None => out.push((
            "backups".into(),
            "No backups yet".into(),
            "No backup snapshots exist. Create one from Backups.".into(),
        )),
        Some(31..) => out.push((
            "backups".into(),
            "Backups stale".into(),
            "Latest backup is over 30 days old.".into(),
        )),
        _ => {}
    }
    if i.panel_bind_all_interfaces && !i.totp_enabled {
        out.push(("exposure".into(), "Panel exposed without 2FA".into(), "Panel binds all interfaces and 2FA is disabled. Enable 2FA in Settings and prefer LAN/Tunnel access.".into()));
    }
    out
}

/// Suppress repeat alerts for the same key inside the dedupe window.
pub fn should_alert(items: &[Notification], key: &str, now: u64) -> bool {
    !items
        .iter()
        .any(|n| n.key == key && now.saturating_sub(n.ts) < DEDUPE_WINDOW_SECS)
}

// ---------- dispatch (curl, secrets via stdin config) ----------

fn alert_text(n: &Notification) -> String {
    format!("[Carbon Panel] {} — {}", n.title, n.detail)
}

/// POST a JSON payload to `url` using `curl --config -` so URLs containing
/// tokens never appear in the process argument list.
fn curl_post_json(url: &str, payload: &str) -> bool {
    let config = format!("url = \"{}\"\nrequest = \"POST\"\nheader = \"Content-Type: application/json\"\ndata = \"{}\"\n", escape_curl(url), escape_curl(payload));
    curl_with_config(&config)
}

fn curl_with_config(config: &str) -> bool {
    let child = Command::new("curl")
        .args([
            "-sS",
            "-m",
            "15",
            "--config",
            "-",
            "-o",
            "/dev/null",
            "-w",
            "%{http_code}",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else { return false };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(config.as_bytes());
    }
    match child.wait_with_output() {
        Ok(out) => {
            let code = String::from_utf8_lossy(&out.stdout).trim().to_string();
            code.starts_with('2')
        }
        Err(_) => false,
    }
}

fn escape_curl(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn dispatch(settings: &NotifySettings, n: &Notification) -> Vec<String> {
    if !event_allowed(settings, &n.key) {
        return Vec::new();
    }
    dispatch_channels(settings, n)
}

/// Deliver to every configured channel without the event filter — used by
/// `POST /api/notifications/test`: the operator explicitly asked to test
/// channel connectivity, so a narrow `events` list must not silently
/// swallow it (previously a test with `events: ["alert"]` sent nothing and
/// reported success with `sent_via: []`).
fn dispatch_channels(settings: &NotifySettings, n: &Notification) -> Vec<String> {
    let mut sent = Vec::new();
    let text = alert_text(n);
    if !settings.webhook_url.trim().is_empty() {
        let payload = serde_json::json!({
            "source": "carbon-panel", "key": n.key, "title": n.title,
            "detail": n.detail, "ts": n.ts,
        })
        .to_string();
        if curl_post_json(settings.webhook_url.trim(), &payload) {
            sent.push("webhook".to_string());
        }
    }
    if !settings.discord_webhook_url.trim().is_empty() {
        let payload = serde_json::json!({ "content": text }).to_string();
        if curl_post_json(settings.discord_webhook_url.trim(), &payload) {
            sent.push("discord".to_string());
        }
    }
    if !settings.slack_webhook_url.trim().is_empty() {
        let payload = serde_json::json!({ "text": text }).to_string();
        if curl_post_json(settings.slack_webhook_url.trim(), &payload) {
            sent.push("slack".to_string());
        }
    }
    if !settings.gotify_url.trim().is_empty() && !settings.gotify_token.trim().is_empty() {
        let url = format!(
            "{}/message",
            settings.gotify_url.trim().trim_end_matches('/')
        );
        let payload = serde_json::json!({
            "title": format!("[Carbon] {}", n.title),
            "message": n.detail,
            "priority": 7
        })
        .to_string();
        let config = format!(
            "url = \"{}\"\nrequest = \"POST\"\nheader = \"Content-Type: application/json\"\nheader = \"X-Gotify-Key: {}\"\ndata = \"{}\"\n",
            escape_curl(&url),
            escape_curl(settings.gotify_token.trim()),
            escape_curl(&payload),
        );
        if curl_with_config(&config) {
            sent.push("gotify".to_string());
        }
    }
    if !settings.ntfy_url.trim().is_empty() {
        let mut config = format!(
            "url = \"{}\"\nrequest = \"POST\"\nheader = \"Title: {}\"\ndata = \"{}\"\n",
            escape_curl(settings.ntfy_url.trim()),
            escape_curl(&format!("Carbon: {}", n.title)),
            escape_curl(&n.detail),
        );
        if !settings.ntfy_token.trim().is_empty() {
            config.push_str(&format!(
                "header = \"Authorization: Bearer {}\"\n",
                escape_curl(settings.ntfy_token.trim())
            ));
        }
        if curl_with_config(&config) {
            sent.push("ntfy".to_string());
        }
    }
    if !settings.telegram_bot_token.trim().is_empty()
        && !settings.telegram_chat_id.trim().is_empty()
    {
        // Token travels inside the URL — keep it off argv via stdin config.
        let url = format!(
            "https://api.telegram.org/bot{}/sendMessage",
            settings.telegram_bot_token.trim()
        );
        let config = format!(
            "url = \"{}\"\nrequest = \"POST\"\ndata-urlencode = \"chat_id={}\"\ndata-urlencode = \"text={}\"\n",
            escape_curl(&url),
            escape_curl(settings.telegram_chat_id.trim()),
            escape_curl(&text),
        );
        if curl_with_config(&config) {
            sent.push("telegram".to_string());
        }
    }
    sent
}

// ---------- engine ----------

fn newest_backup_age_days() -> Option<u64> {
    let now = SystemTime::now();
    fs::read_dir(backup_dir())
        .ok()?
        .flatten()
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .filter_map(|m| m.modified().ok())
        .filter_map(|t| now.duration_since(t).ok())
        .map(|d| d.as_secs() / 86400)
        .min()
}

fn collect_inputs() -> AlertInputs {
    let snap = crate::features::observability::telemetry::collect_snapshot((0, 0)).0;
    let mem_pct = if snap.memory.total_kb > 0 {
        snap.memory.used_kb as f64 * 100.0 / snap.memory.total_kb as f64
    } else {
        0.0
    };
    let (disk_pct, disk_mount) = snap
        .disks
        .iter()
        .map(|d| {
            (
                if d.total_bytes > 0 {
                    d.used_bytes as f64 * 100.0 / d.total_bytes as f64
                } else {
                    0.0
                },
                d.mount.clone(),
            )
        })
        .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
        .unwrap_or((0.0, "/".to_string()));
    // Never `AuthState::load_or_default()` here: while uninitialized it mints
    // and logs a fresh setup token on every call, and only the startup
    // state's token is accepted by the setup wizard.
    let (bind_all, totp_enabled) = match crate::features::identity::auth::read_config_snapshot() {
        Some(cfg) => (
            cfg.bind.starts_with("0.0.0.0") || cfg.bind.starts_with("::"),
            cfg.totp_secret.is_some(),
        ),
        None => (false, false),
    };
    AlertInputs {
        mem_pct,
        disk_pct,
        disk_mount,
        backup_age_days: newest_backup_age_days(),
        panel_bind_all_interfaces: bind_all,
        totp_enabled,
    }
}

/// Evaluate conditions now; persist + dispatch any new alerts. Returns count created.
pub fn run_check() -> usize {
    let inputs = collect_inputs();
    let conditions = active_conditions(&inputs);
    let _lock = store_lock();
    let Ok(_guard) = _lock.lock() else {
        return 0;
    };
    let mut store = load();
    let now = now_secs();
    let mut created = Vec::new();
    for (key, title, detail) in conditions {
        if should_alert(&store.items, &key, now) {
            let n = Notification {
                id: format!("{key}-{now}"),
                ts: now,
                key,
                title,
                detail,
                read: false,
            };
            created.push(n.clone());
            store.items.push(n);
        }
    }
    if store.items.len() > MAX_ITEMS {
        let drop = store.items.len() - MAX_ITEMS;
        store.items.drain(0..drop);
    }
    let settings = store.settings.clone();
    if !created.is_empty() {
        let _ = save(&store);
    }
    drop(_guard);
    for n in &created {
        dispatch(&settings, n);
    }
    created.len()
}

pub fn spawn_checker() {
    tokio::spawn(async move {
        loop {
            run_check();
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });
}

// ---------- handlers ----------

pub async fn list_notifications() -> impl IntoResponse {
    let _lock = store_lock();
    let _guard = _lock.lock();
    let mut store = load();
    store.items.reverse();
    Json(store.items)
}

pub async fn mark_read(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let _lock = store_lock();
    let Ok(_guard) = _lock.lock() else {
        return crate::core::error::CarbonError::internal("lock poisoned").into_response();
    };
    let mut store = load();
    match store.items.iter_mut().find(|n| n.id == id) {
        Some(n) => {
            n.read = true;
            let _ = save(&store);
            (StatusCode::OK, Json(serde_json::json!({ "status": "ok" }))).into_response()
        }
        None => {
            crate::core::error::CarbonError::not_found("notification not found").into_response()
        }
    }
}

pub async fn check_now() -> impl IntoResponse {
    let created = tokio::task::spawn_blocking(run_check).await.unwrap_or(0);
    Json(serde_json::json!({ "status": "ok", "created": created }))
}

pub async fn get_settings() -> impl IntoResponse {
    let store = load();
    Json(serde_json::json!({
        "webhook_url": store.settings.webhook_url,
        "telegram_chat_id": store.settings.telegram_chat_id,
        "has_telegram_token": !store.settings.telegram_bot_token.trim().is_empty(),
        "discord_webhook_url": store.settings.discord_webhook_url,
        "slack_webhook_url": store.settings.slack_webhook_url,
        "gotify_url": store.settings.gotify_url,
        "has_gotify_token": !store.settings.gotify_token.trim().is_empty(),
        "ntfy_url": store.settings.ntfy_url,
        "has_ntfy_token": !store.settings.ntfy_token.trim().is_empty(),
        "events": store.settings.events,
    }))
}

#[derive(Deserialize)]
pub struct NotifySettingsBody {
    pub webhook_url: Option<String>,
    pub telegram_bot_token: Option<String>,
    pub telegram_chat_id: Option<String>,
    pub discord_webhook_url: Option<String>,
    pub slack_webhook_url: Option<String>,
    pub gotify_url: Option<String>,
    pub gotify_token: Option<String>,
    pub ntfy_url: Option<String>,
    pub ntfy_token: Option<String>,
    pub events: Option<Vec<String>>,
}

pub async fn save_settings(Json(body): Json<NotifySettingsBody>) -> impl IntoResponse {
    for u in [
        body.webhook_url.as_deref(),
        body.discord_webhook_url.as_deref(),
        body.slack_webhook_url.as_deref(),
        body.gotify_url.as_deref(),
        body.ntfy_url.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        if !valid_channel_url(u) {
            return crate::core::error::CarbonError::new(
                StatusCode::BAD_REQUEST,
                format!("invalid channel URL: {u}"),
            )
            .into_response();
        }
    }
    let _lock = store_lock();
    let Ok(_guard) = _lock.lock() else {
        return crate::core::error::CarbonError::internal("lock poisoned").into_response();
    };
    let mut store = load();
    if let Some(v) = body.webhook_url {
        store.settings.webhook_url = v.trim().to_string();
    }
    if let Some(v) = body.discord_webhook_url {
        store.settings.discord_webhook_url = v.trim().to_string();
    }
    if let Some(v) = body.slack_webhook_url {
        store.settings.slack_webhook_url = v.trim().to_string();
    }
    if let Some(v) = body.gotify_url {
        store.settings.gotify_url = v.trim().to_string();
    }
    if let Some(v) = body.gotify_token {
        if !v.trim().is_empty() {
            store.settings.gotify_token = v.trim().to_string();
        }
    }
    if let Some(v) = body.ntfy_url {
        store.settings.ntfy_url = v.trim().to_string();
    }
    if let Some(v) = body.ntfy_token {
        if !v.trim().is_empty() {
            store.settings.ntfy_token = v.trim().to_string();
        }
    }
    if let Some(v) = body.telegram_chat_id {
        store.settings.telegram_chat_id = v.trim().to_string();
    }
    // Empty token string means "keep existing" (UI never receives the secret back).
    if let Some(v) = body.telegram_bot_token {
        if !v.trim().is_empty() {
            store.settings.telegram_bot_token = v.trim().to_string();
        }
    }
    if let Some(ev) = body.events {
        store.settings.events = ev
            .into_iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
    }
    match save(&store) {
        Ok(()) => {
            crate::features::observability::activity::record(
                "notifications",
                "channel settings updated",
                "ok",
            );
            (StatusCode::OK, Json(serde_json::json!({ "status": "ok" }))).into_response()
        }
        Err(e) => crate::core::error::CarbonError::internal(e).into_response(),
    }
}

pub async fn test_send() -> impl IntoResponse {
    let settings = load().settings;
    let n = Notification {
        id: "test".into(),
        ts: now_secs(),
        key: "test".into(),
        title: "Test notification".into(),
        detail: "Carbon Panel notification channels are wired correctly.".into(),
        read: true,
    };
    let sent = tokio::task::spawn_blocking(move || dispatch_channels(&settings, &n))
        .await
        .unwrap_or_default();
    Json(serde_json::json!({ "status": "ok", "sent_via": sent }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs() -> AlertInputs {
        AlertInputs {
            mem_pct: 10.0,
            disk_pct: 10.0,
            disk_mount: "/".into(),
            backup_age_days: Some(1),
            panel_bind_all_interfaces: false,
            totp_enabled: true,
        }
    }

    #[test]
    fn conditions_fire_per_threshold() {
        assert!(active_conditions(&inputs()).is_empty());
        let mut i = inputs();
        i.mem_pct = 96.0;
        assert!(active_conditions(&i).iter().any(|(k, _, _)| k == "memory"));
        let mut i = inputs();
        i.disk_pct = 91.0;
        assert!(active_conditions(&i).iter().any(|(k, _, _)| k == "disk"));
        let mut i = inputs();
        i.backup_age_days = None;
        assert!(active_conditions(&i).iter().any(|(k, _, _)| k == "backups"));
        let mut i = inputs();
        i.backup_age_days = Some(45);
        assert!(active_conditions(&i).iter().any(|(k, _, _)| k == "backups"));
        let mut i = inputs();
        i.backup_age_days = Some(30);
        assert!(active_conditions(&i).iter().all(|(k, _, _)| k != "backups"));
    }

    #[test]
    fn exposure_only_without_totp() {
        let mut i = inputs();
        i.panel_bind_all_interfaces = true;
        i.totp_enabled = false;
        assert!(active_conditions(&i)
            .iter()
            .any(|(k, _, _)| k == "exposure"));
        i.totp_enabled = true;
        assert!(active_conditions(&i)
            .iter()
            .all(|(k, _, _)| k != "exposure"));
    }

    #[test]
    fn dedupe_window() {
        let items = vec![Notification {
            id: "x".into(),
            ts: 1000,
            key: "disk".into(),
            title: String::new(),
            detail: String::new(),
            read: false,
        }];
        assert!(!should_alert(&items, "disk", 1000 + 3600));
        assert!(should_alert(&items, "disk", 1000 + DEDUPE_WINDOW_SECS + 1));
        assert!(should_alert(&items, "memory", 1000));
    }

    #[test]
    fn curl_escape_blocks_quote_breakout() {
        assert_eq!(escape_curl("a\"b\\c"), "a\\\"b\\\\c");
    }
}
