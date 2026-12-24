//! Whole-host migration bundle export/preview (`BACK-06`):
//! exports Carbon configuration files (sites, deploys, crons, backup policies,
//! WAF, monitors, tamper watches) into a checksummed tar.gz archive.

use axum::{http::StatusCode, response::IntoResponse, Json};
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
    let cfg_dir = crate::paths::config_dir();
    let backup_dir = crate::paths::backup_dir();
    let _ = fs::create_dir_all(&backup_dir);

    let mut members = Vec::new();
    let mut present_files = Vec::new();
    for name in MIGRATION_FILES {
        let p = cfg_dir.join(name);
        if let Ok(bytes) = fs::read(&p) {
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
    let manifest_path = cfg_dir.join("migration-manifest.json");
    let manifest = serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "created_epoch": ts,
        "members": members,
    });
    if let Err(e) = crate::paths::atomic_write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest).unwrap_or_default(),
    ) {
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
    let dir_str = cfg_dir.to_string_lossy().to_string();
    let res = tokio::task::spawn_blocking(move || {
        let mut cmd = Command::new("tar");
        cmd.args(["-czf", &out_str, "-C", &dir_str]);
        for f in &present_files {
            cmd.arg(f);
        }
        cmd.output()
    })
    .await;
    let _ = fs::remove_file(&manifest_path);

    match res {
        Ok(Ok(o)) if o.status.success() => {
            let size = fs::metadata(&archive_path).map(|m| m.len()).unwrap_or(0);
            crate::activity::record(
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
