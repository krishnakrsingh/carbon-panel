use axum::{
    extract::Query,
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use std::process::Command;

#[derive(Deserialize)]
pub struct PkgQuery {
    pub q: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Serialize)]
pub struct PackageEntry {
    pub name: String,
    pub version: String,
    pub arch: String,
}

#[derive(Deserialize)]
pub struct PowerBody {
    pub action: String,
}

pub async fn list_updates() -> impl IntoResponse {
    let out = tokio::task::spawn_blocking(|| {
        Command::new("apt")
            .args(["list", "--upgradable"])
            .output()
    })
    .await;

    let Ok(Ok(o)) = out else {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": "apt failed" }))).into_response();
    };
    let mut updates = Vec::new();
    for line in String::from_utf8_lossy(&o.stdout).lines() {
        if line.starts_with("Listing...") || line.trim().is_empty() {
            continue;
        }
        updates.push(line.to_string());
    }
    (StatusCode::OK, Json(serde_json::json!({ "count": updates.len(), "updates": updates }))).into_response()
}

pub async fn list_installed(Query(q): Query<PkgQuery>) -> impl IntoResponse {
    let filter = q.q.unwrap_or_default().to_ascii_lowercase();
    let limit = q.limit.unwrap_or(120).min(400);

    let out = tokio::task::spawn_blocking(|| {
        Command::new("dpkg-query")
            .args(["-W", "-f=${Package}\t${Version}\t${Architecture}\n"])
            .output()
    })
    .await;

    let Ok(Ok(o)) = out else {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": "dpkg-query failed" }))).into_response();
    };

    let mut packages = Vec::new();
    for line in String::from_utf8_lossy(&o.stdout).lines() {
        let mut cols = line.split('\t');
        let name = cols.next().unwrap_or("").to_string();
        let version = cols.next().unwrap_or("").to_string();
        let arch = cols.next().unwrap_or("").to_string();
        if name.is_empty() { continue; }
        if !filter.is_empty() && !name.to_ascii_lowercase().contains(&filter) {
            continue;
        }
        packages.push(PackageEntry { name, version, arch });
    }
    let total = packages.len();
    packages.truncate(limit);
    (StatusCode::OK, Json(serde_json::json!({ "total": total, "packages": packages }))).into_response()
}

pub async fn refresh_updates() -> impl IntoResponse {
    let out = tokio::task::spawn_blocking(|| {
        Command::new("apt-get").args(["update"]).output()
    })
    .await;
    match out {
        Ok(Ok(o)) if o.status.success() => {
            crate::activity::record("packages", "refreshed apt index", "ok");
            (StatusCode::OK, Json(serde_json::json!({ "status": "ok", "output": String::from_utf8_lossy(&o.stdout).to_string() }))).into_response()
        }
        Ok(Ok(o)) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": String::from_utf8_lossy(&o.stderr).trim().to_string() }))).into_response(),
        _ => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": "apt-get update failed" }))).into_response(),
    }
}

pub async fn system_power(Json(body): Json<PowerBody>) -> impl IntoResponse {
    let action = body.action.as_str();
    if action != "reboot" && action != "poweroff" {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "unsupported power action" }))).into_response();
    }
    crate::activity::record("system", &format!("triggered {action}"), "ok");
    let act = action.to_string();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
        let _ = Command::new("systemctl").arg(&act).spawn();
    });
    (StatusCode::OK, Json(serde_json::json!({ "status": "scheduled", "action": action }))).into_response()
}
