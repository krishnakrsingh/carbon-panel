//! Optional single-operator multi-host switcher (`HOST-01`..`HOST-03`).
//! Stores remote Carbon Panel instances (URL + scoped bearer token, `0600`)
//! so one operator can check uptime/load across their own VPSes/boards.

use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Serialize, Deserialize)]
pub struct RemoteHost {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

fn hosts_path() -> PathBuf {
    crate::paths::config_file("hosts.json")
}

fn load_hosts() -> Vec<RemoteHost> {
    fs::read_to_string(hosts_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_hosts(list: &[RemoteHost]) -> Result<(), String> {
    let path = hosts_path();
    crate::paths::with_file_lock(&path, || {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        crate::paths::atomic_write(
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

pub fn valid_host_url(url: &str) -> bool {
    let u = url.trim();
    (u.starts_with("https://") || u.starts_with("http://"))
        && !u.contains(char::is_whitespace)
        && u.len() <= 256
}

pub async fn list_hosts() -> impl IntoResponse {
    let hosts: Vec<serde_json::Value> = load_hosts()
        .into_iter()
        .map(|h| {
            serde_json::json!({
                "id": h.id,
                "name": h.name,
                "url": h.url,
                "has_token": !h.token.is_empty(),
                "tags": h.tags,
            })
        })
        .collect();
    Json(serde_json::json!({ "hosts": hosts }))
}

#[derive(Deserialize)]
pub struct AddHostBody {
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

pub async fn add_host(Json(body): Json<AddHostBody>) -> impl IntoResponse {
    if body.name.trim().is_empty() || !valid_host_url(&body.url) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "valid name and http(s):// URL required" })),
        )
            .into_response();
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let id = format!("host-{}", ts % 1_000_000);
    let h = RemoteHost {
        id: id.clone(),
        name: body.name.trim().to_string(),
        url: body.url.trim().trim_end_matches('/').to_string(),
        token: body.token.trim().to_string(),
        tags: body.tags,
    };
    let mut list = load_hosts();
    list.push(h);
    let _ = save_hosts(&list);
    Json(serde_json::json!({ "status": "added", "id": id })).into_response()
}

pub async fn delete_host(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut list = load_hosts();
    list.retain(|h| h.id != id);
    let _ = save_hosts(&list);
    Json(serde_json::json!({ "status": "deleted" })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_url_validation() {
        assert!(valid_host_url("https://vps2.example.com"));
        assert!(valid_host_url("http://100.64.0.2:18080"));
        assert!(!valid_host_url("ftp://evil"));
        assert!(!valid_host_url("https://bad host/x"));
    }
}
