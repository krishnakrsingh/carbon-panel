use axum::{
    response::sse::{Event, KeepAlive, Sse},
    Json,
};
use futures_util::stream::Stream;
use serde::Serialize;
use std::{convert::Infallible, fs, path::Path, time::Duration};
use tokio_stream::{wrappers::IntervalStream, StreamExt};

#[derive(Serialize, Clone)]
pub struct MemInfo {
    pub total_kb: u64,
    pub available_kb: u64,
    pub used_kb: u64,
    pub swap_total_kb: u64,
    pub swap_free_kb: u64,
}

#[derive(Serialize, Clone)]
pub struct LoadAvg {
    pub one: f64,
    pub five: f64,
    pub fifteen: f64,
}

#[derive(Serialize, Clone)]
pub struct DiskUsage {
    pub mount: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub free_bytes: u64,
}

#[derive(Serialize, Clone)]
pub struct TelemetrySnapshot {
    pub hostname: String,
    pub os_name: String,
    pub kernel: String,
    pub arch: &'static str,
    pub uptime_secs: f64,
    pub load: LoadAvg,
    pub cpu_percent: f64,
    pub cpu_cores: usize,
    pub memory: MemInfo,
    pub disks: Vec<DiskUsage>,
    pub net_rx_bytes: u64,
    pub net_tx_bytes: u64,
    pub cpu_freq_khz: Option<u64>,
    pub cpu_temp_mc: Option<i64>,
    pub wireless_iface: Option<String>,
    pub reboot_required: bool,
}

fn read_trimmed(path: &str) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

fn read_os_name() -> String {
    if let Ok(content) = fs::read_to_string("/etc/os-release") {
        for line in content.lines() {
            if let Some(rest) = line.strip_prefix("PRETTY_NAME=") {
                return rest.trim_matches('"').to_string();
            }
        }
    }
    std::env::consts::OS.to_string()
}

fn read_cpu_stat() -> (u64, u64) {
    if let Ok(text) = fs::read_to_string("/proc/stat") {
        if let Some(line) = text.lines().next() {
            let vals: Vec<u64> = line
                .split_whitespace()
                .skip(1)
                .filter_map(|s| s.parse().ok())
                .collect();
            if vals.len() >= 4 {
                let total: u64 = vals.iter().sum();
                let idle = vals[3] + vals.get(4).copied().unwrap_or(0);
                return (total, idle);
            }
        }
    }
    (0, 0)
}

fn parse_meminfo() -> MemInfo {
    let mut total_kb = 0u64;
    let mut available_kb = 0u64;
    let mut swap_total_kb = 0u64;
    let mut swap_free_kb = 0u64;

    if let Ok(text) = fs::read_to_string("/proc/meminfo") {
        for line in text.lines() {
            let mut parts = line.split_whitespace();
            let key = parts.next().unwrap_or("");
            let val = parts
                .next()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            match key {
                "MemTotal:" => total_kb = val,
                "MemAvailable:" => available_kb = val,
                "SwapTotal:" => swap_total_kb = val,
                "SwapFree:" => swap_free_kb = val,
                _ => {}
            }
        }
    }

    MemInfo {
        total_kb,
        available_kb,
        used_kb: total_kb.saturating_sub(available_kb),
        swap_total_kb,
        swap_free_kb,
    }
}

fn parse_loadavg() -> LoadAvg {
    let text = read_trimmed("/proc/loadavg").unwrap_or_default();
    let mut parts = text.split_whitespace();
    LoadAvg {
        one: parts.next().and_then(|v| v.parse().ok()).unwrap_or(0.0),
        five: parts.next().and_then(|v| v.parse().ok()).unwrap_or(0.0),
        fifteen: parts.next().and_then(|v| v.parse().ok()).unwrap_or(0.0),
    }
}

fn parse_uptime() -> f64 {
    read_trimmed("/proc/uptime")
        .and_then(|s| s.split_whitespace().next().and_then(|v| v.parse().ok()))
        .unwrap_or(0.0)
}

