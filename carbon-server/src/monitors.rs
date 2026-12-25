//! Uptime & SSL monitoring (free equivalent of 1Panel Pro / aaPanel Pro
//! Website Monitoring). Lightweight Tokio probes (HTTP/HTTPS/TCP) with
//! bounded JSONL history, uptime %, and optional read-only `/status` view.

use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::PathBuf,
    process::Command,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Serialize, Deserialize)]
pub struct Monitor {
    pub id: String,
    pub name: String,
    pub kind: String, // "http" | "tcp"
    pub target: String,
    pub interval_secs: u64,
    pub expected_status: u16,
    pub enabled: bool,
    pub public: bool,
    #[serde(default)]
    pub last_status: String, // "up" | "down" | "unknown"
    #[serde(default)]
    pub last_latency_ms: u64,
    #[serde(default)]
    pub last_checked_epoch: u64,
    #[serde(default)]
    pub last_code: u16,
    #[serde(default)]
    pub checks_total: u64,
    #[serde(default)]
    pub checks_up: u64,
    #[serde(default)]
    pub recent_ok: Vec<bool>,
}

#[derive(Serialize, Deserialize)]
struct MonitorSample {
    ts: u64,
    id: String,
    up: bool,
    latency_ms: u64,
    code: u16,
}

fn monitors_path() -> PathBuf {
    crate::paths::config_file("monitors.json")
}

