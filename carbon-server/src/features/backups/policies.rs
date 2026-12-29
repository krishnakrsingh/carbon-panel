//! Scheduled backup policies and retention pruning.
//! Extracted from `backups/local.rs`.

use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use super::local::{backup_dir, create_archive, resolve_source, sanitise_label, BackupFile};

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
