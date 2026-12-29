//! Whole-host migration bundle export/preview (`BACK-06`):
//! exports Carbon configuration files (sites, deploys, crons, backup policies,
//! WAF, monitors, tamper watches) into a checksummed tar.gz archive.

use axum::{body::Bytes, http::StatusCode, response::IntoResponse, Json};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Serialize)]
pub struct MigrationMember {
    pub file: String,
    pub sha256: String,
    pub bytes: u64,
}

const MIGRATION_FILES: &[&str] = &[
    "sites.json",
    "deploys.json",
    "crons.json",
    "backup-policies.json",
    "waf.json",
    "monitors.json",
    "tamper.json",
    "cloud-destinations.json",
    "notifications.json",
];

pub async fn export_migration_bundle() -> impl IntoResponse {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let cfg_dir = crate::platform::paths::config_dir();
    let backup_dir = crate::platform::paths::backup_dir();
    let _ = fs::create_dir_all(&backup_dir);

    // Stage the bundle from the state DB (authoritative since ARC-01),
    // falling back to the JSON mirror files for non-migrated registries
    // (tamper watches). Manifest checksums cover exactly what is archived.
    let stage_dir = backup_dir.join(format!(".export-{ts}"));
    let _ = fs::remove_dir_all(&stage_dir);
    if let Err(e) = fs::create_dir_all(&stage_dir) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }
    let mut members = Vec::new();
    let mut present_files = Vec::new();
    for name in MIGRATION_FILES {
        let stem = name.trim_end_matches(".json");
        let p = cfg_dir.join(name);
        if let Some(bytes) = crate::store::state_db::registry_bytes(stem, &p) {
            if fs::write(stage_dir.join(name), &bytes).is_err() {
                continue;
            }
            let mut h = Sha256::new();
            h.update(&bytes);
            members.push(MigrationMember {
                file: (*name).to_string(),
                sha256: hex::encode(h.finalize()),
                bytes: bytes.len() as u64,
            });
            present_files.push((*name).to_string());
        }
    }
    let manifest_path = stage_dir.join("migration-manifest.json");
    let manifest = serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "created_epoch": ts,
        "members": members,
    });
    if let Err(e) = crate::platform::paths::atomic_write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest).unwrap_or_default(),
    ) {
        let _ = fs::remove_dir_all(&stage_dir);
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }
    present_files.push("migration-manifest.json".to_string());

    let archive_name = format!("carbon-migration-{ts}.tar.gz");
    let archive_path = backup_dir.join(&archive_name);
    let out_str = archive_path.to_string_lossy().to_string();
    let dir_str = stage_dir.to_string_lossy().to_string();
    let stage_for_cleanup = stage_dir.clone();
    let res = tokio::task::spawn_blocking(move || {
        let mut cmd = Command::new("tar");
        cmd.args(["-czf", &out_str, "-C", &dir_str]);
        for f in &present_files {
            cmd.arg(f);
        }
        cmd.output()
    })
    .await;
    let _ = fs::remove_dir_all(&stage_for_cleanup);

    match res {
        Ok(Ok(o)) if o.status.success() => {
            let size = fs::metadata(&archive_path).map(|m| m.len()).unwrap_or(0);
            crate::features::observability::activity::record(
                "backup.migration",
                &format!("exported migration bundle {archive_name} ({size} bytes)"),
                "ok",
            );
            Json(serde_json::json!({
                "name": archive_name,
                "size_bytes": size,
                "members": members,
                "download_url": format!("/api/backups/{archive_name}/download"),
            }))
            .into_response()
        }
        Ok(Ok(o)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": String::from_utf8_lossy(&o.stderr).trim() })),
        )
            .into_response(),
        _ => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "failed to build migration archive" })),
        )
            .into_response(),
    }
}

/// Pure validator for migration archive member names (`BKP-04`): allows only
/// exact basenames from `MIGRATION_FILES` (plus optional manifest).
pub fn is_allowed_migration_member(name: &str) -> bool {
    let trimmed = name.trim().trim_start_matches("./");
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return false;
    }
    trimmed == "migration-manifest.json" || MIGRATION_FILES.contains(&trimmed)
}

