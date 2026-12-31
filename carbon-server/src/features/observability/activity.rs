use axum::{
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;

/// Path to the bounded JSONL activity log (`<config-dir>/activity.log`).
fn activity_path() -> std::path::PathBuf {
    crate::platform::paths::config_file("activity.log")
}

const MAX_ENTRIES: usize = 200;

fn activity_lock() -> std::sync::Arc<std::sync::Mutex<()>> {
    crate::platform::paths::named_lock("observability-activity")
}

/// Genesis `prev` hash for the first chained audit entry.
const GENESIS_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Clone, Serialize, Deserialize)]
pub struct ActivityEvent {
    pub ts: u64,
    pub action: String,
    pub detail: String,
    pub status: String,
    /// Position in the hash chain (1-based; 0 for legacy pre-chain entries).
    #[serde(default)]
    pub seq: u64,
    /// Hash of the previous entry (`GENESIS_HASH` for seq 1).
    #[serde(default)]
    pub prev: String,
    /// SHA-256 over the canonical entry fields + `prev`.
    #[serde(default)]
    pub hash: String,
}

use crate::core::time::now_secs;

/// Append-only audit log (one JSON line per event) with single-generation
/// rotation at ~1 MiB. Appending avoids rewriting the whole history on
/// every mutating action and a torn write can only lose the last line.
///
/// Every entry recorded from this version on is hash-chained: its `hash`
/// covers `seq`, `prev`, `ts`, `action`, `detail`, `status`, and `prev`
/// links to the previous entry's hash. Legacy unchained lines load fine
/// (fields default) but may only appear before the first chained entry;
/// any edit, deletion or reordering inside the chain fails
/// [`verify_chain`].
const ROTATE_BYTES: u64 = 1024 * 1024;

fn rotated_path() -> std::path::PathBuf {
    let mut p = activity_path();
    p.set_extension("log.1");
    p
}

fn canonical_entry(
    seq: u64,
    prev: &str,
    ts: u64,
    action: &str,
    detail: &str,
    status: &str,
) -> String {
    // JSON array encoding gives unambiguous field separators even when
    // detail contains newlines or '|'.
    serde_json::to_string(&(seq, prev, ts, action, detail, status)).unwrap_or_default()
}

fn entry_hash(seq: u64, prev: &str, ts: u64, action: &str, detail: &str, status: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"carbon-activity-v1\n");
    h.update(canonical_entry(seq, prev, ts, action, detail, status).as_bytes());
    hex::encode(h.finalize())
}

fn last_line_event(path: &std::path::Path) -> Option<ActivityEvent> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    if len == 0 {
        return None;
    }
    let take = len.min(16 * 1024);
    f.seek(SeekFrom::End(-(take as i64))).ok()?;
    let mut buf = Vec::with_capacity(take as usize);
    f.read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    let line = text.lines().rev().find(|l| !l.trim().is_empty())?;
    serde_json::from_str::<ActivityEvent>(line).ok()
}

/// Chain head: last parsed entry in the live file, else in the rotated one
/// (after rotation the live file is absent until the next append).
fn chain_head() -> (u64, String) {
    for p in [activity_path(), rotated_path()] {
        if let Some(ev) = last_line_event(&p) {
            if !ev.hash.is_empty() {
                return (ev.seq, ev.hash);
            }
        }
    }
    (0, GENESIS_HASH.to_string())
}

