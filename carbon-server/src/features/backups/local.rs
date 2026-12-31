use axum::{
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

pub(super) fn backup_dir() -> std::path::PathBuf {
    crate::platform::paths::backup_dir()
}

#[derive(Clone, Serialize)]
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
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Best-effort safety snapshots before destructive actions (`BKP-02`):
/// database restores dump the current state first ([`pre_action_db_backup`]),
/// image upgrades tag the running image as a rollback point (docker.rs), and
/// stack YAML edits copy the previous compose file into the backup dir
/// (docker.rs). Every path records success/failure in the activity log and
/// surfaces the rollback artifact in its API response; none blocks the
/// explicitly requested action itself.
/// Dump a SQL database to the backup dir before overwriting it (restore
/// path of `BKP-02`). Returns the archive name on success.
pub async fn pre_action_db_backup(container_id: &str, db_name: &str) -> Option<String> {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let safe_label = sanitise_label(db_name);
    let archive_name = format!("carbon-pre-db-{}-{}.sql.gz", safe_label, ts);
    let archive_path = backup_dir().join(&archive_name);
    let _ = fs::create_dir_all(backup_dir());
    match crate::features::databases::engines::dump_database_to_file(
        container_id,
        db_name,
        &archive_path,
    )
    .await
    {
        Ok(_) => {
            if let Err(e) = verify_backup_archive_async(archive_path.clone()).await {
                let _ = fs::remove_file(&archive_path);
                crate::features::observability::activity::record(
                    "backup.pre_action",
                    &format!("pre-restore dump of {db_name} FAILED verification: {e}"),
                    "error",
                );
                return None;
            }
            crate::features::observability::activity::record(
                "backup.pre_action",
                &format!("pre-restore snapshot of {db_name}: {archive_name}"),
                "ok",
            );
            Some(archive_name)
        }
        Err(e) => {
            crate::features::observability::activity::record(
                "backup.pre_action",
                &format!("pre-restore dump of {db_name} FAILED: {e}"),
                "error",
            );
            None
        }
    }
}

/// Post-create integrity check (`BKP-03`): the archive must be non-empty
/// and readable end-to-end (tar listing for `.tar.gz`, `gzip -t` for
/// `.sql.gz`). A backup that cannot be restored must fail loudly at
/// creation time, not silently at disaster-recovery time.
pub(crate) fn verify_backup_archive(path: &Path) -> Result<(), String> {
    let meta = fs::metadata(path).map_err(|e| format!("backup archive missing: {e}"))?;
    if meta.len() == 0 {
        return Err("backup archive is empty (0 bytes)".to_string());
    }
    let name = path.to_string_lossy().to_ascii_lowercase();
    if name.ends_with(".sql.gz") {
        let out = Command::new("gzip")
            .args(["-t", &path.to_string_lossy()])
            .output()
            .map_err(|e| format!("gzip verify unavailable: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "gzip integrity check failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        return Ok(());
    }
    let out = Command::new("tar")
        .args(["-tzf", &path.to_string_lossy()])
        .output()
        .map_err(|e| format!("tar verify unavailable: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "tar integrity check failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    if out.stdout.is_empty() {
        return Err("backup archive contains no entries".to_string());
    }
    Ok(())
}

async fn verify_backup_archive_async(path: PathBuf) -> Result<(), String> {
    tokio::task::spawn_blocking(move || verify_backup_archive(&path))
        .await
        .unwrap_or_else(|_| Err("backup verification task panicked".to_string()))
}

pub async fn list_backups() -> Json<Vec<BackupFile>> {
    let mut files = Vec::new();
    if let Ok(rd) = fs::read_dir(backup_dir()) {
        for entry in rd.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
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
    files.sort_by_key(|f| std::cmp::Reverse(f.modified_epoch));
    Json(files)
}

pub(crate) fn sanitise_label(label: &str) -> String {
    let cleaned: String = label
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if cleaned.is_empty() {
        "snapshot".to_string()
    } else {
        cleaned
    }
}

pub(super) fn resolve_source(target: &str) -> Result<String, String> {
    match target {
        "config" => Ok(crate::platform::paths::config_dir()
            .to_string_lossy()
            .into_owned()),
        "compose" => Ok(crate::platform::paths::compose_dir()
            .to_string_lossy()
            .into_owned()),
        db if db.starts_with("db:") => {
            let parts: Vec<&str> = db.split(':').collect();
            if parts.len() == 3
                && !parts[1].is_empty()
                && crate::features::databases::engines::valid_db_name(parts[2])
            {
                Ok(db.to_string())
            } else {
                Err("DB backup target must look like db:<container_id>:<db_name>".to_string())
            }
        }
        other if other.starts_with('/') && !other.contains("..") => {
            // Arbitrary absolute paths are no longer archivable: a caller could
            // snapshot `/etc/shadow`, `/root/.ssh`, or the panel config dir.
            // Only operator data roots are allowed.
            const ALLOWED_ROOTS: &[&str] = &["/home", "/var/www", "/srv", "/opt"];
            let target_path = Path::new(other);
            if !ALLOWED_ROOTS
                .iter()
                .any(|root| target_path.starts_with(root))
            {
                return Err(
                    "backup target must be 'config', 'compose', 'db:<container>:<db>', or a path under /home, /var/www, /srv, or /opt"
                        .to_string(),
                );
            }
            if crate::features::host::files::is_protected_canonical(target_path)
                || crate::features::host::files::is_read_protected(target_path)
            {
                return Err("backup target is a protected path".to_string());
            }
            // Refuse targets that are an ancestor of the backup directory
            // (including `/`): tar would try to archive the backup archive
            // into itself and the whole filesystem into a disk-filling blob.
            if backup_dir().starts_with(target_path) {
                return Err("backup target must not contain the backup directory".to_string());
            }
            Ok(other.to_string())
        }
        _ => Err("invalid backup target".to_string()),
    }
}

/// Take a database snapshot archive immediately before a destructive database
/// operation (e.g. `drop_database`) so the MCP undo engine can restore it.
pub(crate) async fn snapshot_database(
    container_id: &str,
    database: &str,
) -> Result<String, (StatusCode, String)> {
    let target = format!("db:{container_id}:{database}");
    let label = format!("predrop-{database}");
    let file = create_archive(&target, &label).await?;
    Ok(file.name)
}

/// Create a snapshot archive. Shared by the manual endpoint and policies.
/// Supports `config`, `compose`, absolute paths, and `db:<container_id>:<db_name>`.
pub(super) async fn create_archive(
    target: &str,
    label: &str,
) -> Result<BackupFile, (StatusCode, String)> {
    let safe_label = sanitise_label(label);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if let Some(rest) = target.strip_prefix("db:") {
        let mut parts = rest.splitn(2, ':');
        let (Some(ct_id), Some(db_name)) = (parts.next(), parts.next()) else {
            return Err((StatusCode::BAD_REQUEST, "invalid db: target".into()));
        };
        let archive_name = format!("carbon-{safe_label}-{ts}.sql.gz");
        let archive_path = backup_dir().join(&archive_name);
        let _ = fs::create_dir_all(backup_dir());
        let size = crate::features::databases::engines::dump_database_to_file(
            ct_id,
            db_name,
            &archive_path,
        )
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
        if let Err(e) = verify_backup_archive_async(archive_path.clone()).await {
            let _ = fs::remove_file(&archive_path);
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("backup verification failed: {e}"),
            ));
        }
        return Ok(BackupFile {
            name: archive_name,
            size_bytes: size,
            modified_epoch: ts,
        });
    }
    let archive_name = format!("carbon-{safe_label}-{ts}.tar.gz");
    let archive_path = format!("{}/{archive_name}", backup_dir().display());
    let source_path = match resolve_source(target) {
        Ok(s) => s,
        Err(e) => return Err((StatusCode::BAD_REQUEST, e)),
    };
    if !Path::new(&source_path).exists() {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("source path does not exist: {source_path}"),
        ));
    }
    let _ = fs::create_dir_all(backup_dir());
    let src_clone = source_path.clone();
    let out_clone = archive_path.clone();
    let res = tokio::task::spawn_blocking(move || {
        Command::new("tar")
            .args([
                "-czf",
                &out_clone,
                "-C",
                "/",
                src_clone.trim_start_matches('/'),
            ])
            .output()
    })
    .await;
    match res {
        Ok(Ok(o)) if o.status.success() => {
            if let Err(e) = verify_backup_archive_async(PathBuf::from(&archive_path)).await {
                let _ = fs::remove_file(&archive_path);
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("backup verification failed: {e}"),
                ));
            }
            let size = fs::metadata(&archive_path).map(|m| m.len()).unwrap_or(0);
            let modified_epoch = fs::metadata(&archive_path)
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(ts);
            Ok(BackupFile {
                name: archive_name,
                size_bytes: size,
                modified_epoch,
            })
        }
        Ok(Ok(o)) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            String::from_utf8_lossy(&o.stderr).trim().to_string(),
        )),
        _ => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            "backup command failed".to_string(),
        )),
    }
}

