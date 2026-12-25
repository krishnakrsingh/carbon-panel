//! Cloud backup destinations via `rclone` (`BACK-03`: S3, Cloudflare R2,
//! Backblaze B2, Google Drive, OneDrive, WebDAV, SFTP, Dropbox, MinIO) and
//! optional AES-256 backup encryption (`BACK-05`) with secrets strictly off argv.

use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Clone, Serialize, Deserialize)]
pub struct CloudDestination {
    pub id: String,
    pub name: String,
    pub provider: String, // s3 | r2 | b2 | webdav | sftp | drive | dropbox | onedrive
    pub bucket_or_path: String,
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub encrypted: bool,
}

fn dests_path() -> PathBuf {
    crate::paths::config_file("cloud-destinations.json")
}

fn rclone_conf_path() -> PathBuf {
    crate::paths::config_file("rclone.conf")
}

pub fn valid_remote_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

fn sanitize_ini_value(v: &str) -> String {
    v.chars()
        .filter(|c| !matches!(c, '\n' | '\r' | '\0'))
        .collect()
}

/// Pure INI section renderer for `rclone.conf`.
pub fn render_rclone_section(
    name: &str,
    provider: &str,
    opts: &BTreeMap<String, String>,
) -> String {
    let mut out = format!("[{name}]\n");
    let rclone_type = match provider {
        "r2" | "s3" | "minio" => "s3",
        other => other,
    };
    out.push_str(&format!("type = {rclone_type}\n"));
    for (k, v) in opts {
        let key_ok = !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if key_ok {
            out.push_str(&format!("{k} = {}\n", sanitize_ini_value(v)));
        }
    }
    out.push('\n');
    out
}

