use axum::{
    body::Body,
    extract::Path as AxumPath,
    http::{header, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

const BACKUP_DIR: &str = "/home/arduino/server-data/backups";

#[derive(Serialize)]
pub struct BackupFile {
    pub name: String,
    pub size_bytes: u64,
    pub modified_epoch: u64,
}

#[derive(Deserialize)]
pub struct CreateBackupBody {
    pub target: Option<String>,
    pub label: Option<String>,
}

pub fn is_valid_backup_name(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

pub async fn list_backups() -> Json<Vec<BackupFile>> {
    let mut files = Vec::new();
    if let Ok(rd) = fs::read_dir(BACKUP_DIR) {
        for entry in rd.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() { continue; }
            let modified_epoch = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            files.push(BackupFile {
                name: entry.file_name().to_string_lossy().to_string(),
                size_bytes: meta.len(),
                modified_epoch,
            });
        }
    }
    files.sort_by(|a, b| b.modified_epoch.cmp(&a.modified_epoch));
    Json(files)
}

pub async fn create_backup(Json(body): Json<CreateBackupBody>) -> impl IntoResponse {
    let target = body.target.unwrap_or_else(|| "config".to_string());
    let label = body
        .label
        .unwrap_or_else(|| target.clone())
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect::<String>();
    let safe_label = if label.is_empty() { "snapshot".to_string() } else { label };
    let ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let archive_name = format!("carbon-{safe_label}-{ts}.tar.gz");
    let archive_path = format!("{BACKUP_DIR}/{archive_name}");

    let source_path = match target.as_str() {
        "config" => crate::paths::config_dir().to_string_lossy().into_owned(),
        "compose" => "/home/arduino/server-data/compose".to_string(),
        other if other.starts_with('/') && !other.contains("..") => other.to_string(),
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "invalid backup target" })),
            )
                .into_response();
        }
    };

    if !Path::new(&source_path).exists() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": format!("source path does not exist: {source_path}") })),
        )
            .into_response();
    }

    let _ = fs::create_dir_all(BACKUP_DIR);
    let src_clone = source_path.clone();
    let out_clone = archive_path.clone();
    let res = tokio::task::spawn_blocking(move || {
        Command::new("tar")
            .args(["-czf", &out_clone, "-C", "/", src_clone.trim_start_matches('/')])
            .output()
    })
    .await;

    match res {
        Ok(Ok(o)) if o.status.success() => {
            let size = fs::metadata(&archive_path).map(|m| m.len()).unwrap_or(0);
            crate::activity::record("backup", &format!("created {archive_name}"), "ok");
            (StatusCode::OK, Json(serde_json::json!({ "name": archive_name, "size_bytes": size }))).into_response()
        }
        Ok(Ok(o)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": String::from_utf8_lossy(&o.stderr).trim().to_string() })),
        )
            .into_response(),
        _ => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "backup command failed" })),
        )
            .into_response(),
    }
}

pub async fn download_backup(AxumPath(name): AxumPath<String>) -> impl IntoResponse {
    if !is_valid_backup_name(&name) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "invalid backup name" }))).into_response();
    }
    let path = PathBuf::from(BACKUP_DIR).join(&name);
    match tokio::fs::read(&path).await {
        Ok(bytes) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "application/gzip".to_string()),
                (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\"")),
            ],
            Body::from(bytes),
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "backup not found" }))).into_response(),
    }
}

pub async fn delete_backup(AxumPath(name): AxumPath<String>) -> impl IntoResponse {
    if !is_valid_backup_name(&name) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "invalid backup name" }))).into_response();
    }
    let path = PathBuf::from(BACKUP_DIR).join(&name);
    match tokio::fs::remove_file(&path).await {
        Ok(_) => {
            crate::activity::record("backup", &format!("deleted {name}"), "ok");
            (StatusCode::OK, Json(serde_json::json!({ "status": "deleted", "name": name }))).into_response()
        }
        Err(e) => (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_backup_name_validation() {
        assert!(is_valid_backup_name("carbon-config-123.tar.gz"));
        assert!(!is_valid_backup_name("../etc/passwd"));
        assert!(!is_valid_backup_name("foo/bar.tar.gz"));
    }
}