pub async fn create_backup(Json(body): Json<CreateBackupBody>) -> impl IntoResponse {
    let target = body.target.unwrap_or_else(|| "config".to_string());
    let label = body.label.unwrap_or_else(|| target.clone());
    match create_archive(&target, &label).await {
        Ok(f) => {
            crate::features::observability::activity::record(
                "backup",
                &format!("created {}", f.name),
                "ok",
            );
            (
                StatusCode::OK,
                Json(serde_json::json!({ "name": f.name, "size_bytes": f.size_bytes })),
            )
                .into_response()
        }
        Err((status, e)) => crate::core::error::CarbonError::new(status, e).into_response(),
    }
}

pub async fn download_backup(AxumPath(name): AxumPath<String>) -> impl IntoResponse {
    if !is_valid_backup_name(&name) {
        return crate::core::error::CarbonError::bad_request("invalid backup name").into_response();
    }
    let path = backup_dir().join(&name);
    if !path.exists() {
        return crate::core::error::CarbonError::not_found("backup not found").into_response();
    }
    match crate::features::host::files::stream_file_body(&path).await {
        Ok(body) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "application/gzip".to_string()),
                (
                    header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{name}\""),
                ),
            ],
            body,
        )
            .into_response(),
        Err((code, msg)) => (code, msg).into_response(),
    }
}

