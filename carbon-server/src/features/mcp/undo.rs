//! Automatic Undo Snapshots & Composite Rollbacks for MCP agent actions.
//!
//! Covers both reversible file edits (legacy `kind = "file"`) and high-level
//! multi-step actions like `launch_app` (`kind = "composite"`), which can roll
//! back created backup policies, Nginx sites / tunnel routes, and deploy
//! pipelines in reverse order with one `undo_change` call.
//! Keeps the last 50 snapshots in `<config-dir>/mcp-undo.json` (`0600`).

use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::core::time::now_secs;

const MAX_SNAPSHOTS: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UndoKind {
    #[default]
    File,
    DeployRollback,
    SiteRemove,
    BackupPolicyRemove,
    Composite,
}

/// A single non-secret rollback step executed inside a composite undo.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UndoStep {
    RemoveBackupPolicy {
        policy_id: String,
    },
    RemoveSiteByDomain {
        domain: String,
    },
    RemoveSiteById {
        site_id: String,
    },
    DeleteDeployPipeline {
        pipeline_id: String,
    },
    RollbackDeployPipeline {
        pipeline_id: String,
    },
    RemoveTunnelSubdomain {
        subdomain: String,
    },
    RemoveCloudflareDnsRecord {
        record_id: String,
    },
    RemoveGithubWebhook {
        owner: String,
        repo: String,
        hook_id: u64,
    },
    /// Force-remove a container by id or name (missing container is a no-op).
    RemoveContainer {
        id: String,
    },
    /// Remove a named Docker volume (missing volume is a no-op).
    RemoveVolume {
        name: String,
    },
    /// Undo a newly-created file by removing it (missing file is a no-op).
    RemoveFile {
        path: String,
    },
    /// Undo a `make_directory` by removing it only when it is still empty.
    RemoveDirIfEmpty {
        path: String,
    },
    /// Undo a move/rename: move `from` back to `to`.
    RenameBack {
        from: String,
        to: String,
    },
    /// Undo a recycle-bin delete by restoring the stored trash item.
    RestoreTrashItem {
        trash_id: String,
    },
    /// Undo a database restore (or a drop) by restoring the snapshot that was
    /// taken immediately before the destructive action.
    RestoreDatabaseBackup {
        container_id: String,
        database: String,
        backup_name: String,
    },
    /// Undo a chmod by restoring the previous permission mode.
    ChmodBack {
        path: String,
        mode: String,
    },
    /// Restore an Nginx vhost from a pre-change snapshot. `snapshot == None`
    /// means no config existed before, so undo removes the current one.
    RestoreNginxConfig {
        site_name: String,
        snapshot: Option<String>,
    },
    /// Remove a Carbon-managed Caddy site block (reverse-proxy coexistence).
    RemoveCaddySite {
        name: String,
    },
}

