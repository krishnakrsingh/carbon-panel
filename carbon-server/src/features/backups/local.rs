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

fn backup_dir() -> std::path::PathBuf {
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

fn resolve_source(target: &str) -> Result<String, String> {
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
            // Refuse targets that are an ancestor of the backup directory
            // (including `/`): tar would try to archive the backup archive
            // into itself and the whole filesystem into a disk-filling blob.
            let target_path = Path::new(other);
            if backup_dir().starts_with(target_path) {
                return Err("backup target must not contain the backup directory".to_string());
            }
            Ok(other.to_string())
        }
        _ => Err("invalid backup target".to_string()),
    }
}

/// Create a snapshot archive. Shared by the manual endpoint and policies.
/// Supports `config`, `compose`, absolute paths, and `db:<container_id>:<db_name>`.
async fn create_archive(target: &str, label: &str) -> Result<BackupFile, (StatusCode, String)> {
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
        Err((status, e)) => (status, Json(serde_json::json!({ "error": e }))).into_response(),
    }
}

pub async fn download_backup(AxumPath(name): AxumPath<String>) -> impl IntoResponse {
    if !is_valid_backup_name(&name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid backup name" })),
        )
            .into_response();
    }
    let path = backup_dir().join(&name);
    if !path.exists() {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "backup not found" })),
        )
            .into_response();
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
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid backup name" })),
        )
            .into_response();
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
        Err(e) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

// ---------- Backup policies (BACK-02/03) + restore (BACK-04) ----------

#[derive(Clone, Serialize, Deserialize)]
pub struct BackupPolicy {
    pub id: String,
    pub name: String,
    pub target: String,
    pub label: String,
    pub interval: String, // "daily" | "weekly"
    pub retention: usize,
    /// Optional scp destination like `user@host:/backups/` (empty = local only).
    pub destination: String,
    pub enabled: bool,
    pub last_run_epoch: u64,
}

fn policies_path() -> PathBuf {
    crate::platform::paths::config_file("backup-policies.json")
}

fn load_policies() -> Vec<BackupPolicy> {
    crate::store::state_db::load("backup-policies", &policies_path()).unwrap_or_default()
}

fn save_policies(policies: &[BackupPolicy]) -> Result<(), String> {
    crate::store::state_db::save("backup-policies", &policies_path(), &policies.to_vec())
}

/// A policy is due when it never ran, or its interval has elapsed. Pure.
pub fn policy_due(policy: &BackupPolicy, now: u64) -> bool {
    if !policy.enabled {
        return false;
    }
    if policy.last_run_epoch == 0 {
        return true;
    }
    let interval = if policy.interval == "weekly" {
        7 * 86400
    } else {
        86400
    };
    now.saturating_sub(policy.last_run_epoch) >= interval
}

/// Names (newest first) of archives for `label` beyond `retention` — pure
/// selection over (name, modified) pairs so pruning is unit-testable.
pub fn prune_candidates(
    mut files: Vec<(String, u64)>,
    label: &str,
    retention: usize,
) -> Vec<String> {
    let prefix = format!("carbon-{}-", sanitise_label(label));
    files.retain(|(name, _)| name.starts_with(&prefix));
    files.sort_by_key(|f| std::cmp::Reverse(f.1));
    files
        .into_iter()
        .skip(retention.max(1))
        .map(|(name, _)| name)
        .collect()
}

fn prune_for_policy(label: &str, retention: usize) -> usize {
    let files: Vec<(String, u64)> = fs::read_dir(backup_dir())
        .ok()
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let meta = e.metadata().ok()?;
                    let modified = meta
                        .modified()
                        .ok()?
                        .duration_since(UNIX_EPOCH)
                        .ok()?
                        .as_secs();
                    Some((e.file_name().to_string_lossy().into_owned(), modified))
                })
                .collect()
        })
        .unwrap_or_default();
    let mut deleted = 0;
    for name in prune_candidates(files, label, retention) {
        if fs::remove_file(backup_dir().join(&name)).is_ok() {
            deleted += 1;
        }
    }
    deleted
}

async fn run_policy(policy: &BackupPolicy) -> Result<BackupFile, String> {
    let file = create_archive(&policy.target, &policy.label)
        .await
        .map_err(|(_, e)| e)?;
    if !policy.destination.trim().is_empty() {
        let archive_path = backup_dir().join(&file.name);
        let dest = policy.destination.trim().to_string();
        // A destination matching a configured cloud remote uploads via
        // rclone; anything else is treated as an scp-style target.
        if let Some(cloud_dest) = crate::features::backups::cloud_backup::find_destination(&dest) {
            crate::features::backups::cloud_backup::upload_local_file(
                &cloud_dest,
                &archive_path,
                &file.name,
            )
            .await
            .map_err(|e| format!("cloud upload to {} failed: {e}", cloud_dest.name))?;
            let pruned = prune_for_policy(&policy.label, policy.retention);
            crate::features::observability::activity::record(
                "backup.policy",
                &format!(
                    "policy {} ran -> {} uploaded to {} (pruned {pruned})",
                    policy.name, file.name, cloud_dest.name
                ),
                "ok",
            );
            return Ok(file);
        }
        let res = tokio::task::spawn_blocking(move || {
            Command::new("scp")
                .args([
                    "-o",
                    "BatchMode=yes",
                    "-o",
                    "ConnectTimeout=15",
                    archive_path.to_string_lossy().as_ref(),
                    &dest,
                ])
                .output()
        })
        .await;
        match res {
            Ok(Ok(o)) if o.status.success() => {}
            Ok(Ok(o)) => {
                return Err(format!(
                    "remote copy failed: {}",
                    String::from_utf8_lossy(&o.stderr).trim()
                ))
            }
            _ => return Err("remote copy failed to run (is scp installed?)".to_string()),
        }
    }
    let pruned = prune_for_policy(&policy.label, policy.retention);
    crate::features::observability::activity::record(
        "backup.policy",
        &format!(
            "policy {} ran -> {} (pruned {pruned})",
            policy.name, file.name
        ),
        "ok",
    );
    Ok(file)
}

