//! Trash management and bounded disk-usage calculation.
//! Extracted from `host/files.rs`.

use axum::{extract::Query, http::StatusCode, response::IntoResponse, Json};
use std::{
    fs,
    path::{Path, PathBuf},
};

use super::files::{is_safe_path, PathQuery, TrashItem};

fn trash_dir() -> PathBuf {
    crate::platform::paths::data_dir().join(".carbon-trash")
}

fn trash_meta_path() -> PathBuf {
    crate::platform::paths::config_file("trash.json")
}

fn load_trash() -> Vec<TrashItem> {
    crate::store::state_db::load("trash", &trash_meta_path()).unwrap_or_default()
}

fn save_trash(items: &[TrashItem]) -> Result<(), String> {
    crate::store::state_db::save("trash", &trash_meta_path(), &items.to_vec())
}

pub(super) fn safe_trash_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Recursively copy a directory tree (used by the trash EXDEV fallback).
async fn copy_tree(src: &std::path::Path, dest: &std::path::Path) -> Result<(), String> {
    tokio::fs::create_dir_all(dest)
        .await
        .map_err(|e| e.to_string())?;
    let mut entries = tokio::fs::read_dir(src).await.map_err(|e| e.to_string())?;
    while let Some(entry) = entries.next_entry().await.map_err(|e| e.to_string())? {
        let from = entry.path();
        let to = dest.join(entry.file_name());
        let ft = entry.metadata().await.map_err(|e| e.to_string())?;
        if ft.is_dir() {
            Box::pin(copy_tree(&from, &to)).await?;
        } else if ft.is_file() {
            tokio::fs::copy(&from, &to)
                .await
                .map_err(|e| e.to_string())?;
        }
        // Symlinks and special files are skipped rather than followed.
    }
    Ok(())
}

pub(super) async fn move_to_trash(target: &std::path::Path) -> Result<TrashItem, String> {
    let tdir = trash_dir();
    tokio::fs::create_dir_all(&tdir)
        .await
        .map_err(|e| e.to_string())?;
    let id = crate::features::identity::auth::random_hex(6);
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("item")
        .to_string();
    let stored_name = format!("{id}__{name}");
    let dest = tdir.join(&stored_name);
    let is_dir = target.is_dir();

    if tokio::fs::rename(target, &dest).await.is_err() {
        // Cross-device fallback (EXDEV): copy first, only then remove the
        // original. Never delete a directory tree that was not copied.
        if is_dir {
            copy_tree(target, &dest).await?;
            tokio::fs::remove_dir_all(target)
                .await
                .map_err(|e| e.to_string())?;
        } else {
            tokio::fs::copy(target, &dest)
                .await
                .map_err(|e| e.to_string())?;
            tokio::fs::remove_file(target)
                .await
                .map_err(|e| e.to_string())?;
        }
    }

    let deleted_epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let item = TrashItem {
        id,
        name,
        original_path: target.to_string_lossy().to_string(),
        stored_name,
        is_dir,
        deleted_epoch,
    };
    let mut items = load_trash();
    items.insert(0, item.clone());
    items.truncate(200);
    save_trash(&items)?;
    Ok(item)
}

pub async fn list_trash() -> impl IntoResponse {
    Json(serde_json::json!({ "items": load_trash() }))
}

/// Restore a recycle-bin item back to its original path. Shared by the REST
/// handler and the MCP undo engine (`UndoStep::RestoreTrashItem`).
pub(crate) async fn restore_item_by_id(id: &str) -> Result<String, (StatusCode, String)> {
    if !safe_trash_id(id) {
        return Err((StatusCode::BAD_REQUEST, "invalid trash id".into()));
    }
    let mut items = load_trash();
    let Some(pos) = items.iter().position(|i| i.id == id) else {
        return Err((StatusCode::NOT_FOUND, "trash item not found".into()));
    };
    let item = items[pos].clone();
    let src = trash_dir().join(&item.stored_name);
    let dest = PathBuf::from(&item.original_path);
    if crate::features::host::files::is_protected_canonical(&dest)
        || !crate::features::host::files::is_safe_path(&dest)
    {
        return Err((StatusCode::FORBIDDEN, "protected restore target".into()));
    }
    if !src.exists() {
        items.remove(pos);
        let _ = save_trash(&items);
        return Err((
            StatusCode::NOT_FOUND,
            "stored trash file no longer exists".into(),
        ));
    }
    if dest.exists() {
        return Err((
            StatusCode::CONFLICT,
            format!("restore target already exists: {}", item.original_path),
        ));
    }
    if let Some(parent) = dest.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    let res = match tokio::fs::rename(&src, &dest).await {
        Ok(()) => Ok(()),
        Err(_) if !item.is_dir => match tokio::fs::copy(&src, &dest).await {
            Ok(_) => tokio::fs::remove_file(&src)
                .await
                .map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        },
        Err(e) => Err(e.to_string()),
    };
    match res {
        Ok(()) => {
            items.remove(pos);
            let _ = save_trash(&items);
            crate::features::observability::activity::record(
                "files",
                &format!("restored {}", item.original_path),
                "ok",
            );
            Ok(item.original_path)
        }
        Err(e) => Err((StatusCode::INTERNAL_SERVER_ERROR, e)),
    }
}

