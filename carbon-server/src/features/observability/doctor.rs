//! System Doctor (DASH-07): read-only operator diagnostics.
//!
//! One call collects the checks a single-operator sysadmin actually runs
//! after an incident or a fresh install — memory/disk pressure, load,
//! Docker reachability, failed systemd units, firewall readability, backup
//! recency, panel bind exposure, config permissions, thermals. Every check
//! is classified by a small pure function so thresholds are unit-testable
//! without a host; only the thin collection layer touches the system.

use axum::{extract::State, Json};
use serde::Serialize;
use std::{
    fs,
    path::Path,
    process::Command,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Serialize)]
pub struct DoctorCheck {
    pub id: &'static str,
    pub label: &'static str,
    pub status: &'static str, // "ok" | "warn" | "err" | "info"
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

#[derive(Clone, Serialize, Default)]
pub struct DoctorSummary {
    pub ok: usize,
    pub warn: usize,
    pub err: usize,
    pub info: usize,
}

#[derive(Clone, Serialize)]
pub struct DoctorReport {
    pub generated_at: u64,
    pub checks: Vec<DoctorCheck>,
    pub summary: DoctorSummary,
}

fn backup_dir() -> std::path::PathBuf {
    crate::platform::paths::backup_dir()
}
const DAY_SECS: u64 = 24 * 3600;

fn check(
    id: &'static str,
    label: &'static str,
    status: &'static str,
    detail: String,
    hint: Option<&str>,
) -> DoctorCheck {
    DoctorCheck {
        id,
        label,
        status,
        detail,
        hint: hint.map(str::to_string),
    }
}

// ---------- pure classifiers (unit-tested) ----------

fn pct(part: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        part as f64 * 100.0 / total as f64
    }
}

pub fn status_for_memory(used_kb: u64, total_kb: u64) -> &'static str {
    if total_kb == 0 {
        return "info";
    }
    let p = pct(used_kb, total_kb);
    if p > 95.0 {
        "err"
    } else if p > 85.0 {
        "warn"
    } else {
        "ok"
    }
}

pub fn status_for_disk(used_bytes: u64, total_bytes: u64) -> &'static str {
    if total_bytes == 0 {
        return "info";
    }
    let p = pct(used_bytes, total_bytes);
    if p > 90.0 {
        "err"
    } else if p > 80.0 {
        "warn"
    } else {
        "ok"
    }
}

pub fn status_for_load(load_one: f64, cores: usize) -> &'static str {
    if cores == 0 {
        return "info";
    }
    let ratio = load_one / cores as f64;
    if ratio > 2.0 {
        "err"
    } else if ratio > 1.0 {
        "warn"
    } else {
        "ok"
    }
}

pub fn status_for_backup_age(age: Option<Duration>) -> &'static str {
    match age {
        None => "warn",
        Some(d) if d.as_secs() <= 7 * DAY_SECS => "ok",
        Some(d) if d.as_secs() <= 30 * DAY_SECS => "warn",
        Some(_) => "err",
    }
}

/// (status, hint) for the panel's bind host part.
pub fn bind_assessment(host: &str) -> (&'static str, Option<&'static str>) {
    match host {
        "127.0.0.1" | "::1" | "localhost" => ("ok", None),
        "0.0.0.0" | "::" | "" => (
            "warn",
            Some("Reachable on all interfaces. Keep it on LAN/VPN or behind a Cloudflare Tunnel — never expose :18080 to the internet."),
        ),
        _ => ("info", Some("Bound to a specific interface address.")),
    }
}

pub fn summarise(checks: &[DoctorCheck]) -> DoctorSummary {
    let mut s = DoctorSummary::default();
    for c in checks {
        match c.status {
            "ok" => s.ok += 1,
            "warn" => s.warn += 1,
            "err" => s.err += 1,
            _ => s.info += 1,
        }
    }
    s
}

fn fmt_uptime(secs: f64) -> String {
    let s = secs as u64;
    if s >= DAY_SECS {
        format!("{}d {}h", s / DAY_SECS, (s % DAY_SECS) / 3600)
    } else if s >= 3600 {
        format!("{}h {}m", s / 3600, (s % 3600) / 60)
    } else {
        format!("{}m", s / 60)
    }
}

// ---------- collection layer (thin, system-touching) ----------

fn run_capture(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).output().ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        None
    }
}

fn newest_backup_age(dir: &Path) -> Option<Duration> {
    let now = SystemTime::now();
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .filter_map(|m| m.modified().ok())
        .filter_map(|t| now.duration_since(t).ok())
        .min()
}