fn load_dests() -> Vec<CloudDestination> {
    fs::read_to_string(dests_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_dests(list: &[CloudDestination]) -> Result<(), String> {
    let path = dests_path();
    crate::paths::with_file_lock(&path, || {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        crate::paths::atomic_write(
            &path,
            serde_json::to_string_pretty(list).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())
    })
}

fn rclone_installed() -> bool {
    Command::new("rclone")
        .arg("version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Encrypt a local file using OpenSSL AES-256-CBC + PBKDF2 with passphrase
/// passed via environment variable (`CARBON_BACKUP_KEY`) — never on argv.
pub fn encrypt_file_openssl(src: &Path, dst: &Path, passphrase: &str) -> Result<(), String> {
    let out = Command::new("openssl")
        .args([
            "enc",
            "-aes-256-cbc",
            "-salt",
            "-pbkdf2",
            "-in",
            src.to_string_lossy().as_ref(),
            "-out",
            dst.to_string_lossy().as_ref(),
            "-pass",
            "env:CARBON_BACKUP_KEY",
        ])
        .env("CARBON_BACKUP_KEY", passphrase)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(())
}

pub async fn list_destinations() -> impl IntoResponse {
    Json(serde_json::json!({
        "rclone_installed": rclone_installed(),
        "destinations": load_dests(),
    }))
}

#[derive(Deserialize)]
pub struct AddDestinationBody {
    pub name: String,
    pub provider: String,
    pub bucket_or_path: String,
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub access_key: String,
    #[serde(default)]
    pub secret_key: String,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub encrypted: bool,
}

pub async fn add_destination(Json(body): Json<AddDestinationBody>) -> impl IntoResponse {
    let name = body.name.trim().to_string();
    let provider = body.provider.trim().to_ascii_lowercase();
    if !valid_remote_name(&name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid remote name (alphanumeric, -, _)" })),
        )
            .into_response();
    }
    let mut opts = BTreeMap::new();
    match provider.as_str() {
        "s3" | "r2" | "minio" => {
            opts.insert("provider".into(), if provider == "r2" { "Cloudflare" } else if provider == "minio" { "Minio" } else { "AWS" }.into());
            if !body.endpoint.trim().is_empty() {
                opts.insert("endpoint".into(), body.endpoint.trim().to_string());
            }
            if !body.access_key.trim().is_empty() {
                opts.insert("access_key_id".into(), body.access_key.trim().to_string());
            }
            if !body.secret_key.trim().is_empty() {
                opts.insert("secret_access_key".into(), body.secret_key.trim().to_string());
            }
            opts.insert(
                "region".into(),
                if body.region.trim().is_empty() {
                    if provider == "r2" { "auto" } else { "us-east-1" }.into()
                } else {
                    body.region.trim().to_string()
                },
            );
        }
        "webdav" => {
            if !body.endpoint.trim().is_empty() {
                opts.insert("url".into(), body.endpoint.trim().to_string());
            }
            if !body.access_key.trim().is_empty() {
                opts.insert("user".into(), body.access_key.trim().to_string());
            }
            if !body.secret_key.trim().is_empty() {
                opts.insert("pass".into(), body.secret_key.trim().to_string());
            }
        }
        "b2" => {
            if !body.access_key.trim().is_empty() {
                opts.insert("account".into(), body.access_key.trim().to_string());
            }
            if !body.secret_key.trim().is_empty() {
                opts.insert("key".into(), body.secret_key.trim().to_string());
            }
        }
        "sftp" | "ftp" => {
            if !body.endpoint.trim().is_empty() {
                opts.insert("host".into(), body.endpoint.trim().to_string());
            }
            if !body.access_key.trim().is_empty() {
                opts.insert("user".into(), body.access_key.trim().to_string());
            }
            if !body.secret_key.trim().is_empty() {
                opts.insert("pass".into(), body.secret_key.trim().to_string());
            }
        }
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "unsupported provider (use s3, r2, minio, b2, webdav, sftp, ftp)" })),
            )
                .into_response()
        }
    }

    let conf_path = rclone_conf_path();
    let mut existing = fs::read_to_string(&conf_path).unwrap_or_default();
    existing.push_str(&render_rclone_section(&name, &provider, &opts));
    if let Err(e) = crate::paths::atomic_write(&conf_path, existing) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&conf_path, fs::Permissions::from_mode(0o600));
    }
    let dest = CloudDestination {
        id: name.clone(),
        name: name.clone(),
        provider,
        bucket_or_path: body.bucket_or_path.trim().to_string(),
        endpoint: body.endpoint.trim().to_string(),
        encrypted: body.encrypted,
    };
    let mut list = load_dests();
    list.retain(|d| d.id != name);
    list.push(dest.clone());
    let _ = save_dests(&list);
    crate::activity::record(
        "backup.cloud",
        &format!("added cloud destination {name}"),
        "ok",
    );
    Json(serde_json::json!({ "status": "added", "destination": dest })).into_response()
}

pub async fn delete_destination(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut list = load_dests();
    list.retain(|d| d.id != id);
    let _ = save_dests(&list);
    Json(serde_json::json!({ "status": "deleted" })).into_response()
}

pub async fn encrypt_backup(
    AxumPath(name): AxumPath<String>,
    Json(body): Json<EncryptBackupBody>,
) -> impl IntoResponse {
    if !crate::backups::is_valid_backup_name(&name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid backup name" })),
        )
            .into_response();
    }
    let pass = body.passphrase.trim();
    if pass.len() < 8 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "passphrase must be at least 8 characters" })),
        )
            .into_response();
    }
    let src = crate::paths::backup_dir().join(&name);
    if !src.exists() {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "backup not found" })),
        )
            .into_response();
    }
    let out_name = format!("{name}.enc");
    let dst = crate::paths::backup_dir().join(&out_name);
    match encrypt_file_openssl(&src, &dst, pass) {
        Ok(()) => {
            crate::activity::record(
                "backup.encrypt",
                &format!("encrypted {name} -> {out_name}"),
                "ok",
            );
            Json(serde_json::json!({ "status": "encrypted", "name": out_name })).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct EncryptBackupBody {
    pub passphrase: String,
}

pub async fn test_destination(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    if !rclone_installed() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "rclone is not installed on this host (install with: apt install -y rclone)" })),
        )
            .into_response();
    }
    let Some(dest) = load_dests().into_iter().find(|d| d.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "destination not found" })),
        )
            .into_response();
    };
    let remote_target = format!("{}:{}", dest.name, dest.bucket_or_path);
    let conf = rclone_conf_path();
    let res = tokio::task::spawn_blocking(move || {
        Command::new("rclone")
            .args([
                "--config",
                conf.to_string_lossy().as_ref(),
                "lsd",
                &remote_target,
            ])
            .output()
    })
    .await;
    match res {
        Ok(Ok(o)) if o.status.success() => {
            Json(serde_json::json!({ "ok": true, "message": "connection verified" })).into_response()
        }
        Ok(Ok(o)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": String::from_utf8_lossy(&o.stderr).trim() })),
        )
            .into_response(),
        _ => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": "rclone execution failed" })),
        )
            .into_response(),
    }
}