/// Import a whole-host migration bundle (`POST /api/backups/migration/import`).
/// Validates every archive entry against `MIGRATION_FILES` before extracting.
pub async fn import_migration_bundle(body: Bytes) -> impl IntoResponse {
    if body.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "empty migration bundle" })),
        )
            .into_response();
    }
    if body.len() > 32 * 1024 * 1024 {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(serde_json::json!({ "error": "migration bundle exceeds 32 MB limit" })),
        )
            .into_response();
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let cfg_dir = crate::platform::paths::config_dir();
    let backup_dir = crate::platform::paths::backup_dir();
    let _ = fs::create_dir_all(&backup_dir);
    let _ = fs::create_dir_all(cfg_dir);
    let tmp_path = backup_dir.join(format!(".import-migration-{ts}.tar.gz"));
    if let Err(e) = fs::write(&tmp_path, &body) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }
    let tmp_str = tmp_path.to_string_lossy().to_string();
    let list_out =
        tokio::task::spawn_blocking(move || Command::new("tar").args(["-tzf", &tmp_str]).output())
            .await;
    let members: Vec<String> = match list_out {
        Ok(Ok(o)) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .lines()
            .map(|l| l.trim().trim_start_matches("./").to_string())
            .filter(|l| !l.is_empty())
            .collect(),
        _ => {
            let _ = fs::remove_file(&tmp_path);
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "invalid tar.gz archive" })),
            )
                .into_response();
        }
    };
    if members.is_empty() {
        let _ = fs::remove_file(&tmp_path);
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "archive is empty" })),
        )
            .into_response();
    }
    for m in &members {
        if !is_allowed_migration_member(m) {
            let _ = fs::remove_file(&tmp_path);
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": format!("disallowed entry in migration bundle: {m}") })),
            )
                .into_response();
        }
    }
    let tmp_str = tmp_path.to_string_lossy().to_string();
    let dir_str = cfg_dir.to_string_lossy().to_string();
    let extract_out = tokio::task::spawn_blocking(move || {
        Command::new("tar")
            .args(["-xzf", &tmp_str, "-C", &dir_str])
            .output()
    })
    .await;
    let _ = fs::remove_file(&tmp_path);
    match extract_out {
        Ok(Ok(o)) if o.status.success() => {
            let imported: Vec<String> = members
                .into_iter()
                .filter(|m| m != "migration-manifest.json")
                .collect();
            // ARC-01: sync imported registries into the state DB so this
            // panel serves the imported state, not its previous DB contents.
            // (tamper.json is not DB-backed yet; its file is already in place.)
            for name in &imported {
                if name == "tamper.json" {
                    continue;
                }
                let stem = name.trim_end_matches(".json");
                let path = cfg_dir.join(name);
                match fs::read(&path)
                    .map_err(|e| e.to_string())
                    .and_then(|b| crate::store::state_db::import_bytes(stem, &path, &b))
                {
                    Ok(()) => {}
                    Err(e) => {
                        return (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            Json(serde_json::json!({
                                "error": format!("imported files but failed to sync '{name}' into state store: {e}")
                            })),
                        )
                            .into_response();
                    }
                }
            }
            crate::features::observability::activity::record(
                "backup.migration",
                &format!(
                    "imported {} config file(s) from migration bundle",
                    imported.len()
                ),
                "ok",
            );
            (
                StatusCode::OK,
                Json(serde_json::json!({ "ok": true, "imported": imported })),
            )
                .into_response()
        }
        Ok(Ok(o)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": String::from_utf8_lossy(&o.stderr).trim() })),
        )
            .into_response(),
        _ => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "failed to extract migration bundle" })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_member_allowlist_blocks_traversal() {
        assert!(is_allowed_migration_member("sites.json"));
        assert!(is_allowed_migration_member("./deploys.json"));
        assert!(is_allowed_migration_member("migration-manifest.json"));
        assert!(!is_allowed_migration_member("../config.json"));
        assert!(!is_allowed_migration_member("sub/sites.json"));
        assert!(!is_allowed_migration_member("config.json"));
    }
}