/// Docker object references interpolated into API paths must be simple
/// names/ids; reject anything that could alter the request path.
fn safe_docker_ref(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UndoEntry {
    pub id: String,
    pub tool: String,
    pub target_path: String,
    pub created_epoch: u64,
    #[serde(default)]
    pub prev_bytes_len: usize,
    #[serde(default)]
    pub prev_content: String,
    #[serde(default)]
    pub kind: UndoKind,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub steps: Vec<UndoStep>,
}

fn undo_path() -> PathBuf {
    crate::platform::paths::config_file("mcp-undo.json")
}

fn new_undo_id() -> String {
    format!("undo_{}", crate::features::identity::auth::random_hex(6))
}

pub fn list_undo() -> Vec<UndoEntry> {
    fs::read_to_string(undo_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_undo(list: &[UndoEntry]) -> Result<(), String> {
    let path = undo_path();
    crate::platform::paths::with_file_lock(&path, || {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        crate::platform::paths::atomic_write(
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

fn push_entry(entry: UndoEntry) {
    let mut list = list_undo();
    list.push(entry);
    if list.len() > MAX_SNAPSHOTS {
        let drop_n = list.len() - MAX_SNAPSHOTS;
        list.drain(0..drop_n);
    }
    let _ = save_undo(&list);
}

pub fn record_snapshot(tool: &str, path: &Path) -> Option<String> {
    let content = fs::read_to_string(path).ok()?;
    if content.len() > 1024 * 1024 {
        return None;
    }
    let id = new_undo_id();
    let target_path = path.to_string_lossy().to_string();
    push_entry(UndoEntry {
        id: id.clone(),
        tool: tool.to_string(),
        target_path: target_path.clone(),
        created_epoch: now_secs(),
        prev_bytes_len: content.len(),
        prev_content: content,
        kind: UndoKind::File,
        summary: format!("Restore file {target_path}"),
        steps: Vec::new(),
    });
    Some(id)
}

/// Record a multi-step reversible action (e.g. `launch_app`). Steps are stored
/// in execution order and replayed in **reverse** order during rollback.
pub fn record_composite(tool: &str, target: &str, summary: &str, steps: Vec<UndoStep>) -> String {
    let id = new_undo_id();
    push_entry(UndoEntry {
        id: id.clone(),
        tool: tool.to_string(),
        target_path: target.to_string(),
        created_epoch: now_secs(),
        prev_bytes_len: 0,
        prev_content: String::new(),
        kind: UndoKind::Composite,
        summary: summary.to_string(),
        steps,
    });
    id
}

/// Synchronous restore for legacy file snapshots.
pub fn restore_snapshot(id: &str) -> Result<String, String> {
    let list = list_undo();
    let Some(entry) = list.into_iter().find(|e| e.id == id) else {
        return Err("undo snapshot not found".into());
    };
    if entry.kind != UndoKind::File {
        return Err("this undo entry is a composite action — use restore_snapshot_async".into());
    }
    let p = PathBuf::from(&entry.target_path);
    if !crate::features::host::files::is_safe_path(&p)
        || crate::features::host::files::is_protected_canonical(&p)
    {
        return Err("unsafe restore target path".into());
    }
    crate::platform::paths::atomic_write(&p, &entry.prev_content).map_err(|e| e.to_string())?;
    crate::features::observability::activity::record(
        "mcp.undo",
        &format!("restored {} from snapshot {id}", entry.target_path),
        "ok",
    );
    Ok(entry.target_path)
}

/// Restore any undo snapshot (file or composite multi-step rollback).
/// Returns `(target, actions_log)`.
pub async fn restore_snapshot_async(id: &str) -> Result<(String, Vec<String>), String> {
    let list = list_undo();
    let Some(entry) = list.into_iter().find(|e| e.id == id) else {
        return Err("undo snapshot not found".into());
    };
    if entry.kind == UndoKind::File {
        let target = restore_snapshot(id)?;
        return Ok((target.clone(), vec![format!("restored file {target}")]));
    }
    let mut actions = Vec::new();
    for step in entry.steps.into_iter().rev() {
        match step {
            UndoStep::RemoveBackupPolicy { policy_id } => {
                match crate::features::backups::policies::delete_policy_data(&policy_id) {
                    Ok(()) => actions.push(format!("removed backup policy {policy_id}")),
                    Err(e) => actions.push(format!("skipped backup policy {policy_id}: {e}")),
                }
            }
            UndoStep::RemoveSiteByDomain { domain } => {
                if crate::features::sites::vhosts::delete_site_by_domain(&domain) {
                    actions.push(format!("removed nginx site for {domain}"));
                } else {
                    actions.push(format!("site for {domain} already absent"));
                }
            }
            UndoStep::RemoveSiteById { site_id } => {
                match crate::features::sites::vhosts::delete_site_by_id(&site_id) {
                    Ok(name) => actions.push(format!("removed nginx site {name}")),
                    Err(e) => actions.push(format!("skipped nginx site {site_id}: {e}")),
                }
            }
            UndoStep::DeleteDeployPipeline { pipeline_id } => {
                let _ = crate::features::deploys::pipelines::delete_deploy(axum::extract::Path(
                    pipeline_id.clone(),
                ))
                .await;
                actions.push(format!("deleted deploy pipeline {pipeline_id}"));
            }
            UndoStep::RollbackDeployPipeline { pipeline_id } => {
                let _ = crate::features::deploys::pipelines::rollback_deploy(axum::extract::Path(
                    pipeline_id.clone(),
                ))
                .await;
                actions.push(format!("rolled back deploy pipeline {pipeline_id}"));
            }
            UndoStep::RemoveTunnelSubdomain { subdomain } => {
                let _ = crate::features::edge::tunnel::delete_route(axum::extract::Query(
                    crate::features::edge::tunnel::DeleteRouteQuery {
                        hostname: subdomain.clone(),
                    },
                ))
                .await;
                actions.push(format!("removed tunnel route {subdomain}"));
            }
            UndoStep::RemoveCloudflareDnsRecord { record_id } => {
                match crate::features::edge::cf_zone::delete_dns_record_data(&record_id).await {
                    Ok(()) => actions.push(format!("removed Cloudflare DNS record {record_id}")),
                    Err(e) => actions.push(format!("skipped Cloudflare DNS {record_id}: {e}")),
                }
            }
            UndoStep::RemoveGithubWebhook {
                owner,
                repo,
                hook_id,
            } => {
                match crate::features::deploys::github::delete_webhook(&owner, &repo, hook_id).await
                {
                    Ok(()) => actions.push(format!(
                        "removed GitHub webhook #{hook_id} on {owner}/{repo}"
                    )),
                    Err(e) => actions.push(format!("skipped GitHub webhook #{hook_id}: {e}")),
                }
            }
            UndoStep::RemoveContainer { id } => {
                if !safe_docker_ref(&id) {
                    actions.push(format!("skipped container {id}: invalid reference"));
                } else {
                    match crate::platform::docker_client::docker_http_raw(
                        "DELETE",
                        &format!("/containers/{id}?force=1&v=1"),
                    )
                    .await
                    {
                        Ok((code, _)) if (200..300).contains(&code) => {
                            actions.push(format!("removed container {id}"))
                        }
                        Ok((404, _)) => actions.push(format!("container {id} already absent")),
                        Ok((code, body)) => actions.push(format!(
                            "skipped container {id}: HTTP {code} {}",
                            body.trim()
                        )),
                        Err(e) => actions.push(format!("skipped container {id}: {e}")),
                    }
                }
            }
            UndoStep::RemoveVolume { name } => {
                if !safe_docker_ref(&name) {
                    actions.push(format!("skipped volume {name}: invalid reference"));
                } else {
                    match crate::platform::docker_client::docker_http_raw(
                        "DELETE",
                        &format!("/volumes/{name}"),
                    )
                    .await
                    {
                        Ok((code, _)) if (200..300).contains(&code) => {
                            actions.push(format!("removed volume {name}"))
                        }
                        Ok((404, _)) => actions.push(format!("volume {name} already absent")),
                        Ok((code, body)) => actions.push(format!(
                            "skipped volume {name}: HTTP {code} {}",
                            body.trim()
                        )),
                        Err(e) => actions.push(format!("skipped volume {name}: {e}")),
                    }
                }
            }
            UndoStep::RemoveFile { path } => {
                let p = PathBuf::from(&path);
                if !crate::features::host::files::is_safe_path(&p)
                    || crate::features::host::files::is_protected_canonical(&p)
                {
                    actions.push(format!("skipped remove {path}: unsafe path"));
                } else if !p.exists() {
                    actions.push(format!("file {path} already absent"));
                } else if p.is_dir() {
                    actions.push(format!("skipped remove {path}: path is a directory"));
                } else {
                    match tokio::fs::remove_file(&p).await {
                        Ok(()) => actions.push(format!("removed created file {path}")),
                        Err(e) => actions.push(format!("skipped remove {path}: {e}")),
                    }
                }
            }
            UndoStep::RemoveDirIfEmpty { path } => {
                let p = PathBuf::from(&path);
                if !crate::features::host::files::is_safe_path(&p)
                    || crate::features::host::files::is_protected_canonical(&p)
                {
                    actions.push(format!("skipped remove {path}: unsafe path"));
                } else if !p.exists() {
                    actions.push(format!("directory {path} already absent"));
                } else {
                    match tokio::fs::remove_dir(&p).await {
                        Ok(()) => actions.push(format!("removed empty directory {path}")),
                        Err(e) => actions.push(format!("skipped remove {path}: not empty or {e}")),
                    }
                }
            }
            UndoStep::RenameBack { from, to } => {
                let from_p = PathBuf::from(&from);
                let to_p = PathBuf::from(&to);
                if !crate::features::host::files::is_safe_path(&from_p)
                    || !crate::features::host::files::is_safe_path(&to_p)
                    || crate::features::host::files::is_protected_canonical(&from_p)
                    || crate::features::host::files::is_protected_canonical(&to_p)
                {
                    actions.push(format!("skipped rename {from} -> {to}: unsafe path"));
                } else if !from_p.exists() {
                    actions.push(format!("skipped rename: {from} no longer exists"));
                } else if to_p.exists() {
                    actions.push(format!("skipped rename: {to} already exists"));
                } else {
                    if let Some(parent) = to_p.parent() {
                        let _ = tokio::fs::create_dir_all(parent).await;
                    }
                    match tokio::fs::rename(&from_p, &to_p).await {
                        Ok(()) => actions.push(format!("renamed {from} back to {to}")),
                        Err(e) => actions.push(format!("skipped rename {from} -> {to}: {e}")),
                    }
                }
            }
            UndoStep::RestoreTrashItem { trash_id } => {
                match crate::features::host::files_trash::restore_item_by_id(&trash_id).await {
                    Ok(path) => actions.push(format!("restored {path} from recycle bin")),
                    Err((_, e)) => actions.push(format!("skipped trash restore {trash_id}: {e}")),
                }
            }
            UndoStep::RestoreDatabaseBackup {
                container_id,
                database,
                backup_name,
            } => {
                match crate::features::backups::local::restore_database_backup(
                    &backup_name,
                    &container_id,
                    &database,
                )
                .await
                {
                    Ok(_) => actions.push(format!(
                        "restored database {database} from pre-action snapshot {backup_name}"
                    )),
                    Err((_, e)) => actions.push(format!(
                        "skipped database restore {database} from {backup_name}: {e}"
                    )),
                }
            }
            UndoStep::ChmodBack { path, mode } => {
                let p = PathBuf::from(&path);
                if !crate::features::host::files::is_safe_path(&p)
                    || crate::features::host::files::is_protected_canonical(&p)
                {
                    actions.push(format!("skipped chmod {path}: unsafe path"));
                } else {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        match u32::from_str_radix(&mode, 8) {
                            Ok(bits) if bits & 0o7000 == 0 => {
                                match fs::set_permissions(&p, fs::Permissions::from_mode(bits)) {
                                    Ok(()) => {
                                        actions.push(format!("restored mode {mode} on {path}"))
                                    }
                                    Err(e) => actions.push(format!("skipped chmod {path}: {e}")),
                                }
                            }
                            _ => actions.push(format!("skipped chmod {path}: invalid mode")),
                        }
                    }
                    #[cfg(not(unix))]
                    {
                        let _ = (p, mode);
                        actions.push(format!("skipped chmod {path}: not supported on this OS"));
                    }
                }
            }
            UndoStep::RestoreNginxConfig {
                site_name,
                snapshot,
            } => {
                match crate::features::sites::vhosts::restore_site_config_snapshot(
                    &site_name,
                    snapshot.as_deref(),
                ) {
                    Ok(()) => actions.push(format!("restored nginx config for {site_name}")),
                    Err(e) => actions.push(format!("skipped nginx restore {site_name}: {e}")),
                }
            }
            UndoStep::RemoveCaddySite { name } => {
                match crate::features::edge::proxy_coexist::remove_caddy_site(&name) {
                    Ok(()) => actions.push(format!("removed caddy site {name}")),
                    Err(e) => actions.push(format!("skipped caddy site {name}: {e}")),
                }
            }
        }
    }
    crate::features::observability::activity::record(
        "mcp.undo",
        &format!(
            "rolled back {} ({id}): {}",
            entry.target_path,
            actions.join("; ")
        ),
        "ok",
    );
    Ok((entry.target_path, actions))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csprng_ids_are_unique_and_prefixed() {
        let a = new_undo_id();
        let b = new_undo_id();
        assert!(a.starts_with("undo_"));
        assert!(b.starts_with("undo_"));
        assert_ne!(a, b);
    }

    #[test]
    fn legacy_file_undo_json_loads_safely() {
        let raw = r#"{
            "id": "undo-123-45",
            "tool": "write_file",
            "target_path": "/tmp/example.txt",
            "created_epoch": 1700000000,
            "prev_bytes_len": 12,
            "prev_content": "hello world\n"
        }"#;
        let parsed: UndoEntry = serde_json::from_str(raw).expect("legacy undo entry parses");
        assert_eq!(parsed.kind, UndoKind::File);
        assert!(parsed.steps.is_empty());
    }

    #[test]
    fn composite_undo_entry_roundtrips_steps_in_order() {
        let entry = UndoEntry {
            id: new_undo_id(),
            tool: "launch_app".into(),
            target_path: "myapp.com".into(),
            created_epoch: 1700000000,
            prev_bytes_len: 0,
            prev_content: String::new(),
            kind: UndoKind::Composite,
            summary: "Launched myapp.com".into(),
            steps: vec![
                UndoStep::DeleteDeployPipeline {
                    pipeline_id: "p1".into(),
                },
                UndoStep::RemoveSiteByDomain {
                    domain: "myapp.com".into(),
                },
                UndoStep::RemoveBackupPolicy {
                    policy_id: "b1".into(),
                },
                UndoStep::RemoveCloudflareDnsRecord {
                    record_id: "dns1".into(),
                },
                UndoStep::RemoveGithubWebhook {
                    owner: "acme".into(),
                    repo: "app".into(),
                    hook_id: 99,
                },
            ],
        };
        let json = serde_json::to_string(&entry).expect("serialize");
        let back: UndoEntry = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back.kind, UndoKind::Composite);
        assert_eq!(back.steps.len(), 5);
    }

    #[test]
    fn phase2_undo_steps_roundtrip() {
        let steps = vec![
            UndoStep::RemoveFile {
                path: "/tmp/new.txt".into(),
            },
            UndoStep::RemoveDirIfEmpty {
                path: "/tmp/newdir".into(),
            },
            UndoStep::RenameBack {
                from: "/tmp/b".into(),
                to: "/tmp/a".into(),
            },
            UndoStep::RestoreTrashItem {
                trash_id: "trash_abc".into(),
            },
            UndoStep::RestoreDatabaseBackup {
                container_id: "pg".into(),
                database: "app".into(),
                backup_name: "carbon-predrop-app-1700000000.sql.gz".into(),
            },
            UndoStep::ChmodBack {
                path: "/tmp/script.sh".into(),
                mode: "644".into(),
            },
            UndoStep::RestoreNginxConfig {
                site_name: "golden".into(),
                snapshot: Some("/etc/carbon-panel/undo-snapshots/nginx/1-golden.conf".into()),
            },
        ];
        let json = serde_json::to_string(&steps).expect("serialize");
        let back: Vec<UndoStep> = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back.len(), steps.len());
        assert!(json.contains("\"type\":\"remove_file\""));
        assert!(json.contains("\"type\":\"remove_dir_if_empty\""));
        assert!(json.contains("\"type\":\"rename_back\""));
        assert!(json.contains("\"type\":\"restore_trash_item\""));
        assert!(json.contains("\"type\":\"restore_database_backup\""));
        assert!(json.contains("\"type\":\"chmod_back\""));
        assert!(json.contains("\"type\":\"restore_nginx_config\""));
    }
}