pub fn record(action: &str, detail: &str, status: &str) {
    let lock = activity_lock();
    let Ok(_guard) = lock.lock() else {
        return;
    };
    let path = activity_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let (seq, prev) = chain_head();
    let ts = now_secs();
    let event = ActivityEvent {
        ts,
        action: action.to_string(),
        detail: detail.to_string(),
        status: status.to_string(),
        seq: seq + 1,
        prev: prev.clone(),
        hash: entry_hash(seq + 1, &prev, ts, action, detail, status),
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
    let lock = activity_lock();
    let Ok(_guard) = lock.lock() else {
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

/// Result of verifying the audit-log hash chain.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChainReport {
    pub valid: bool,
    /// Number of hash-chained entries verified.
    pub entries: usize,
    /// Number of legacy (pre-chain) entries skipped before the chain starts.
    pub legacy_entries: usize,
    /// Hash of the newest chained entry (genesis hash for an empty chain).
    pub head_hash: String,
    /// 1-based line index (across rotated + live) of the first bad entry.
    pub bad_line: Option<usize>,
    pub error: Option<String>,
}

impl ChainReport {
    fn empty() -> Self {
        Self {
            valid: true,
            entries: 0,
            legacy_entries: 0,
            head_hash: GENESIS_HASH.to_string(),
            bad_line: None,
            error: None,
        }
    }
}

/// Verify an ordered sequence of JSONL audit lines (rotated generation
/// first, then live). Pure function so tests can exercise tampering cases
/// without touching the host config directory.
pub fn verify_lines<'a>(lines: impl Iterator<Item = &'a str>) -> ChainReport {
    let mut report = ChainReport::empty();
    let mut expected_prev = GENESIS_HASH.to_string();
    let mut expected_seq: u64 = 0;
    let mut seen_chained = false;

    for (idx, line) in lines.enumerate() {
        let lineno = idx + 1;
        if line.trim().is_empty() {
            continue;
        }
        let ev: ActivityEvent = match serde_json::from_str(line) {
            Ok(ev) => ev,
            Err(e) => {
                report.valid = false;
                report.bad_line = Some(lineno);
                report.error = Some(format!("line {lineno} is not a valid activity entry: {e}"));
                return report;
            }
        };
        if ev.hash.is_empty() {
            if seen_chained {
                report.valid = false;
                report.bad_line = Some(lineno);
                report.error = Some(format!(
                    "line {lineno} is unhashed but appears after chained entries"
                ));
                return report;
            }
            report.legacy_entries += 1;
            continue;
        }
        seen_chained = true;
        expected_seq += 1;
        if ev.seq != expected_seq {
            report.valid = false;
            report.bad_line = Some(lineno);
            report.error = Some(format!(
                "line {lineno} has seq {} but expected {expected_seq} (entry removed or reordered)",
                ev.seq
            ));
            return report;
        }
        if ev.prev != expected_prev {
            report.valid = false;
            report.bad_line = Some(lineno);
            report.error = Some(format!(
                "line {lineno} prev hash does not link to the previous entry"
            ));
            return report;
        }
        let recomputed = entry_hash(ev.seq, &ev.prev, ev.ts, &ev.action, &ev.detail, &ev.status);
        if recomputed != ev.hash {
            report.valid = false;
            report.bad_line = Some(lineno);
            report.error = Some(format!(
                "line {lineno} content does not match its recorded hash"
            ));
            return report;
        }
        expected_prev = ev.hash.clone();
        report.head_hash = ev.hash;
        report.entries += 1;
    }
    report
}

fn verify_chain_locked() -> ChainReport {
    let mut combined = String::new();
    for p in [rotated_path(), activity_path()] {
        if let Ok(raw) = fs::read_to_string(&p) {
            combined.push_str(&raw);
            if !combined.ends_with('\n') {
                combined.push('\n');
            }
        }
    }
    verify_lines(combined.lines())
}

/// Verify the on-disk audit chain (reads rotated + live files under lock).
pub fn verify_chain() -> ChainReport {
    let lock = activity_lock();
    let Ok(_guard) = lock.lock() else {
        let mut r = ChainReport::empty();
        r.valid = false;
        r.error = Some("activity log lock poisoned".into());
        return r;
    };
    verify_chain_locked()
}

#[derive(Serialize)]
pub struct AuditExport {
    pub exported_at: u64,
    pub format: &'static str,
    pub chain: ChainReport,
    pub events: Vec<ActivityEvent>,
}

/// Build the full audit export document (all retained events plus chain
/// verification metadata). Locked against concurrent appends.
pub fn build_export() -> AuditExport {
    let lock = activity_lock();
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let report = verify_chain_locked();
    let mut events = Vec::new();
    for p in [rotated_path(), activity_path()] {
        let Ok(raw) = fs::read_to_string(&p) else {
            continue;
        };
        events.extend(
            raw.lines()
                .filter(|l| !l.trim().is_empty())
                .filter_map(|l| serde_json::from_str::<ActivityEvent>(l).ok()),
        );
    }
    AuditExport {
        exported_at: now_secs(),
        format: "carbon-activity-v1",
        chain: report,
        events,
    }
}

pub async fn export_activity(_headers: HeaderMap) -> Response {
    let export = build_export();
    let body = match serde_json::to_string_pretty(&export) {
        Ok(s) => s,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };
    let mut resp = body.into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    resp.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"carbon-activity-export.json\""),
    );
    resp
}