fn detect_cpu_temp() -> Option<i64> {
    let zones = fs::read_dir("/sys/class/thermal").ok()?;
    for entry in zones.flatten() {
        let p = entry.path();
        if !p.file_name()?.to_string_lossy().starts_with("thermal_zone") {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(p.join("temp")) {
            if let Ok(v) = raw.trim().parse::<i64>() {
                if v > 0 {
                    return Some(v);
                }
            }
        }
    }
    None
}

fn read_net_totals() -> (u64, u64) {
    let mut rx = 0u64;
    let mut tx = 0u64;
    if let Ok(text) = fs::read_to_string("/proc/net/dev") {
        for line in text.lines().skip(2) {
            let Some((iface, rest)) = line.split_once(':') else {
                continue;
            };
            let name = iface.trim();
            if name == "lo"
                || name.starts_with("veth")
                || name.starts_with("docker")
                || name.starts_with("br-")
            {
                continue;
            }
            let cols: Vec<u64> = rest
                .split_whitespace()
                .filter_map(|v| v.parse().ok())
                .collect();
            if cols.len() >= 9 {
                rx += cols[0];
                tx += cols[8];
            }
        }
    }
    (rx, tx)
}

#[cfg(unix)]
fn stat_disk(mount: &str) -> Option<DiskUsage> {
    use std::ffi::CString;
    if !Path::new(mount).exists() {
        return None;
    }
    let c_path = CString::new(mount).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
    if rc != 0 {
        return None;
    }
    let frsize = stat.f_frsize as u64;
    let total = (stat.f_blocks as u64).saturating_mul(frsize);
    let free = (stat.f_bavail as u64).saturating_mul(frsize);
    Some(DiskUsage {
        mount: mount.to_string(),
        total_bytes: total,
        used_bytes: total.saturating_sub(free),
        free_bytes: free,
    })
}

#[cfg(not(unix))]
fn stat_disk(_mount: &str) -> Option<DiskUsage> {
    None
}

pub fn collect_snapshot(prev_cpu: (u64, u64)) -> (TelemetrySnapshot, (u64, u64)) {
    let cur_cpu = read_cpu_stat();
    let d_total = cur_cpu.0.saturating_sub(prev_cpu.0);
    let d_idle = cur_cpu.1.saturating_sub(prev_cpu.1);
    let cpu_percent = if d_total > 0 {
        ((d_total.saturating_sub(d_idle)) as f64 / d_total as f64) * 100.0
    } else {
        0.0
    };

    let mut disks = Vec::new();
    if let Some(root) = stat_disk("/") {
        disks.push(root);
    }
    let home_path = crate::platform::paths::default_home_string();
    if Path::new(&home_path).exists() {
        if let Some(home) = stat_disk(&home_path) {
            if disks.first().map(|d| d.total_bytes) != Some(home.total_bytes) {
                disks.push(home);
            }
        }
    }

    let (net_rx_bytes, net_tx_bytes) = read_net_totals();
    let cpu_cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);

    let snap = TelemetrySnapshot {
        hostname: read_trimmed("/etc/hostname")
            .or_else(|| {
                std::env::var("HOSTNAME")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            })
            .or_else(|| {
                std::env::var("COMPUTERNAME")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            })
            .unwrap_or_default(),
        os_name: read_os_name(),
        kernel: read_trimmed("/proc/sys/kernel/osrelease").unwrap_or_default(),
        arch: std::env::consts::ARCH,
        uptime_secs: parse_uptime(),
        load: parse_loadavg(),
        cpu_percent: (cpu_percent * 10.0).round() / 10.0,
        cpu_cores,
        memory: parse_meminfo(),
        disks,
        net_rx_bytes,
        net_tx_bytes,
        cpu_freq_khz: read_trimmed("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq")
            .and_then(|v| v.parse::<u64>().ok()),
        cpu_temp_mc: detect_cpu_temp(),
        wireless_iface: Path::new("/sys/class/net/wlan0")
            .exists()
            .then(|| "wlan0".to_string()),
        reboot_required: Path::new("/var/run/reboot-required").exists(),
    };

    (snap, cur_cpu)
}

pub async fn get_telemetry() -> Json<TelemetrySnapshot> {
    let p1 = read_cpu_stat();
    tokio::time::sleep(Duration::from_millis(80)).await;
    let (snap, _) = collect_snapshot(p1);
    Json(snap)
}

pub async fn stream_telemetry() -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let mut prev = read_cpu_stat();
    let stream =
        IntervalStream::new(tokio::time::interval(Duration::from_secs(2))).map(move |_| {
            let (snap, cur) = collect_snapshot(prev);
            prev = cur;
            let data = serde_json::to_string(&snap).unwrap_or_default();
            Ok(Event::default().data(data))
        });
    Sse::new(stream).keep_alive(KeepAlive::default())
}