#[cfg(unix)]
fn docker_socket_status() -> (&'static str, String, Option<&'static str>) {
    let path = Path::new("/var/run/docker.sock");
    if !path.exists() {
        return (
            "err",
            "Docker socket /var/run/docker.sock not found".into(),
            Some("Start Docker: systemctl start docker"),
        );
    }
    match std::os::unix::net::UnixStream::connect(&path) {
        Ok(_) => ("ok", "Docker socket reachable".into(), None),
        Err(e) => (
            "warn",
            format!("Docker socket exists but connect failed: {e}"),
            Some("Check socket permissions / docker daemon health"),
        ),
    }
}

#[cfg(not(unix))]
fn docker_socket_status() -> (&'static str, String, Option<&'static str>) {
    ("info", "Docker socket check is Linux-only".into(), None)
}

fn collect_checks(bind: String) -> Vec<DoctorCheck> {
    let mut checks = Vec::new();
    let snap = crate::features::observability::telemetry::collect_snapshot((0, 0)).0;

    // Memory
    {
        let status = status_for_memory(snap.memory.used_kb, snap.memory.total_kb);
        checks.push(check(
            "memory",
            "Memory",
            status,
            format!(
                "{}% used ({} / {} MiB)",
                pct(snap.memory.used_kb, snap.memory.total_kb) as u64,
                snap.memory.used_kb / 1024,
                snap.memory.total_kb / 1024
            ),
            if status == "ok" {
                None
            } else {
                Some("Look at top processes (SYS-01) or container limits (APP-08).")
            },
        ));
    }
    // Disk (worst mount)
    {
        match snap
            .disks
            .iter()
            .max_by_key(|d| pct(d.used_bytes, d.total_bytes) as u64)
        {
            Some(d) => {
                let status = status_for_disk(d.used_bytes, d.total_bytes);
                checks.push(check(
                    "disk",
                    "Disk",
                    status,
                    format!(
                        "{}: {}% used ({:.1} GiB free)",
                        d.mount,
                        pct(d.used_bytes, d.total_bytes) as u64,
                        d.free_bytes as f64 / 1_073_741_824.0
                    ),
                    if status == "ok" {
                        None
                    } else {
                        Some("Prune images/volumes or run the disk-usage analyser (FILE-06).")
                    },
                ));
            }
            None => checks.push(check(
                "disk",
                "Disk",
                "info",
                "No disk stats available".into(),
                None,
            )),
        }
    }
    // Load
    {
        let status = status_for_load(snap.load.one, snap.cpu_cores);
        checks.push(check(
            "load",
            "Load",
            status,
            format!("load {:.2} on {} cores", snap.load.one, snap.cpu_cores),
            None,
        ));
    }
    // Uptime
    {
        let status = if snap.uptime_secs < 300.0 {
            "info"
        } else {
            "ok"
        };
        checks.push(check(
            "uptime",
            "Uptime",
            status,
            fmt_uptime(snap.uptime_secs),
            None,
        ));
    }
    // Thermal (only when the platform exposes it)
    if let Some(mc) = snap.cpu_temp_mc {
        let c = mc / 1000;
        let status = if c >= 95 {
            "err"
        } else if c >= 80 {
            "warn"
        } else {
            "ok"
        };
        checks.push(check(
            "thermal",
            "CPU temperature",
            status,
            format!("{c} °C"),
            if status == "ok" {
                None
            } else {
                Some("Check airflow/heatsink; sustained heat throttles ARM boards.")
            },
        ));
    }
    // Docker
    {
        let (status, detail, hint) = docker_socket_status();
        checks.push(check("docker", "Docker", status, detail, hint));
    }
    // Failed systemd units
    {
        match run_capture("systemctl", &["--failed", "--no-legend", "--plain"]) {
            Some(out) => {
                let failed: Vec<&str> = out.lines().filter(|l| !l.trim().is_empty()).collect();
                let (status, detail) = if failed.is_empty() {
                    ("ok", "No failed systemd units".to_string())
                } else {
                    (
                        "warn",
                        format!("{} failed unit(s): {}", failed.len(), failed.join(", ")),
                    )
                };
                checks.push(check(
                    "failed_units",
                    "Failed services",
                    status,
                    detail,
                    if status == "ok" {
                        None
                    } else {
                        Some("Inspect them in System Logs (SYS-04).")
                    },
                ));
            }
            None => checks.push(check(
                "failed_units",
                "Failed services",
                "info",
                "systemctl unavailable or no failed units reported".into(),
                None,
            )),
        }
    }
    // Firewall readability
    {
        match Command::new("iptables").args(["-L", "-n"]).output() {
            Ok(out) if out.status.success() => {
                let rules = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .count();
                checks.push(check(
                    "firewall",
                    "Firewall",
                    "ok",
                    format!("iptables readable ({rules} lines)"),
                    None,
                ));
            }
            Ok(_) => checks.push(check(
                "firewall",
                "Firewall",
                "warn",
                "iptables present but not readable".into(),
                Some("Run the panel as root (default systemd unit) to read rules."),
            )),
            Err(_) => checks.push(check(
                "firewall",
                "Firewall",
                "info",
                "iptables not found on this host".into(),
                None,
            )),
        }
    }
    // Backups recency
    {
        let age = newest_backup_age(&backup_dir());
        let status = status_for_backup_age(age);
        let detail = match age {
            Some(d) => format!("Latest backup {}d ago", d.as_secs() / DAY_SECS),
            None => "No backups found".to_string(),
        };
        checks.push(check(
            "backups",
            "Backups",
            status,
            detail,
            if status == "ok" {
                None
            } else {
                Some("Create a snapshot (Backups) or set a schedule (BACK-02).")
            },
        ));
    }
    // Panel bind exposure
    {
        let host = bind
            .rsplit(':')
            .nth(1)
            .unwrap_or("")
            .trim_matches(|c| c == '[' || c == ']');
        let host = if bind.starts_with('[') {
            bind.split(']').next().unwrap_or("").trim_start_matches('[')
        } else {
            host
        };
        let (status, hint) = bind_assessment(host);
        checks.push(check(
            "panel_bind",
            "Panel bind",
            status,
            format!("Listening on {bind}"),
            hint,
        ));
    }
    // Config file permissions (unix)
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        match fs::metadata(crate::features::identity::auth::config_path()) {
            Ok(m) => {
                let mode = m.permissions().mode() & 0o777;
                let (status, hint) = if mode == 0o600 {
                    ("ok", None)
                } else {
                    ("warn", Some("Panel config holds secrets; chmod 600 it (the panel fixes this on password/2FA changes)."))
                };
                checks.push(check(
                    "config_perms",
                    "Config permissions",
                    status,
                    format!("config.json mode {mode:o}"),
                    hint,
                ));
            }
            Err(_) => checks.push(check(
                "config_perms",
                "Config permissions",
                "info",
                "config.json not readable from here".into(),
                None,
            )),
        }
    }

    checks
}

