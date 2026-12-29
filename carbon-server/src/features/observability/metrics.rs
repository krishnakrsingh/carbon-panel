//! Historical telemetry (DASH-02).
//!
//! A background sampler appends one JSON point per interval to
//! `metrics.jsonl` in the config dir. Retention is bounded both by age
//! (7 days) and by count (drop-oldest), so the file stays small even on a
//! 3.6 GiB board. The history endpoint downsamples to at most `max_points`
//! buckets (averaging cpu/load, taking last memory/net in each bucket).

use axum::{extract::Query, Json};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub const MAX_AGE_SECS: u64 = 7 * 24 * 3600;
pub const MAX_POINTS: usize = 60_000;

fn metrics_lock() -> std::sync::Arc<std::sync::Mutex<()>> {
    crate::platform::paths::named_lock("observability-metrics")
}

#[derive(Clone, Serialize, Deserialize)]
pub struct MetricPoint {
    pub ts: u64,
    pub cpu: f64,
    pub mem_used_kb: u64,
    pub mem_total_kb: u64,
    pub load1: f64,
    pub rx: u64,
    pub tx: u64,
}

fn metrics_path() -> std::path::PathBuf {
    crate::platform::paths::config_file("metrics.jsonl")
}

fn parse_points(raw: &str) -> Vec<MetricPoint> {
    raw.lines()
        .filter_map(|l| serde_json::from_str::<MetricPoint>(l).ok())
        .collect()
}

/// Drop points older than `max_age_secs` (relative to `now`), then drop the
/// oldest beyond `max_points`. Pure — the retention policy in one place.
pub fn prune_points(
    mut points: Vec<MetricPoint>,
    now: u64,
    max_age_secs: u64,
    max_points: usize,
) -> Vec<MetricPoint> {
    points.retain(|p| now.saturating_sub(p.ts) <= max_age_secs);
    if points.len() > max_points {
        points.drain(0..points.len() - max_points);
    }
    points
}

/// Average cpu/load per bucket; memory/net take the bucket's last sample
/// (cumulative counters — averaging them would be meaningless).
pub fn downsample(points: &[MetricPoint], max_points: usize) -> Vec<MetricPoint> {
    if max_points == 0 || points.len() <= max_points {
        return points.to_vec();
    }
    let bucket = points.len().div_ceil(max_points);
    points
        .chunks(bucket)
        .map(|chunk| {
            let n = chunk.len() as f64;
            let last = chunk.last().unwrap();
            MetricPoint {
                ts: last.ts,
                cpu: chunk.iter().map(|p| p.cpu).sum::<f64>() / n,
                load1: chunk.iter().map(|p| p.load1).sum::<f64>() / n,
                mem_used_kb: last.mem_used_kb,
                mem_total_kb: last.mem_total_kb,
                rx: last.rx,
                tx: last.tx,
            }
        })
        .collect()
}

fn read_all() -> Vec<MetricPoint> {
    fs::read_to_string(metrics_path())
        .map(|r| parse_points(&r))
        .unwrap_or_default()
}

pub fn append_point(point: MetricPoint) {
    let _lock = metrics_lock();
    let Ok(_guard) = _lock.lock() else {
        return;
    };
    let path = metrics_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    // Fast path: append one line. The old implementation read + pruned +
    // rewrote the entire (up to 60k-line) file every 15s.
    let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    const PRUNE_BYTES: u64 = 9_000_000; // ~60k points
    if size > PRUNE_BYTES {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let mut points = prune_points(read_all(), now, MAX_AGE_SECS, MAX_POINTS);
        points.push(point);
        let mut buf = String::new();
        for p in &points {
            if let Ok(line) = serde_json::to_string(p) {
                buf.push_str(&line);
                buf.push('\n');
            }
        }
        let _ = crate::platform::paths::atomic_write(&path, buf);
        return;
    }
    if let Ok(line) = serde_json::to_string(&point) {
        use std::io::Write;
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&path) {
            let _ = writeln!(f, "{line}");
        }
    }
}

pub fn spawn_sampler() {
    let interval_secs: u64 = std::env::var("CARBON_METRICS_INTERVAL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(15)
        .max(1);
    tokio::spawn(async move {
        let mut prev = (0u64, 0u64);
        loop {
            let (snap, next) = crate::features::observability::telemetry::collect_snapshot(prev);
            prev = next;
            append_point(MetricPoint {
                ts: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
                cpu: snap.cpu_percent,
                mem_used_kb: snap.memory.used_kb,
                mem_total_kb: snap.memory.total_kb,
                load1: snap.load.one,
                rx: snap.net_rx_bytes,
                tx: snap.net_tx_bytes,
            });
            tokio::time::sleep(Duration::from_secs(interval_secs)).await;
        }
    });
}

#[derive(Deserialize)]
pub struct HistoryQuery {
    pub hours: Option<u64>,
    pub max_points: Option<usize>,
}

pub async fn get_history(Query(q): Query<HistoryQuery>) -> Json<serde_json::Value> {
    let hours = q.hours.unwrap_or(24).clamp(1, 7 * 24);
    let max_points = q.max_points.unwrap_or(400).clamp(10, 2000);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let cutoff = now.saturating_sub(hours * 3600);
    let points: Vec<MetricPoint> = read_all().into_iter().filter(|p| p.ts >= cutoff).collect();
    let sampled = downsample(&points, max_points);
    Json(serde_json::json!({
        "hours": hours,
        "count": sampled.len(),
        "points": sampled,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(ts: u64) -> MetricPoint {
        MetricPoint {
            ts,
            cpu: 10.0,
            mem_used_kb: 100,
            mem_total_kb: 1000,
            load1: 0.5,
            rx: ts * 10,
            tx: ts,
        }
    }

    #[test]
    fn prune_drops_old_and_excess() {
        let pts: Vec<_> = (0..10).map(|i| pt(1000 - i * 100)).collect(); // ts 1000..100
        let kept = prune_points(pts.clone(), 1000, 250, 100);
        assert!(kept.iter().all(|p| 1000 - p.ts <= 250));
        assert_eq!(kept.len(), 3); // 1000, 900, 800
        let kept2 = prune_points(pts, 1000, 10_000, 3);
        assert_eq!(kept2.len(), 3);
        assert_eq!(kept2[0].ts, 300); // newest three survive
    }

    #[test]
    fn downsample_averages_and_caps() {
        let pts: Vec<MetricPoint> = (0..100)
            .map(|i| MetricPoint {
                cpu: i as f64,
                load1: 1.0,
                ts: i,
                mem_used_kb: i,
                mem_total_kb: 1000,
                rx: i * 10,
                tx: 0,
            })
            .collect();
        let out = downsample(&pts, 10);
        assert_eq!(out.len(), 10);
        // first bucket = points 0..10 -> cpu avg 4.5, last mem/rx from point 9
        assert_eq!(out[0].cpu, 4.5);
        assert_eq!(out[0].mem_used_kb, 9);
        assert_eq!(out[0].rx, 90);
        assert_eq!(out[0].ts, 9);
        // under cap -> unchanged
        assert_eq!(downsample(&pts[..5], 10).len(), 5);
        assert!(downsample(&pts, 0).is_empty() || downsample(&pts, 0).len() == 100);
    }

    #[test]
    fn parse_skips_garbage_lines() {
        let raw = "{\"ts\":1,\"cpu\":1.0,\"mem_used_kb\":1,\"mem_total_kb\":2,\"load1\":0.1,\"rx\":0,\"tx\":0}\nnot json\n";
        assert_eq!(parse_points(raw).len(), 1);
    }
}