pub async fn verify_activity() -> Json<ChainReport> {
    Json(verify_chain())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chained_line(
        seq: u64,
        prev: &str,
        ts: u64,
        action: &str,
        detail: &str,
        status: &str,
    ) -> String {
        let ev = ActivityEvent {
            ts,
            action: action.into(),
            detail: detail.into(),
            status: status.into(),
            seq,
            prev: prev.into(),
            hash: entry_hash(seq, prev, ts, action, detail, status),
        };
        serde_json::to_string(&ev).unwrap()
    }

    fn chain_of(n: usize) -> Vec<String> {
        let mut out = Vec::new();
        let mut prev = GENESIS_HASH.to_string();
        for i in 1..=n {
            let line = chained_line(
                i as u64,
                &prev,
                1000 + i as u64,
                "file.write",
                &format!("d{i}"),
                "ok",
            );
            let ev: ActivityEvent = serde_json::from_str(&line).unwrap();
            prev = ev.hash;
            out.push(line);
        }
        out
    }

    #[test]
    fn valid_chain_verifies() {
        let lines = chain_of(5);
        let report = verify_lines(lines.iter().map(|s| s.as_str()));
        assert!(report.valid, "{:?}", report.error);
        assert_eq!(report.entries, 5);
        assert_eq!(report.legacy_entries, 0);
        assert_ne!(report.head_hash, GENESIS_HASH);
    }

    #[test]
    fn empty_chain_is_valid_at_genesis() {
        let report = verify_lines(std::iter::empty());
        assert!(report.valid);
        assert_eq!(report.entries, 0);
        assert_eq!(report.head_hash, GENESIS_HASH);
    }

    #[test]
    fn tampered_detail_fails_verification() {
        let mut lines = chain_of(3);
        lines[1] = lines[1].replace("d2", "d2-evil");
        let report = verify_lines(lines.iter().map(|s| s.as_str()));
        assert!(!report.valid);
        assert_eq!(report.bad_line, Some(2));
        assert!(report.error.unwrap().contains("content"));
    }

    #[test]
    fn removed_entry_fails_verification() {
        let mut lines = chain_of(4);
        lines.remove(1);
        let report = verify_lines(lines.iter().map(|s| s.as_str()));
        assert!(!report.valid);
        assert_eq!(report.bad_line, Some(2));
    }

    #[test]
    fn reordered_entries_fail_verification() {
        let mut lines = chain_of(3);
        lines.swap(0, 1);
        let report = verify_lines(lines.iter().map(|s| s.as_str()));
        assert!(!report.valid);
        assert_eq!(report.bad_line, Some(1));
    }

    #[test]
    fn legacy_prefix_is_allowed_then_chain_starts() {
        let legacy = serde_json::to_string(&ActivityEvent {
            ts: 1,
            action: "old".into(),
            detail: "x".into(),
            status: "ok".into(),
            seq: 0,
            prev: String::new(),
            hash: String::new(),
        })
        .unwrap();
        let mut lines = vec![legacy];
        lines.extend(chain_of(2));
        let report = verify_lines(lines.iter().map(|s| s.as_str()));
        assert!(report.valid, "{:?}", report.error);
        assert_eq!(report.legacy_entries, 1);
        assert_eq!(report.entries, 2);
    }

    #[test]
    fn unhashed_line_after_chain_fails() {
        let mut lines = chain_of(2);
        lines.push(chained_line(0, "", 1, "injected", "", ""));
        let report = verify_lines(lines.iter().map(|s| s.as_str()));
        assert!(!report.valid);
        assert_eq!(report.bad_line, Some(3));
    }

    #[test]
    fn corrupt_line_fails() {
        let mut lines = chain_of(2);
        lines.push("not json".into());
        let report = verify_lines(lines.iter().map(|s| s.as_str()));
        assert!(!report.valid);
        assert_eq!(report.bad_line, Some(3));
    }
}