pub async fn get_doctor(
    State(auth): State<crate::features::identity::auth::AuthState>,
) -> Json<DoctorReport> {
    let bind = auth
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .bind
        .clone();
    let checks = tokio::task::spawn_blocking(move || collect_checks(bind))
        .await
        .unwrap_or_default();
    let summary = summarise(&checks);
    Json(DoctorReport {
        generated_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
        checks,
        summary,
    })
}

pub fn redact_line(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let sensitive = [
        "password",
        "passwd",
        "secret",
        "token",
        "api_key",
        "apikey",
        "authorization",
        "bearer ",
        "private key",
        "cookie",
    ];
    if sensitive.iter().any(|k| lower.contains(k)) {
        "[redacted]".to_string()
    } else {
        line.to_string()
    }
}

pub async fn get_diagnostics(
    State(auth): State<crate::features::identity::auth::AuthState>,
) -> impl axum::response::IntoResponse {
    let bind = auth
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .bind
        .clone();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    let bundle = tokio::task::spawn_blocking(move || {
        let checks = collect_checks(bind);
        let summary = summarise(&checks);
        let snap = crate::features::observability::telemetry::collect_snapshot((0, 0)).0;
        let failed_units = run_capture("systemctl", &["--failed", "--no-legend", "--plain"]);
        let uname = run_capture("uname", &["-a"]);
        let docker_ver = run_capture("docker", &["--version"]);
        let nginx_ver = run_capture("nginx", &["-v"]);

        let recent_activity: Vec<String> = crate::features::observability::activity::recent(50)
            .into_iter()
            .map(|e| {
                redact_line(&format!(
                    "{} [{}] {} {}",
                    e.ts, e.status, e.action, e.detail
                ))
            })
            .collect();

        serde_json::json!({
            "generated_at": now,
            "panel_version": env!("CARGO_PKG_VERSION"),
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "doctor": { "checks": checks, "summary": summary },
            "telemetry": {
                "hostname": snap.hostname,
                "os": snap.os_name,
                "arch": snap.arch,
                "cpu_cores": snap.cpu_cores,
                "memory_used_kb": snap.memory.used_kb,
                "memory_total_kb": snap.memory.total_kb,
                "load": snap.load,
                "uptime_secs": snap.uptime_secs,
                "reboot_required": snap.reboot_required,
                "disks": snap.disks,
            },
            "system": {
                "uname": uname,
                "docker_version": docker_ver,
                "nginx_version": nginx_ver,
                "failed_units": failed_units,
            },
            "recent_activity": recent_activity,
        })
    })
    .await
    .unwrap_or_else(|_| serde_json::json!({ "error": "diagnostics task failed" }));

    let body = serde_json::to_string_pretty(&bundle).unwrap_or_else(|_| "{}".to_string());
    let filename = format!("attachment; filename=\"carbon-diagnostics-{now}.json\"");
    (
        [
            (
                axum::http::header::CONTENT_TYPE,
                "application/json; charset=utf-8".to_string(),
            ),
            (axum::http::header::CONTENT_DISPOSITION, filename),
        ],
        body,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_line_masks_secrets() {
        assert_eq!(redact_line("API_KEY=abc123"), "[redacted]");
        assert_eq!(redact_line("Authorization: Bearer xyz"), "[redacted]");
        assert_eq!(redact_line("GET /api/healthz ok"), "GET /api/healthz ok");
    }

    #[test]
    fn memory_thresholds() {
        assert_eq!(status_for_memory(50, 100), "ok");
        assert_eq!(status_for_memory(85, 100), "ok");
        assert_eq!(status_for_memory(86, 100), "warn");
        assert_eq!(status_for_memory(95, 100), "warn");
        assert_eq!(status_for_memory(96, 100), "err");
        assert_eq!(status_for_memory(0, 0), "info");
    }

    #[test]
    fn disk_thresholds() {
        assert_eq!(status_for_disk(80, 100), "ok");
        assert_eq!(status_for_disk(81, 100), "warn");
        assert_eq!(status_for_disk(90, 100), "warn");
        assert_eq!(status_for_disk(91, 100), "err");
        assert_eq!(status_for_disk(0, 0), "info");
    }

    #[test]
    fn load_thresholds() {
        assert_eq!(status_for_load(1.0, 4), "ok");
        assert_eq!(status_for_load(4.0, 4), "ok");
        assert_eq!(status_for_load(4.1, 4), "warn");
        assert_eq!(status_for_load(8.1, 4), "err");
        assert_eq!(status_for_load(1.0, 0), "info");
    }

    #[test]
    fn backup_age_thresholds() {
        assert_eq!(status_for_backup_age(None), "warn");
        assert_eq!(
            status_for_backup_age(Some(Duration::from_secs(DAY_SECS))),
            "ok"
        );
        assert_eq!(
            status_for_backup_age(Some(Duration::from_secs(7 * DAY_SECS))),
            "ok"
        );
        assert_eq!(
            status_for_backup_age(Some(Duration::from_secs(8 * DAY_SECS))),
            "warn"
        );
        assert_eq!(
            status_for_backup_age(Some(Duration::from_secs(30 * DAY_SECS))),
            "warn"
        );
        assert_eq!(
            status_for_backup_age(Some(Duration::from_secs(31 * DAY_SECS))),
            "err"
        );
    }

    #[test]
    fn bind_assessment_cases() {
        assert_eq!(bind_assessment("127.0.0.1").0, "ok");
        assert_eq!(bind_assessment("::1").0, "ok");
        assert_eq!(bind_assessment("localhost").0, "ok");
        assert_eq!(bind_assessment("0.0.0.0").0, "warn");
        assert_eq!(bind_assessment("::").0, "warn");
        assert_eq!(bind_assessment("10.0.0.5").0, "info");
    }

    #[test]
    fn summarise_counts() {
        let checks = vec![
            check("a", "A", "ok", String::new(), None),
            check("b", "B", "warn", String::new(), None),
            check("c", "C", "err", String::new(), None),
            check("d", "D", "info", String::new(), None),
            check("e", "E", "ok", String::new(), None),
        ];
        let s = summarise(&checks);
        assert_eq!((s.ok, s.warn, s.err, s.info), (2, 1, 1, 1));
    }

    #[test]
    fn uptime_formatting() {
        assert_eq!(fmt_uptime(125.0), "2m");
        assert_eq!(fmt_uptime(7540.0), "2h 5m");
        assert_eq!(fmt_uptime(90061.0), "1d 1h");
    }

    #[test]
    fn newest_backup_age_none_for_missing_dir() {
        assert!(newest_backup_age(Path::new("/nonexistent-carbon-dir-xyz")).is_none());
    }
}
