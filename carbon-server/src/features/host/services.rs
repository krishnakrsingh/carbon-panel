use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::Serialize;
use std::process::Command;

const CANDIDATE_SERVICES: &[&str] = &[
    "carbon",
    "docker",
    "containerd",
    "cloudflared",
    "NetworkManager",
    "avahi-daemon",
    "unoq-firewall",
    "ssh",
    "cron",
    "nginx",
    "caddy",
];

#[derive(Serialize)]
pub struct ServiceStatus {
    pub name: &'static str,
    pub active: String,
    pub enabled: String,
}

fn systemctl_prop(cmd: &str, name: &str) -> String {
    Command::new("systemctl")
        .args([cmd, name])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "not-found".to_string())
}

pub async fn list_services() -> Json<Vec<ServiceStatus>> {
    let statuses = CANDIDATE_SERVICES
        .iter()
        .filter_map(|&name| {
            let enabled = systemctl_prop("is-enabled", name);
            if enabled == "not-found" || enabled.contains("Failed") {
                return None;
            }
            Some(ServiceStatus {
                name,
                active: systemctl_prop("is-active", name),
                enabled,
            })
        })
        .collect();
    Json(statuses)
}

pub async fn service_action(
    AxumPath((name, action)): AxumPath<(String, String)>,
) -> impl IntoResponse {
    if !CANDIDATE_SERVICES.contains(&name.as_str()) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "service not in allowlist" })),
        )
            .into_response();
    }
    if !["start", "stop", "restart"].contains(&action.as_str()) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "unsupported action" })),
        )
            .into_response();
    }
    match Command::new("systemctl").args([&action, &name]).output() {
        Ok(o) if o.status.success() => {
            crate::features::observability::activity::record("service", &format!("{action} {name}"), "ok");
            (StatusCode::OK, Json(serde_json::json!({ "status": "ok", "service": name, "action": action }))).into_response()
        }
        Ok(o) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": String::from_utf8_lossy(&o.stderr).trim().to_string() }))).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}
