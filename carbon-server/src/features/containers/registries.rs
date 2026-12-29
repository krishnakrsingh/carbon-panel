//! Private registry credentials registry: add/list/delete (servers + usernames; secrets stay write-only).

use crate::core::exec::run_bounded;
use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub struct RegistryEntry {
    pub id: String,
    pub name: String,
    pub server: String,
    pub username: String,
}

#[derive(Deserialize)]
pub struct AddRegistryRequest {
    pub name: String,
    pub server: String,
    pub username: String,
    pub password: String,
}

fn registries_path() -> std::path::PathBuf {
    crate::platform::paths::config_file("registries.json")
}

fn load_registries() -> Vec<RegistryEntry> {
    crate::store::state_db::load("registries", &registries_path()).unwrap_or_default()
}

fn save_registries(list: &[RegistryEntry]) -> Result<(), String> {
    crate::store::state_db::save("registries", &registries_path(), &list.to_vec())
}

pub fn valid_registry_server(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty()
        && !t.starts_with('-')
        && !t.contains("://")
        && !t.chars().any(char::is_whitespace)
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '-' | '_'))
}

pub async fn list_registries() -> Json<Vec<RegistryEntry>> {
    Json(load_registries())
}

/// Logs into a private container registry using `--password-stdin` (zero secrets
/// on argv) and persists metadata in `0600` `registries.json` (`DKR-08`).
pub async fn add_registry(Json(req): Json<AddRegistryRequest>) -> impl IntoResponse {
    let server = req.server.trim().to_string();
    let username = req.username.trim().to_string();
    let name = req.name.trim().to_string();
    if name.is_empty()
        || !valid_registry_server(&server)
        || username.is_empty()
        || req.password.is_empty()
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "name, valid registry host (no scheme), username, and password are required" })),
        )
            .into_response();
    }
    let srv_clone = server.clone();
    let usr_clone = username.clone();
    let pw = req.password;
    let login_res = tokio::task::spawn_blocking(move || {
        use std::io::Write;
        let mut child = std::process::Command::new("docker")
            .args([
                "login",
                "--username",
                &usr_clone,
                "--password-stdin",
                &srv_clone,
            ])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(pw.as_bytes());
        }
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    if let Err(e) = login_res {
        return (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": format!("docker login failed: {e}") })),
        )
            .into_response();
    }
    let mut list = load_registries();
    let id = format!(
        "reg-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    );
    let entry = RegistryEntry {
        id,
        name,
        server: server.clone(),
        username,
    };
    list.retain(|r| r.server != server);
    list.push(entry.clone());
    if let Err(e) = save_registries(&list) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    crate::features::observability::activity::record(
        "docker.registry",
        &format!("logged into {server}"),
        "ok",
    );
    (StatusCode::CREATED, Json(serde_json::json!(entry))).into_response()
}

pub async fn delete_registry(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut list = load_registries();
    let Some(pos) = list.iter().position(|r| r.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "registry not found" })),
        )
            .into_response();
    };
    let removed = list.remove(pos);
    let _ = run_bounded(
        "docker",
        &["logout".to_string(), removed.server.clone()],
        15,
    )
    .await;
    let _ = save_registries(&list);
    (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response()
}