pub async fn restore_trash(
    axum::extract::Path(id): axum::extract::Path<String>,
) -> impl IntoResponse {
    match restore_item_by_id(&id).await {
        Ok(path) => Json(serde_json::json!({ "status": "restored", "path": path })).into_response(),
        Err((code, msg)) => crate::core::error::CarbonError::new(code, msg).into_response(),
    }
}

pub async fn purge_trash_item(
    axum::extract::Path(id): axum::extract::Path<String>,
) -> impl IntoResponse {
    if !safe_trash_id(&id) {
        return crate::core::error::CarbonError::bad_request("invalid trash id").into_response();
    }
    let mut items = load_trash();
    let Some(pos) = items.iter().position(|i| i.id == id) else {
        return crate::core::error::CarbonError::not_found("trash item not found").into_response();
    };
    let item = items.remove(pos);
    let src = trash_dir().join(&item.stored_name);
    if src.exists() {
        let _ = if item.is_dir {
            tokio::fs::remove_dir_all(&src).await
        } else {
            tokio::fs::remove_file(&src).await
        };
    }
    let _ = save_trash(&items);
    crate::features::observability::activity::record(
        "files",
        &format!("purged trash {}", item.name),
        "ok",
    );
    Json(serde_json::json!({ "status": "purged", "id": id })).into_response()
}

pub async fn empty_trash() -> impl IntoResponse {
    let tdir = trash_dir();
    if tdir.exists() {
        let _ = tokio::fs::remove_dir_all(&tdir).await;
    }
    let _ = save_trash(&[]);
    crate::features::observability::activity::record("files", "emptied recycle bin", "ok");
    Json(serde_json::json!({ "status": "emptied" }))
}

fn dir_size_bounded(path: &Path, max_entries: usize) -> u64 {
    let mut total = 0u64;
    let mut seen = 0usize;
    let mut stack = vec![path.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            seen += 1;
            if seen > max_entries {
                return total;
            }
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_file() {
                total = total.saturating_add(entry.metadata().map(|m| m.len()).unwrap_or(0));
            } else if ft.is_dir() {
                stack.push(entry.path());
            }
        }
    }
    total
}

/// Read-only disk usage breakdown for immediate children of `path` (`FIL-05`).
pub async fn disk_usage(Query(q): Query<PathQuery>) -> impl IntoResponse {
    let raw = q.path.unwrap_or_else(|| "/".to_string());
    let root = PathBuf::from(&raw);
    if !is_safe_path(&root) || !root.is_dir() {
        return crate::core::error::CarbonError::bad_request("invalid directory path")
            .into_response();
    }

    let items = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        let Ok(rd) = fs::read_dir(&root) else {
            return (out, 0u64);
        };
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let path = entry.path();
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let size_bytes = if ft.is_file() {
                entry.metadata().map(|m| m.len()).unwrap_or(0)
            } else if ft.is_dir() {
                dir_size_bounded(&path, 5_000)
            } else {
                0
            };
            out.push(serde_json::json!({
                "name": name,
                "path": path.to_string_lossy(),
                "is_dir": ft.is_dir(),
                "size_bytes": size_bytes,
            }));
        }
        out.sort_by(|a, b| {
            b["size_bytes"]
                .as_u64()
                .unwrap_or(0)
                .cmp(&a["size_bytes"].as_u64().unwrap_or(0))
        });
        out.truncate(30);
        let total: u64 = out
            .iter()
            .map(|i| i["size_bytes"].as_u64().unwrap_or(0))
            .sum();
        (out, total)
    })
    .await
    .unwrap_or_else(|_| (Vec::new(), 0));

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "path": raw,
            "total_bytes": items.1,
            "items": items.0,
        })),
    )
        .into_response()
}