fn history_path() -> PathBuf {
    crate::paths::config_file("monitors.jsonl")
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn valid_monitor_target(kind: &str, target: &str) -> bool {
    let t = target.trim();
    if t.is_empty() || t.len() > 256 || t.chars().any(char::is_whitespace) {
        return false;
    }
    match kind {
        "http" => t.starts_with("http://") || t.starts_with("https://"),
        "tcp" => t
            .split_once(':')
            .map(|(h, p)| !h.is_empty() && p.parse::<u16>().is_ok())
            .unwrap_or(false),
        _ => false,
    }
}

pub fn uptime_pct(up: u64, total: u64) -> f64 {
    if total == 0 {
        100.0
    } else {
        (up as f64 * 10000.0 / total as f64).round() / 100.0
    }
}

pub fn load_monitors() -> Vec<Monitor> {
    fs::read_to_string(monitors_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_monitors(list: &[Monitor]) -> Result<(), String> {
    let path = monitors_path();
    crate::paths::with_file_lock(&path, || {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        crate::paths::atomic_write(
            &path,
            serde_json::to_string_pretty(list).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())
    })
}

fn append_sample(s: &MonitorSample) {
    let path = history_path();
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        if let Ok(line) = serde_json::to_string(s) {
            let _ = writeln!(f, "{line}");
        }
    }
    // Keep bounded (~2 MB)
    if let Ok(m) = fs::metadata(&path) {
        if m.len() > 2 * 1024 * 1024 {
            if let Ok(text) = fs::read_to_string(&path) {
                let tail: Vec<&str> = text.lines().rev().take(5000).collect();
                let rebuilt = tail.into_iter().rev().collect::<Vec<_>>().join("\n") + "\n";
                let _ = crate::paths::atomic_write(&path, rebuilt);
            }
        }
    }
}

async fn probe_once(m: &Monitor) -> (bool, u64, u16) {
    let start = Instant::now();
    if m.kind == "tcp" {
        let addr = m.target.clone();
        let res = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            tokio::net::TcpStream::connect(&addr),
        )
        .await;
        let ok = matches!(res, Ok(Ok(_)));
        return (
            ok,
            start.elapsed().as_millis() as u64,
            if ok { 200 } else { 0 },
        );
    }
    let url = m.target.clone();
    let expected = m.expected_status;
    let out = tokio::task::spawn_blocking(move || {
        Command::new("curl")
            .args([
                "-sS",
                "-o",
                "/dev/null",
                "-w",
                "%{http_code}",
                "--max-time",
                "10",
                &url,
            ])
            .output()
    })
    .await;
    let code: u16 = match out {
        Ok(Ok(o)) => String::from_utf8_lossy(&o.stdout)
            .trim()
            .parse()
            .unwrap_or(0),
        _ => 0,
    };
    let ok = if expected == 0 {
        (200..400).contains(&code)
    } else {
        code == expected
    };
    (ok, start.elapsed().as_millis() as u64, code)
}

pub fn spawn_monitor_loop() {
    tokio::spawn(async move {
        loop {
            let now = now_secs();
            let mut list = load_monitors();
            let mut changed = false;
            for m in list.iter_mut() {
                if !m.enabled {
                    continue;
                }
                if now.saturating_sub(m.last_checked_epoch) < m.interval_secs.max(30) {
                    continue;
                }
                let prev = m.last_status.clone();
                let (up, lat, code) = probe_once(m).await;
                m.last_status = if up { "up" } else { "down" }.to_string();
                m.last_latency_ms = lat;
                m.last_checked_epoch = now;
                m.last_code = code;
                m.checks_total = m.checks_total.saturating_add(1);
                if up {
                    m.checks_up = m.checks_up.saturating_add(1);
                }
                append_sample(&MonitorSample {
                    ts: now,
                    id: m.id.clone(),
                    up,
                    latency_ms: lat,
                    code,
                });
                if prev != m.last_status && !prev.is_empty() && prev != "unknown" {
                    crate::activity::record(
                        "monitor",
                        &format!(
                            "{} transitioned {} -> {} (code {code}, {lat}ms)",
                            m.name, prev, m.last_status
                        ),
                        if up { "ok" } else { "err" },
                    );
                }
                changed = true;
            }
            if changed {
                let _ = save_monitors(&list);
            }
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        }
    });
}

pub async fn list_monitors() -> impl IntoResponse {
    let items: Vec<serde_json::Value> = load_monitors()
        .into_iter()
        .map(|m| {
            let up_pct = uptime_pct(m.checks_up, m.checks_total);
            serde_json::json!({
                "id": m.id,
                "name": m.name,
                "kind": m.kind,
                "target": m.target,
                "interval_secs": m.interval_secs,
                "expected_status": m.expected_status,
                "enabled": m.enabled,
                "public": m.public,
                "last_status": m.last_status,
                "last_latency_ms": m.last_latency_ms,
                "last_checked_epoch": m.last_checked_epoch,
                "last_code": m.last_code,
                "uptime_pct": up_pct,
                "checks_total": m.checks_total,
                "recent_ok": m.recent_ok,
            })
        })
        .collect();
    Json(serde_json::json!({ "monitors": items }))
}

#[derive(Clone, Serialize, Deserialize)]
pub struct StatusPageConfig {
    #[serde(default = "default_status_title")]
    pub title: String,
    #[serde(default = "default_status_accent")]
    pub accent_color: String,
    #[serde(default)]
    pub banner: String,
}

fn default_status_title() -> String {
    "Service Status".to_string()
}

fn default_status_accent() -> String {
    "#171717".to_string()
}

impl Default for StatusPageConfig {
    fn default() -> Self {
        Self {
            title: default_status_title(),
            accent_color: default_status_accent(),
            banner: String::new(),
        }
    }
}

fn status_config_path() -> PathBuf {
    crate::paths::config_file("status_page.json")
}

pub fn load_status_config() -> StatusPageConfig {
    fs::read_to_string(status_config_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub async fn get_status_config() -> impl IntoResponse {
    Json(load_status_config())
}

pub async fn update_status_config(Json(cfg): Json<StatusPageConfig>) -> impl IntoResponse {
    let clean = StatusPageConfig {
        title: if cfg.title.trim().is_empty() {
            default_status_title()
        } else {
            cfg.title.trim().chars().take(80).collect()
        },
        accent_color: if cfg.accent_color.starts_with('#') && cfg.accent_color.len() <= 7 {
            cfg.accent_color
        } else {
            default_status_accent()
        },
        banner: cfg.banner.trim().chars().take(280).collect(),
    };
    let path = status_config_path();
    match crate::paths::atomic_write(
        &path,
        serde_json::to_string_pretty(&clean).unwrap_or_default(),
    ) {
        Ok(_) => (StatusCode::OK, Json(serde_json::json!(clean))).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

/// Public read-only status endpoint (exposes ONLY monitors marked `public: true`,
/// never URLs, IPs, or host metadata).
pub async fn public_status() -> impl IntoResponse {
    let cfg = load_status_config();
    let items: Vec<serde_json::Value> = load_monitors()
        .into_iter()
        .filter(|m| m.public && m.enabled)
        .map(|m| {
            serde_json::json!({
                "name": m.name,
                "status": m.last_status,
                "uptime_pct": uptime_pct(m.checks_up, m.checks_total),
                "latency_ms": m.last_latency_ms,
                "last_checked_epoch": m.last_checked_epoch,
                "recent_ok": m.recent_ok,
            })
        })
        .collect();
    Json(serde_json::json!({
        "title": cfg.title,
        "accent_color": cfg.accent_color,
        "banner": cfg.banner,
        "updated_epoch": now_secs(),
        "services": items,
    }))
}

/// Public RSS feed for monitors marked `public: true` (`MON-05`).
pub async fn public_status_rss() -> impl IntoResponse {
    let cfg = load_status_config();
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let items: String = load_monitors()
        .into_iter()
        .filter(|m| m.public && m.enabled)
        .map(|m| {
            format!(
                "<item><title>{} — {}</title><description>Uptime {}%, latency {}ms</description><guid isPermaLink=\"false\">{}-{}</guid></item>",
                esc(&m.name),
                esc(&m.last_status),
                uptime_pct(m.checks_up, m.checks_total),
                m.last_latency_ms,
                esc(&m.id),
                m.last_checked_epoch
            )
        })
        .collect();
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><rss version=\"2.0\"><channel><title>{}</title><description>{}</description>{}</channel></rss>",
        esc(&cfg.title),
        esc(&cfg.banner),
        items
    );
    (
        StatusCode::OK,
        [(
            axum::http::header::CONTENT_TYPE,
            "application/rss+xml; charset=utf-8",
        )],
        xml,
    )
}

#[derive(Deserialize)]
pub struct CreateMonitorBody {
    pub name: String,
    #[serde(default = "default_kind")]
    pub kind: String,
    pub target: String,
    #[serde(default = "default_interval")]
    pub interval_secs: u64,
    #[serde(default)]
    pub expected_status: u16,
    #[serde(default)]
    pub public: bool,
}

fn default_kind() -> String {
    "http".to_string()
}
fn default_interval() -> u64 {
    60
}

pub async fn create_monitor(Json(body): Json<CreateMonitorBody>) -> impl IntoResponse {
    let name = body.name.trim().to_string();
    let kind = body.kind.trim().to_ascii_lowercase();
    let target = body.target.trim().to_string();
    if name.is_empty() || !valid_monitor_target(&kind, &target) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "valid name and http(s):// URL or host:port required" })),
        )
            .into_response();
    }
    let id = format!("mon-{}", now_secs() % 1_000_000);
    let m = Monitor {
        id: id.clone(),
        name,
        kind,
        target,
        interval_secs: body.interval_secs.clamp(30, 3600),
        expected_status: body.expected_status,
        enabled: true,
        public: body.public,
        last_status: "unknown".into(),
        last_latency_ms: 0,
        last_checked_epoch: 0,
        last_code: 0,
        checks_total: 0,
        checks_up: 0,
        recent_ok: Vec::new(),
    };
    let mut list = load_monitors();
    list.push(m.clone());
    if let Err(e) = save_monitors(&list) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    Json(serde_json::json!({ "status": "created", "monitor": m })).into_response()
}

