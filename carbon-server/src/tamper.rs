//! File-integrity / website tamper protection (`SEC-09`) — free equivalent
//! of aaPanel Pro "Tamper-Proof" & 1Panel Pro "Tamper Protection".
//!
//! Computes SHA-256 baselines with the existing `sha2` crate (zero new deps),
//! flags added/modified/deleted files, fires notifications on drift, and
//! supports optional Linux `chattr +i` immutable lock per directory.

use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_FILES_PER_WATCH: usize = 5000;
const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize)]
pub struct TamperWatch {
    pub id: String,
    pub path: String,
    pub locked: bool,
    pub last_scan_epoch: u64,
    pub file_count: usize,
    pub baseline: BTreeMap<String, String>,
    #[serde(default)]
    pub last_changes: Vec<TamperChange>,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct TamperChange {
    pub kind: String, // "added" | "modified" | "deleted"
    pub rel_path: String,
}

fn store_path() -> PathBuf {
    crate::paths::config_file("tamper.json")
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn load_watches() -> Vec<TamperWatch> {
    fs::read_to_string(store_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_watches(list: &[TamperWatch]) -> Result<(), String> {
    let path = store_path();
    crate::paths::with_file_lock(&path, || {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        crate::paths::atomic_write(
            &path,
            serde_json::to_string_pretty(list).map_err(|e| e.to_string())?,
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

fn hash_file(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    let mut f = fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(hex::encode(hasher.finalize()))
}

fn walk_dir(root: &Path, cur: &Path, out: &mut BTreeMap<String, String>) {
    if out.len() >= MAX_FILES_PER_WATCH {
        return;
    }
    let Ok(rd) = fs::read_dir(cur) else { return };
    for entry in rd.flatten() {
        if out.len() >= MAX_FILES_PER_WATCH {
            break;
        }
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            walk_dir(root, &path, out);
        } else if meta.is_file() {
            if let Some(h) = hash_file(&path) {
                let rel = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel, h);
            }
        }
    }
}

pub fn snapshot_dir(root: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if root.is_dir() {
        walk_dir(root, root, &mut out);
    }
    out
}

/// Pure diff between two SHA-256 baseline maps.
pub fn diff_baselines(
    old: &BTreeMap<String, String>,
    new: &BTreeMap<String, String>,
) -> Vec<TamperChange> {
    let mut changes = Vec::new();
    for (k, v) in new {
        match old.get(k) {
            None => changes.push(TamperChange {
                kind: "added".into(),
                rel_path: k.clone(),
            }),
            Some(prev) if prev != v => changes.push(TamperChange {
                kind: "modified".into(),
                rel_path: k.clone(),
            }),
            _ => {}
        }
    }
    for k in old.keys() {
        if !new.contains_key(k) {
            changes.push(TamperChange {
                kind: "deleted".into(),
                rel_path: k.clone(),
            });
        }
    }
    changes
}

pub async fn list_watches() -> impl IntoResponse {
    let watches: Vec<serde_json::Value> = load_watches()
        .into_iter()
        .map(|w| {
            serde_json::json!({
                "id": w.id,
                "path": w.path,
                "locked": w.locked,
                "last_scan_epoch": w.last_scan_epoch,
                "file_count": w.file_count,
                "last_changes": w.last_changes,
            })
        })
        .collect();
    Json(serde_json::json!({ "watches": watches }))
}

#[derive(Deserialize)]
pub struct AddWatchBody {
    pub path: String,
}

pub async fn add_watch(Json(body): Json<AddWatchBody>) -> impl IntoResponse {
    let p = PathBuf::from(body.path.trim());
    if !crate::files::is_safe_path(&p) || !p.is_dir() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "directory must exist and be a safe path" })),
        )
            .into_response();
    }
    let baseline = tokio::task::spawn_blocking({
        let p = p.clone();
        move || snapshot_dir(&p)
    })
    .await
    .unwrap_or_default();
    let id = format!("tw-{}", now_secs() % 1_000_000);
    let w = TamperWatch {
        id: id.clone(),
        path: body.path.trim().to_string(),
        locked: false,
        last_scan_epoch: now_secs(),
        file_count: baseline.len(),
        baseline,
        last_changes: Vec::new(),
    };
    let mut list = load_watches();
    list.retain(|x| x.path != w.path);
    list.push(w);
    if let Err(e) = save_watches(&list) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    crate::activity::record(
        "security.tamper",
        &format!("added tamper watch on {}", body.path.trim()),
        "ok",
    );
    Json(serde_json::json!({ "status": "added", "id": id })).into_response()
}

pub async fn scan_watch(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut list = load_watches();
    let Some(pos) = list.iter().position(|w| w.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "watch not found" })),
        )
            .into_response();
    };
    let root = PathBuf::from(&list[pos].path);
    let old = list[pos].baseline.clone();
    let current = tokio::task::spawn_blocking(move || snapshot_dir(&root))
        .await
        .unwrap_or_default();
    let changes = diff_baselines(&old, &current);
    list[pos].last_scan_epoch = now_secs();
    list[pos].last_changes = changes.iter().take(100).cloned().collect();
    let _ = save_watches(&list);
    if !changes.is_empty() {
        crate::activity::record(
            "security.tamper",
            &format!(
                "{} integrity change(s) detected on {}",
                changes.len(),
                list[pos].path
            ),
            "err",
        );
    }
    Json(serde_json::json!({
        "id": id,
        "path": list[pos].path,
        "change_count": changes.len(),
        "changes": list[pos].last_changes,
    }))
    .into_response()
}