pub async fn delete_backup(AxumPath(name): AxumPath<String>) -> impl IntoResponse {
    if !is_valid_backup_name(&name) {
        return crate::core::error::CarbonError::bad_request("invalid backup name").into_response();
    }
    let path = backup_dir().join(&name);
    match tokio::fs::remove_file(&path).await {
        Ok(_) => {
            crate::features::observability::activity::record(
                "backup",
                &format!("deleted {name}"),
                "ok",
            );
            (
                StatusCode::OK,
                Json(serde_json::json!({ "status": "deleted", "name": name })),
            )
                .into_response()
        }
        Err(e) => crate::core::error::CarbonError::not_found(e.to_string()).into_response(),
    }
}

// ---------- Backup policies (BACK-02/03) + restore (BACK-04) ----------

pub use super::policies::{
    create_policy, delete_policy, list_policies, run_policy_now, spawn_scheduler,
};
#[cfg(test)]
use super::policies::{policy_due, prune_candidates, BackupPolicy};

/// True when every tar entry is a safe relative path (no absolute paths,
/// no `..` components, no drive letters). Pure — the restore safety gate.
pub fn validate_tar_listing(entries: &[String]) -> bool {
    entries.iter().all(|e| {
        let entry = e.trim();
        if entry.is_empty() {
            return true;
        }
        if entry.starts_with('/') || entry.starts_with('\\') {
            return false;
        }
        let bytes = entry.as_bytes();
        if bytes.len() >= 2 && bytes[1] == b':' {
            return false; // windows drive
        }
        !entry.split('/').any(|part| part == "..")
    })
}

#[derive(Deserialize)]
pub struct RestoreBody {
    pub target_dir: String,
}

#[derive(Deserialize)]
pub struct RestoreDbBackupBody {
    pub container_id: String,
    pub database: String,
}

/// Restore a `.sql.gz` database backup archive from the backup directory into
/// a running SQL database container. Used by the REST API and MCP tool.
pub async fn restore_database_backup(
    backup_name: &str,
    container_id: &str,
    database: &str,
) -> Result<serde_json::Value, (StatusCode, String)> {
    if !is_valid_backup_name(backup_name) || !backup_name.ends_with(".sql.gz") {
        return Err((
            StatusCode::BAD_REQUEST,
            "backup must be a .sql.gz database archive".into(),
        ));
    }
    let path = backup_dir().join(backup_name);
    let bytes = tokio::fs::read(&path).await.map_err(|e| {
        (
            StatusCode::NOT_FOUND,
            format!("backup '{backup_name}' not readable: {e}"),
        )
    })?;
    crate::features::databases::engines::restore_database_from_bytes(container_id, database, &bytes)
        .await
}

pub async fn restore_db_backup_handler(
    AxumPath(name): AxumPath<String>,
    Json(body): Json<RestoreDbBackupBody>,
) -> impl IntoResponse {
    match restore_database_backup(&name, &body.container_id, &body.database).await {
        Ok(value) => (StatusCode::OK, Json(value)).into_response(),
        Err((code, msg)) => crate::core::error::CarbonError::new(code, msg).into_response(),
    }
}