#[derive(Deserialize)]
pub struct UpdateMonitorBody {
    pub name: Option<String>,
    pub target: Option<String>,
    pub kind: Option<String>,
    pub interval_secs: Option<u64>,
    pub public: Option<bool>,
    pub enabled: Option<bool>,
}

pub async fn update_monitor(
    AxumPath(id): AxumPath<String>,
    Json(body): Json<UpdateMonitorBody>,
) -> impl IntoResponse {
    let mut list = load_monitors();
    let Some(pos) = list.iter().position(|m| m.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "monitor not found" })),
        )
            .into_response();
    };
    let next_kind = body
        .kind
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_else(|| list[pos].kind.clone());
    let next_target = body
        .target
        .as_deref()
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| list[pos].target.clone());
    if !valid_monitor_target(&next_kind, &next_target) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "valid http(s):// URL or host:port required" })),
        )
            .into_response();
    }
    if let Some(n) = body
        .name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        list[pos].name = n;
    }
    list[pos].kind = next_kind;
    list[pos].target = next_target;
    if let Some(iv) = body.interval_secs {
        list[pos].interval_secs = iv.clamp(30, 3600);
    }
    if let Some(p) = body.public {
        list[pos].public = p;
    }
    if let Some(e) = body.enabled {
        list[pos].enabled = e;
    }
    let updated = list[pos].clone();
    let _ = save_monitors(&list);
    (StatusCode::OK, Json(serde_json::json!(updated))).into_response()
}

pub async fn delete_monitor(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut list = load_monitors();
    let before = list.len();
    list.retain(|m| m.id != id);
    if list.len() == before {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "monitor not found" })),
        )
            .into_response();
    }
    let _ = save_monitors(&list);
    Json(serde_json::json!({ "status": "deleted" })).into_response()
}

pub async fn check_monitor_now(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut list = load_monitors();
    let Some(pos) = list.iter().position(|m| m.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "monitor not found" })),
        )
            .into_response();
    };
    let (up, lat, code) = probe_once(&list[pos]).await;
    list[pos].last_status = if up { "up" } else { "down" }.to_string();
    list[pos].last_latency_ms = lat;
    list[pos].last_checked_epoch = now_secs();
    list[pos].last_code = code;
    list[pos].checks_total += 1;
    if up {
        list[pos].checks_up += 1;
    }
    list[pos].recent_ok.push(up);
    if list[pos].recent_ok.len() > 24 {
        let extra = list[pos].recent_ok.len() - 24;
        list[pos].recent_ok.drain(0..extra);
    }
    let _ = save_monitors(&list);
    Json(serde_json::json!({
        "status": list[pos].last_status,
        "latency_ms": lat,
        "code": code,
        "uptime_pct": uptime_pct(list[pos].checks_up, list[pos].checks_total),
    }))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_target_and_uptime_math() {
        assert!(valid_monitor_target("http", "https://example.com/healthz"));
        assert!(valid_monitor_target("tcp", "127.0.0.1:5432"));
        assert!(!valid_monitor_target("http", "ftp://bad"));
        assert!(!valid_monitor_target("tcp", "no-port"));
        assert_eq!(uptime_pct(99, 100), 99.0);
        assert_eq!(uptime_pct(0, 0), 100.0);
    }
}
