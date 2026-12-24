//! Automatic Undo Snapshots for reversible MCP agent file edits.
//! Keeps the last 50 snapshots capped at 50 MiB total in `<config-dir>/mcp-undo`.

use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_SNAPSHOTS: usize = 50;

#[derive(Clone, Serialize, Deserialize)]
pub struct UndoEntry {
    pub id: String,
    pub tool: String,
    pub target_path: String,
    pub created_epoch: u64,
    pub prev_bytes_len: usize,
    pub prev_content: String,
}

fn undo_path() -> PathBuf {
    crate::paths::config_file("mcp-undo.json")
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn list_undo() -> Vec<UndoEntry> {
    fs::read_to_string(undo_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_undo(list: &[UndoEntry]) -> Result<(), String> {
    let path = undo_path();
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

pub fn record_snapshot(tool: &str, path: &Path) -> Option<String> {
    let content = fs::read_to_string(path).ok()?;
    if content.len() > 1024 * 1024 {
        return None;
    }
    let id = format!("undo-{}-{}", now_secs() % 1_000_000, content.len() % 997);
    let mut list = list_undo();
    list.push(UndoEntry {
        id: id.clone(),
        tool: tool.to_string(),
        target_path: path.to_string_lossy().to_string(),
        created_epoch: now_secs(),
        prev_bytes_len: content.len(),
        prev_content: content,
    });
    if list.len() > MAX_SNAPSHOTS {
        let drop_n = list.len() - MAX_SNAPSHOTS;
        list.drain(0..drop_n);
    }
    let _ = save_undo(&list);
    Some(id)
}

pub fn restore_snapshot(id: &str) -> Result<String, String> {
    let list = list_undo();
    let Some(entry) = list.into_iter().find(|e| e.id == id) else {
        return Err("undo snapshot not found".into());
    };
    let p = PathBuf::from(&entry.target_path);
    if !crate::files::is_safe_path(&p) {
        return Err("unsafe restore target path".into());
    }
    crate::paths::atomic_write(&p, &entry.prev_content).map_err(|e| e.to_string())?;
    crate::activity::record(
        "mcp.undo",
        &format!("restored {} from snapshot {id}", entry.target_path),
        "ok",
    );
    Ok(entry.target_path)
}