/// Lists files in a configured rclone cloud destination (`BKP-05`).
pub async fn list_remote_files(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    if !rclone_installed() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "rclone is not installed on this host" })),
        )
            .into_response();
    }
    let Some(dest) = load_dests().into_iter().find(|d| d.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "destination not found" })),
        )
            .into_response();
    };
    let remote_target = format!("{}:{}", dest.name, dest.bucket_or_path);
    let conf = rclone_conf_path();
    let res = tokio::task::spawn_blocking(move || {
        Command::new("rclone")
            .args([
                "--config",
                conf.to_string_lossy().as_ref(),
                "lsjson",
                "--files-only",
                &remote_target,
            ])
            .output()
    })
    .await;
    match res {
        Ok(Ok(o)) if o.status.success() => {
            let parsed: serde_json::Value =
                serde_json::from_slice(&o.stdout).unwrap_or_else(|_| serde_json::json!([]));
            Json(serde_json::json!({ "files": parsed })).into_response()
        }
        Ok(Ok(o)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": String::from_utf8_lossy(&o.stderr).trim() })),
        )
            .into_response(),
        _ => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "rclone listing failed" })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct DownloadRemoteBody {
    pub file: String,
}

/// Downloads a chosen remote snapshot into the local backup directory (`BKP-05`).
pub async fn download_remote_file(
    AxumPath(id): AxumPath<String>,
    Json(body): Json<DownloadRemoteBody>,
) -> impl IntoResponse {
    if !rclone_installed() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "rclone is not installed on this host" })),
        )
            .into_response();
    }
    let file = body.file.trim();
    if file.is_empty() || file.contains('/') || file.contains('\\') || file.contains("..") {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid remote filename" })),
        )
            .into_response();
    }
    let Some(dest) = load_dests().into_iter().find(|d| d.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "destination not found" })),
        )
            .into_response();
    };
    let remote_file = format!(
        "{}:{}/{}",
        dest.name,
        dest.bucket_or_path.trim_end_matches('/'),
        file
    );
    let local_dst = crate::paths::backup_dir().join(file);
    let _ = fs::create_dir_all(crate::paths::backup_dir());
    let conf = rclone_conf_path();
    let dst_str = local_dst.to_string_lossy().to_string();
    let res = tokio::task::spawn_blocking(move || {
        Command::new("rclone")
            .args([
                "--config",
                conf.to_string_lossy().as_ref(),
                "copyto",
                &remote_file,
                &dst_str,
            ])
            .output()
    })
    .await;
    match res {
        Ok(Ok(o)) if o.status.success() => {
            crate::activity::record(
                "backup.cloud",
                &format!("downloaded {file} from {}", dest.name),
                "ok",
            );
            Json(serde_json::json!({ "ok": true, "name": file })).into_response()
        }
        Ok(Ok(o)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": String::from_utf8_lossy(&o.stderr).trim() })),
        )
            .into_response(),
        _ => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "rclone download failed" })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rclone_section_sanitizes_newlines() {
        let mut opts = BTreeMap::new();
        opts.insert("endpoint".into(), "https://s3.example.com\n[evil]".into());
        opts.insert("bad key".into(), "x".into());
        let s = render_rclone_section("r2-main", "r2", &opts);
        assert!(s.contains("[r2-main]"));
        assert!(s.contains("type = s3"));
        assert!(!s.contains("bad key"));
        assert!(!s.contains("\n[evil]"));
    }
}