pub async fn restore_backup(
    AxumPath(name): AxumPath<String>,
    Json(body): Json<RestoreBody>,
) -> impl IntoResponse {
    if !is_valid_backup_name(&name) {
        return crate::core::error::CarbonError::bad_request("invalid backup name").into_response();
    }
    let target = PathBuf::from(body.target_dir.trim());
    if crate::features::host::files::is_protected_canonical(&target) {
        return crate::core::error::CarbonError::forbidden(
            "restore target is a protected system path",
        )
        .into_response();
    }
    if !crate::features::host::files::is_safe_path(&target) {
        return crate::core::error::CarbonError::bad_request("unsafe restore target directory")
            .into_response();
    }
    let archive = backup_dir().join(&name);
    if !archive.exists() {
        return crate::core::error::CarbonError::not_found("backup not found").into_response();
    }
    let res = tokio::task::spawn_blocking(move || -> Result<usize, String> {
        let listing = Command::new("tar")
            .args(["-tzf", archive.to_string_lossy().as_ref()])
            .output()
            .map_err(|e| e.to_string())?;
        if !listing.status.success() {
            return Err("archive is not a readable tar.gz".to_string());
        }
        let entries: Vec<String> = String::from_utf8_lossy(&listing.stdout)
            .lines()
            .map(|s| s.to_string())
            .collect();
        if !validate_tar_listing(&entries) {
            return Err("archive contains unsafe paths; refusing to restore".to_string());
        }
        // Name checks alone miss symlink/hardlink entries: a link entry plus
        // a file written through it escapes the target directory.
        let verbose = Command::new("tar")
            .args(["-tvzf", archive.to_string_lossy().as_ref()])
            .output()
            .map_err(|e| e.to_string())?;
        if !verbose.status.success() {
            return Err("archive is not a readable tar.gz".to_string());
        }
        if crate::features::host::files::tar_listing_has_links(&String::from_utf8_lossy(
            &verbose.stdout,
        )) {
            return Err(
                "archive contains symlink/hardlink entries; refusing to restore".to_string(),
            );
        }
        fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        let count = entries.iter().filter(|e| !e.trim().is_empty()).count();
        let out = Command::new("tar")
            .args([
                "-xzf",
                archive.to_string_lossy().as_ref(),
                "-C",
                target.to_string_lossy().as_ref(),
                "--no-same-owner",
            ])
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(format!(
                "extract failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(count)
    })
    .await;
    match res {
        Ok(Ok(count)) => {
            crate::features::observability::activity::record(
                "backup.restore",
                &format!("restored {name} -> {}", body.target_dir),
                "ok",
            );
            (
                StatusCode::OK,
                Json(serde_json::json!({ "status": "ok", "entries": count })),
            )
                .into_response()
        }
        Ok(Err(e)) => crate::core::error::CarbonError::bad_request(e).into_response(),
        Err(e) => crate::core::error::CarbonError::internal(e.to_string()).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(interval: &str, last: u64, enabled: bool) -> BackupPolicy {
        BackupPolicy {
            id: "p1".into(),
            name: "t".into(),
            target: "config".into(),
            label: "config".into(),
            interval: interval.into(),
            retention: 3,
            destination: String::new(),
            enabled,
            last_run_epoch: last,
        }
    }

    #[test]
    fn test_policy_due() {
        assert!(policy_due(&policy("daily", 0, true), 1000));
        assert!(!policy_due(&policy("daily", 1000, true), 1000 + 3600));
        assert!(policy_due(&policy("daily", 1000, true), 1000 + 86400));
        assert!(!policy_due(&policy("weekly", 1000, true), 1000 + 86400));
        assert!(policy_due(&policy("weekly", 1000, true), 1000 + 7 * 86400));
        assert!(!policy_due(&policy("daily", 0, false), 1000));
    }

    #[test]
    fn test_prune_candidates_keeps_newest() {
        let files = vec![
            ("carbon-config-100.tar.gz".to_string(), 100),
            ("carbon-config-300.tar.gz".to_string(), 300),
            ("carbon-config-200.tar.gz".to_string(), 200),
            ("carbon-stacks-999.tar.gz".to_string(), 999),
            ("other.tar.gz".to_string(), 9999),
        ];
        assert_eq!(
            prune_candidates(files.clone(), "config", 2),
            vec!["carbon-config-100.tar.gz"]
        );
        assert!(prune_candidates(files, "config", 5).is_empty());
    }

    #[test]
    fn test_tar_listing_validation() {
        assert!(validate_tar_listing(&[
            "home/arduino/file.txt".into(),
            "etc/carbon/config.json".into()
        ]));
        assert!(!validate_tar_listing(&["/etc/passwd".into()]));
        assert!(!validate_tar_listing(&["../evil".into()]));
        assert!(!validate_tar_listing(&["ok/../../evil".into()]));
        assert!(!validate_tar_listing(&["C:\\evil".into()]));
        assert!(validate_tar_listing(&[]));
    }

    #[test]
    fn test_backup_name_validation() {
        assert!(is_valid_backup_name("carbon-config-123.tar.gz"));
        assert!(!is_valid_backup_name("../etc/passwd"));
        assert!(!is_valid_backup_name("foo/bar.tar.gz"));
    }
}