pub fn spawn_scheduler() {
    tokio::spawn(async move {
        loop {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let mut policies = load_policies();
            let mut changed = false;
            for policy in policies.iter_mut() {
                let policy_snapshot = policy.clone();
                if policy_due(&policy_snapshot, now) {
                    match run_policy(&policy_snapshot).await {
                        Ok(_) => {
                            policy.last_run_epoch = now;
                            changed = true;
                        }
                        Err(e) => {
                            crate::features::observability::activity::record(
                                "backup.policy",
                                &format!("policy {} failed: {e}", policy.name),
                                "err",
                            );
                            // Still stamp a retry time so a broken target doesn't hammer every minute.
                            policy.last_run_epoch = now;
                            changed = true;
                        }
                    }
                }
            }
            if changed {
                let _ = save_policies(&policies);
            }
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        }
    });
}

pub async fn list_policies() -> impl IntoResponse {
    Json(load_policies())
}

#[derive(Deserialize)]
pub struct PolicyBody {
    pub name: String,
    pub target: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub interval: Option<String>,
    #[serde(default)]
    pub retention: Option<usize>,
    #[serde(default)]
    pub destination: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
}

pub async fn create_policy(Json(body): Json<PolicyBody>) -> impl IntoResponse {
    let interval = body.interval.clone().unwrap_or_else(|| "daily".to_string());
    if interval != "daily" && interval != "weekly" {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "interval must be daily or weekly" })),
        )
            .into_response();
    }
    let retention = body.retention.unwrap_or(7).clamp(1, 50);
    if resolve_source(&body.target).is_err() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid backup target" })),
        )
            .into_response();
    }
    if body.name.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "policy name required" })),
        )
            .into_response();
    }
    if let Some(dest) = &body.destination {
        // Either an scp-style `user@host:/path` target or the name/id of a
        // configured cloud destination (uploaded via rclone at run time).
        let d = dest.trim();
        let is_cloud_dest =
            !d.is_empty() && crate::features::backups::cloud_backup::find_destination(d).is_some();
        if !d.is_empty()
            && !is_cloud_dest
            && (!d.contains(':')
                || d.chars()
                    .any(|c| matches!(c, ';' | '|' | '&' | '`' | '$' | '\n')))
        {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "destination must be a cloud destination name or look like user@host:/path" })),
            )
                .into_response();
        }
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut policies = load_policies();
    let base_id = format!("{}-{}", sanitise_label(&body.name), now % 100_000);
    let mut id = base_id.clone();
    let mut n = 1;
    while policies.iter().any(|p| p.id == id) {
        n += 1;
        id = format!("{base_id}-{n}");
    }
    let policy = BackupPolicy {
        id,
        name: body.name.trim().to_string(),
        target: body.target.clone(),
        label: sanitise_label(body.label.as_deref().unwrap_or(&body.target)),
        interval,
        retention,
        destination: body.destination.clone().unwrap_or_default(),
        enabled: body.enabled.unwrap_or(true),
        last_run_epoch: 0,
    };
    policies.push(policy.clone());
    match save_policies(&policies) {
        Ok(()) => {
            crate::features::observability::activity::record(
                "backup.policy",
                &format!("created policy {}", policy.name),
                "ok",
            );
            (StatusCode::OK, Json(serde_json::json!(policy))).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn delete_policy(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut policies = load_policies();
    let before = policies.len();
    policies.retain(|p| p.id != id);
    if policies.len() == before {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "policy not found" })),
        )
            .into_response();
    }
    match save_policies(&policies) {
        Ok(()) => (
            StatusCode::OK,
            Json(serde_json::json!({ "status": "deleted" })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn run_policy_now(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut policies = load_policies();
    let Some(pos) = policies.iter().position(|p| p.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "policy not found" })),
        )
            .into_response();
    };
    let snapshot = policies[pos].clone();
    match run_policy(&snapshot).await {
        Ok(file) => {
            policies[pos].last_run_epoch = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let _ = save_policies(&policies);
            (
                StatusCode::OK,
                Json(serde_json::json!({ "status": "ok", "name": file.name })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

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

pub async fn restore_backup(
    AxumPath(name): AxumPath<String>,
    Json(body): Json<RestoreBody>,
) -> impl IntoResponse {
    if !is_valid_backup_name(&name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid backup name" })),
        )
            .into_response();
    }
    let target = PathBuf::from(body.target_dir.trim());
    if crate::features::host::files::is_protected_canonical(&target) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "restore target is a protected system path" })),
        )
            .into_response();
    }
    if !crate::features::host::files::is_safe_path(&target) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "unsafe restore target directory" })),
        )
            .into_response();
    }
    let archive = backup_dir().join(&name);
    if !archive.exists() {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "backup not found" })),
        )
            .into_response();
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
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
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
