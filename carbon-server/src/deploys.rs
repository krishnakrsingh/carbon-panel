use axum::{
    body::Bytes,
    extract::Path as AxumPath,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::{
    fs,
    path::Path,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

type HmacSha256 = Hmac<Sha256>;

const DEPLOY_BASE_DIR: &str = "/home/arduino/server-data/compose/deploys";

/// Path to the persisted deploy pipelines (`<config-dir>/deploys.json`).
fn deploys_path() -> std::path::PathBuf {
    crate::paths::config_file("deploys.json")
}

#[derive(Clone, Serialize, Deserialize)]
pub struct DeployPipeline {
    pub id: String,
    pub name: String,
    pub repo_url: String,
    pub branch: String,
    pub compose_file: String,
    pub webhook_secret: String,
    pub last_status: Option<String>,
    pub last_deploy_epoch: Option<u64>,
    pub last_log: Option<String>,
}

#[derive(Deserialize)]
pub struct CreateDeployRequest {
    pub name: String,
    pub repo_url: String,
    pub branch: Option<String>,
    pub compose_file: Option<String>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn verify_github_signature(secret: &str, payload: &[u8], header_sig: &str) -> bool {
    let Some(sig_hex) = header_sig.strip_prefix("sha256=") else {
        return false;
    };
    let Ok(mut mac) = HmacSha256::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(payload);
    let expected = hex::encode(mac.finalize().into_bytes());
    crate::auth::constant_time_eq(expected.as_bytes(), sig_hex.trim().as_bytes())
}

fn load_pipelines() -> Vec<DeployPipeline> {
    let path = deploys_path();
    if !path.exists() {
        return Vec::new();
    }
    fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_pipelines(list: &[DeployPipeline]) -> Result<(), String> {
    let path = deploys_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(list).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn run_pipeline(p: &mut DeployPipeline) {
    let dir = format!("{DEPLOY_BASE_DIR}/{}", p.id);
    let mut log = String::new();
    let ok = if !Path::new(&dir).join(".git").exists() {
        let _ = fs::create_dir_all(DEPLOY_BASE_DIR);
        let out = Command::new("git")
            .args(["clone", "--branch", &p.branch, "--single-branch", &p.repo_url, &dir])
            .output();
        match out {
            Ok(o) => {
                log.push_str(&String::from_utf8_lossy(&o.stdout));
                log.push_str(&String::from_utf8_lossy(&o.stderr));
                o.status.success()
            }
            Err(e) => {
                log.push_str(&format!("git clone failed: {e}\n"));
                false
            }
        }
    } else {
        let out = Command::new("git")
            .args(["-C", &dir, "pull", "--ff-only", "origin", &p.branch])
            .output();
        match out {
            Ok(o) => {
                log.push_str(&String::from_utf8_lossy(&o.stdout));
                log.push_str(&String::from_utf8_lossy(&o.stderr));
                o.status.success()
            }
            Err(e) => {
                log.push_str(&format!("git pull failed: {e}\n"));
                false
            }
        }
    };

    let deploy_ok = if ok {
        let compose = Path::new(&dir).join(&p.compose_file);
        let out = Command::new("docker")
            .args(["compose", "-f", &compose.to_string_lossy(), "up", "-d", "--build"])
            .output();
        match out {
            Ok(o) => {
                log.push_str("\n--- docker compose ---\n");
                log.push_str(&String::from_utf8_lossy(&o.stdout));
                log.push_str(&String::from_utf8_lossy(&o.stderr));
                o.status.success()
            }
            Err(e) => {
                log.push_str(&format!("docker compose failed: {e}\n"));
                false
            }
        }
    } else {
        false
    };

    if log.len() > 16384 {
        log.truncate(16384);
    }
    p.last_deploy_epoch = Some(now_secs());
    p.last_status = Some(if deploy_ok { "success".to_string() } else { "failed".to_string() });
    p.last_log = Some(log);
}

pub async fn list_deploys() -> Json<Vec<DeployPipeline>> {
    Json(load_pipelines())
}

pub async fn create_deploy(Json(req): Json<CreateDeployRequest>) -> impl IntoResponse {
    let name = req.name.trim().to_string();
    let repo_url = req.repo_url.trim().to_string();
    if name.is_empty() || (!repo_url.starts_with("https://") && !repo_url.starts_with("git@")) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "valid name and https:// or git@ repo URL required" })),
        )
            .into_response();
    }
    let mut list = load_pipelines();
    let p = DeployPipeline {
        id: crate::auth::random_hex(6),
        name,
        repo_url,
        branch: req.branch.unwrap_or_else(|| "main".to_string()).trim().to_string(),
        compose_file: req.compose_file.unwrap_or_else(|| "compose.yml".to_string()).trim().to_string(),
        webhook_secret: crate::auth::random_hex(20),
        last_status: None,
        last_deploy_epoch: None,
        last_log: None,
    };
    list.push(p.clone());
    match save_pipelines(&list) {
        Ok(_) => (StatusCode::OK, Json(serde_json::json!(p))).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e }))).into_response(),
    }
}

pub async fn delete_deploy(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut list = load_pipelines();
    let before = list.len();
    list.retain(|p| p.id != id);
    if list.len() == before {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "pipeline not found" }))).into_response();
    }
    let _ = save_pipelines(&list);
    (StatusCode::OK, Json(serde_json::json!({ "status": "deleted" }))).into_response()
}

pub async fn trigger_deploy(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let res = tokio::task::spawn_blocking(move || {
        let mut list = load_pipelines();
        let pos = list.iter().position(|p| p.id == id)?;
        run_pipeline(&mut list[pos]);
        let updated = list[pos].clone();
        let _ = save_pipelines(&list);
        Some(updated)
    })
    .await;
    match res {
        Ok(Some(p)) => (StatusCode::OK, Json(serde_json::json!(p))).into_response(),
        _ => (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "pipeline not found" }))).into_response(),
    }
}

pub async fn webhook_deploy(
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> impl IntoResponse {
    let list = load_pipelines();
    let Some(target) = list.iter().find(|p| p.id == id) else {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "pipeline not found" }))).into_response();
    };
    let sig = headers
        .get("x-hub-signature-256")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !verify_github_signature(&target.webhook_secret, &body, sig) {
        return (StatusCode::UNAUTHORIZED, Json(serde_json::json!({ "error": "invalid webhook signature" }))).into_response();
    }
    let id_clone = id.clone();
    tokio::task::spawn_blocking(move || {
        let mut all = load_pipelines();
        if let Some(pos) = all.iter().position(|p| p.id == id_clone) {
            run_pipeline(&mut all[pos]);
            let _ = save_pipelines(&all);
        }
    });
    (StatusCode::ACCEPTED, Json(serde_json::json!({ "status": "deploying", "id": id }))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_github_hmac_verification() {
        let secret = "mysecret";
        let payload = b"{\"ref\":\"refs/heads/main\"}";
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(payload);
        let sig = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
        assert!(verify_github_signature(secret, payload, &sig));
        assert!(!verify_github_signature(secret, payload, "sha256=deadbeef"));
        assert!(!verify_github_signature("wrong", payload, &sig));
    }
}