pub async fn rebaseline_watch(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut list = load_watches();
    let Some(pos) = list.iter().position(|w| w.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "watch not found" })),
        )
            .into_response();
    };
    let root = PathBuf::from(&list[pos].path);
    let baseline = tokio::task::spawn_blocking(move || snapshot_dir(&root))
        .await
        .unwrap_or_default();
    list[pos].file_count = baseline.len();
    list[pos].baseline = baseline;
    list[pos].last_scan_epoch = now_secs();
    list[pos].last_changes.clear();
    let _ = save_watches(&list);
    Json(serde_json::json!({ "status": "rebaselined", "file_count": list[pos].file_count }))
        .into_response()
}

#[derive(Deserialize)]
pub struct LockBody {
    pub locked: bool,
}

pub async fn set_lock(
    AxumPath(id): AxumPath<String>,
    Json(body): Json<LockBody>,
) -> impl IntoResponse {
    let mut list = load_watches();
    let Some(pos) = list.iter().position(|w| w.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "watch not found" })),
        )
            .into_response();
    };
    let path = list[pos].path.clone();
    // Never allow locking Carbon's own config or backup dir.
    let cfg_dir = crate::paths::config_dir().to_string_lossy().to_string();
    if path == cfg_dir || path.starts_with(&format!("{cfg_dir}/")) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "refusing to lock Carbon config directory" })),
        )
            .into_response();
    }
    let flag = if body.locked { "+i" } else { "-i" };
    let res = tokio::task::spawn_blocking(move || {
        Command::new("chattr").args(["-R", flag, &path]).output()
    })
    .await;
    match res {
        Ok(Ok(o)) if o.status.success() => {
            list[pos].locked = body.locked;
            let _ = save_watches(&list);
            crate::activity::record(
                "security.tamper",
                &format!("set chattr {flag} on {}", list[pos].path),
                "ok",
            );
            Json(serde_json::json!({ "status": "ok", "locked": body.locked })).into_response()
        }
        Ok(Ok(o)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": String::from_utf8_lossy(&o.stderr).trim() })),
        )
            .into_response(),
        _ => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "chattr unavailable on this platform" })),
        )
            .into_response(),
    }
}

pub async fn delete_watch(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut list = load_watches();
    let before = list.len();
    list.retain(|w| w.id != id);
    if list.len() == before {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "watch not found" })),
        )
            .into_response();
    }
    let _ = save_watches(&list);
    Json(serde_json::json!({ "status": "deleted" })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_detects_add_modify_delete() {
        let mut old = BTreeMap::new();
        old.insert("a.txt".into(), "111".into());
        old.insert("b.txt".into(), "222".into());
        let mut new = BTreeMap::new();
        new.insert("a.txt".into(), "999".into());
        new.insert("c.txt".into(), "333".into());
        let diff = diff_baselines(&old, &new);
        assert_eq!(diff.len(), 3);
        assert!(diff
            .iter()
            .any(|c| c.kind == "modified" && c.rel_path == "a.txt"));
        assert!(diff
            .iter()
            .any(|c| c.kind == "added" && c.rel_path == "c.txt"));
        assert!(diff
            .iter()
            .any(|c| c.kind == "deleted" && c.rel_path == "b.txt"));
    }
}
