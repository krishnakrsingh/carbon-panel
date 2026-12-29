//! Container lifecycle handlers: list/inspect/create/action/stats/logs (incl. WS streaming), resource updates, update checks, image upgrade.

use super::log_rotation::log_rotation_args;
use super::validate::{valid_port_mapping, valid_restart_policy, valid_volume_mount};

pub use super::validate::UpdateResourcesRequest;
use crate::core::exec::run_bounded;
use crate::platform::docker_client::docker_http;
use crate::platform::docker_client::redact_env;
use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct CreateContainerRequest {
    pub name: String,
    pub image: String,
    pub ports: Option<Vec<String>>,
    pub env: Option<Vec<String>>,
    pub volumes: Option<Vec<String>>,
    pub restart: Option<String>,
}

pub use crate::features::catalog::templates::list_templates;

pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == ':' || c == '.')
}

pub async fn list_containers() -> impl IntoResponse {
    match docker_http("GET", "/containers/json?all=1").await {
        Ok((code, body)) => {
            let parsed: serde_json::Value =
                serde_json::from_str(&body).unwrap_or_else(|_| serde_json::json!({ "raw": body }));
            (
                StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
                Json(parsed),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn container_stats(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    if !valid_id(&id) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid container id" })),
        )
            .into_response();
    }
    match docker_http("GET", &format!("/containers/{id}/stats?stream=false")).await {
        Ok((code, body)) if (200..300).contains(&code) => {
            let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
            let cpu_delta = v
                .pointer("/cpu_stats/cpu_usage/total_usage")
                .and_then(|x| x.as_f64())
                .unwrap_or(0.0)
                - v.pointer("/precpu_stats/cpu_usage/total_usage")
                    .and_then(|x| x.as_f64())
                    .unwrap_or(0.0);
            let sys_delta = v
                .pointer("/cpu_stats/system_cpu_usage")
                .and_then(|x| x.as_f64())
                .unwrap_or(0.0)
                - v.pointer("/precpu_stats/system_cpu_usage")
                    .and_then(|x| x.as_f64())
                    .unwrap_or(0.0);
            let cpus = v
                .pointer("/cpu_stats/online_cpus")
                .and_then(|x| x.as_f64())
                .unwrap_or(1.0);
            let cpu_percent = if sys_delta > 0.0 && cpu_delta > 0.0 {
                (cpu_delta / sys_delta) * cpus * 100.0
            } else {
                0.0
            };
            let mem_usage = v
                .pointer("/memory_stats/usage")
                .and_then(|x| x.as_u64())
                .unwrap_or(0);
            let mem_limit = v
                .pointer("/memory_stats/limit")
                .and_then(|x| x.as_u64())
                .unwrap_or(0);
            (
                StatusCode::OK,
                Json(serde_json::json!({
                    "cpu_percent": (cpu_percent * 100.0).round() / 100.0,
                    "mem_usage_bytes": mem_usage,
                    "mem_limit_bytes": mem_limit,
                    "networks": v.get("networks").cloned().unwrap_or_else(|| serde_json::json!({})),
                    "pids": v.pointer("/pids_stats/current").and_then(|x| x.as_u64()).unwrap_or(0),
                })),
            )
                .into_response()
        }
        Ok((code, body)) => (
            StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            Json(serde_json::json!({ "error": body })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn create_container(Json(req): Json<CreateContainerRequest>) -> impl IntoResponse {
    let name = req.name.trim().to_string();
    let image = req.image.trim().to_string();
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid container name" })),
        )
            .into_response();
    }
    if image.is_empty() || image.contains(' ') || image.starts_with('-') {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid image" })),
        )
            .into_response();
    }
    let restart = req.restart.unwrap_or_else(|| "unless-stopped".to_string());
    if !valid_restart_policy(&restart) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid restart policy (no|always|unless-stopped|on-failure)" })),
        )
            .into_response();
    }
    for v in req.volumes.iter().flatten() {
        let vv = v.trim();
        if !vv.is_empty() && !valid_volume_mount(vv) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": format!("volume mount '{vv}' targets a protected host path") })),
            )
                .into_response();
        }
    }
    let mut args = vec![
        "run".to_string(),
        "-d".to_string(),
        "--name".to_string(),
        name.clone(),
        "--restart".to_string(),
        restart,
    ];
    // DKR-12: apply the stored log-rotation policy to every panel-created
    // container so unbounded JSON logs can't fill the disk.
    args.extend(log_rotation_args());
    for p in req.ports.unwrap_or_default() {
        let pt = p.trim();
        if pt.is_empty() {
            continue;
        }
        if !valid_port_mapping(pt) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": format!("invalid port mapping '{pt}' (expected [ip:]host:container[/tcp|udp])") })),
            )
                .into_response();
        }
        args.push("-p".to_string());
        args.push(pt.to_string());
    }
    for e in req.env.unwrap_or_default() {
        let ev = e.trim();
        if !ev.is_empty() && ev.contains('=') {
            args.push("-e".to_string());
            args.push(ev.to_string());
        }
    }
    for v in req.volumes.unwrap_or_default() {
        let vv = v.trim();
        if !vv.is_empty() {
            args.push("-v".to_string());
            args.push(vv.to_string());
        }
    }
    args.push(image.clone());
    match run_bounded("docker", &args, 120).await {
        Ok((true, stdout, _)) => {
            crate::features::observability::activity::record(
                "container",
                &format!("created {name} ({image})"),
                "ok",
            );
            (
                StatusCode::OK,
                Json(serde_json::json!({ "status": "created", "id": stdout.trim().to_string() })),
            )
                .into_response()
        }
        Ok((false, _, stderr)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": stderr.trim().to_string() })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn container_action(
    AxumPath((id, action)): AxumPath<(String, String)>,
) -> impl IntoResponse {
    if !["start", "stop", "restart", "remove"].contains(&action.as_str()) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "unsupported action" })),
        )
            .into_response();
    }
    if !valid_id(&id) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid container id" })),
        )
            .into_response();
    }
    let (method, path) = if action == "remove" {
        ("DELETE", format!("/containers/{id}?force=1"))
    } else {
        ("POST", format!("/containers/{id}/{action}"))
    };
    match docker_http(method, &path).await {
        Ok((code, body)) if (200..400).contains(&code) => {
            crate::features::observability::activity::record(
                "container",
                &format!("{action} {id}"),
                "ok",
            );
            (
                StatusCode::OK,
                Json(
                    serde_json::json!({ "status": "ok", "id": id, "action": action, "body": body }),
                ),
            )
                .into_response()
        }
        Ok((code, body)) => (
            StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            Json(serde_json::json!({ "error": body })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn inspect_container(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    if !valid_id(&id) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid container id" })),
        )
            .into_response();
    }
    match docker_http("GET", &format!("/containers/{id}/json")).await {
        Ok((code, body)) if (200..300).contains(&code) => {
            let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
            let clean = serde_json::json!({
                "id": v.get("Id").and_then(|x| x.as_str()).unwrap_or(&id),
                "name": v.get("Name").and_then(|x| x.as_str()).unwrap_or("").trim_start_matches('/'),
                "created": v.get("Created").and_then(|x| x.as_str()).unwrap_or(""),
                "image": v.pointer("/Config/Image").and_then(|x| x.as_str()).unwrap_or(""),
                "state": v.pointer("/State/Status").and_then(|x| x.as_str()).unwrap_or(""),
                "started_at": v.pointer("/State/StartedAt").and_then(|x| x.as_str()).unwrap_or(""),
                "restart_policy": v.pointer("/HostConfig/RestartPolicy/Name").and_then(|x| x.as_str()).unwrap_or("no"),
                "env": redact_env(v.pointer("/Config/Env").and_then(|x| x.as_array()).map(|a| a.as_slice()).unwrap_or(&[])),
                "mounts": v.get("Mounts").cloned().unwrap_or_else(|| serde_json::json!([])),
                "ports": v.pointer("/NetworkSettings/Ports").cloned().unwrap_or_else(|| serde_json::json!({})),
                "networks": v.pointer("/NetworkSettings/Networks").cloned().unwrap_or_else(|| serde_json::json!({})),
                "cmd": v.pointer("/Config/Cmd").cloned().unwrap_or_else(|| serde_json::json!([])),
            });
            (StatusCode::OK, Json(clean)).into_response()
        }
        Ok((code, body)) => (
            StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            Json(serde_json::json!({ "error": body })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// Live-updates CPU cap, memory limit, and restart policy without recreating (`DKR-06`).
pub async fn update_container_resources(
    AxumPath(id): AxumPath<String>,
    Json(req): Json<UpdateResourcesRequest>,
) -> impl IntoResponse {
    if !valid_id(&id) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid container id" })),
        )
            .into_response();
    }
    let mut args = vec!["update".to_string()];
    if let Some(cpus) = req.cpus {
        if cpus <= 0.0 || cpus > 256.0 {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "cpus must be between 0.01 and 256" })),
            )
                .into_response();
        }
        args.push("--cpus".to_string());
        args.push(format!("{cpus:.2}"));
    }
    if let Some(mem_mb) = req.memory_mb {
        if mem_mb < 16 {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "memory_mb must be at least 16 MB" })),
            )
                .into_response();
        }
        args.push("--memory".to_string());
        args.push(format!("{mem_mb}m"));
        args.push("--memory-swap".to_string());
        args.push(format!("{}m", mem_mb * 2));
    }
    if let Some(ref restart) = req.restart {
        let r = restart.trim();
        if !r.is_empty() {
            if !valid_restart_policy(r) {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "invalid restart policy" })),
                )
                    .into_response();
            }
            args.push("--restart".to_string());
            args.push(r.to_string());
        }
    }
    if args.len() == 1 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "provide at least one of cpus, memory_mb, or restart" })),
        )
            .into_response();
    }
    args.push(id.clone());
    match run_bounded("docker", &args, 30).await {
        Ok((true, _, _)) => {
            crate::features::observability::activity::record(
                "container",
                &format!("updated limits on {id}"),
                "ok",
            );
            (
                StatusCode::OK,
                Json(serde_json::json!({ "ok": true, "id": id })),
            )
                .into_response()
        }
        Ok((false, _, stderr)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": stderr.trim().to_string() })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

/// Checks each container's image against the remote registry digest (`DKR-03`).
pub async fn check_container_updates() -> impl IntoResponse {
    let raw = match docker_http("GET", "/containers/json?all=1").await {
        Ok((200, body)) => body,
        Ok((_, body)) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({ "error": body })),
            )
                .into_response()
        }
        Err(e) => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({ "error": e, "updates": [] })),
            )
                .into_response()
        }
    };
    let containers: Vec<serde_json::Value> = serde_json::from_str(&raw).unwrap_or_default();
    let mut updates = Vec::new();
    for ct in containers {
        let id = ct
            .get("Id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .chars()
            .take(12)
            .collect::<String>();
        let name = ct
            .get("Names")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim_start_matches('/')
            .to_string();
        let image = ct
            .get("Image")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if id.is_empty() || image.is_empty() || image.starts_with("sha256:") {
            continue;
        }
        let local_digest = run_bounded(
            "docker",
            &[
                "image".to_string(),
                "inspect".to_string(),
                image.clone(),
                "--format".to_string(),
                "{{range .RepoDigests}}{{.}}\n{{end}}".to_string(),
            ],
            15,
        )
        .await
        .ok()
        .filter(|(ok, _, _)| *ok)
        .and_then(|(_, out, _)| {
            out.lines()
                .find_map(|l| l.split_once('@').map(|(_, d)| d.trim().to_string()))
        });

        let remote_digest = run_bounded(
            "docker",
            &[
                "manifest".to_string(),
                "inspect".to_string(),
                "-v".to_string(),
                image.clone(),
            ],
            20,
        )
        .await
        .ok()
        .filter(|(ok, _, _)| *ok)
        .and_then(|(_, out, _)| {
            out.lines()
                .find_map(|l| l.split("\"digest\":").nth(1))
                .and_then(|rest| {
                    rest.trim()
                        .trim_matches(|c| c == '"' || c == ',')
                        .split('"')
                        .next()
                        .map(|s| s.to_string())
                })
        });

        let update_available = match (&local_digest, &remote_digest) {
            (Some(l), Some(r)) => !l.is_empty() && !r.is_empty() && l != r,
            _ => false,
        };
        updates.push(serde_json::json!({
            "id": id,
            "name": name,
            "image": image,
            "local_digest": local_digest,
            "remote_digest": remote_digest,
            "update_available": update_available,
        }));
    }
    Json(serde_json::json!({ "updates": updates })).into_response()
}

/// Pulls the latest image and recreates a Compose-managed container (`DKR-03`).
pub async fn upgrade_container_image(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    if !valid_id(&id) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid container id" })),
        )
            .into_response();
    }
    let inspect_raw = match docker_http("GET", &format!("/containers/{id}/json")).await {
        Ok((200, body)) => body,
        Ok((code, body)) => {
            return (
                StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_GATEWAY),
                Json(serde_json::json!({ "error": body })),
            )
                .into_response()
        }
        Err(e) => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    };
    let info: serde_json::Value = serde_json::from_str(&inspect_raw).unwrap_or_default();
    let image = info
        .pointer("/Config/Image")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let compose_file = info
        .pointer("/Config/Labels/com.docker.compose.project.config_files")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if image.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "container has no image name" })),
        )
            .into_response();
    }
    // BKP-02: tag the current image as the rollback point before pulling a
    // newer one (the existing image is what the container can be recreated
    // from if the upgrade goes wrong).
    let pre_backup_note = {
        let prev_tag = format!("carbon-pre-upgrade-{id}:latest");
        match run_bounded(
            "docker",
            &["tag".to_string(), image.clone(), prev_tag.clone()],
            60,
        )
        .await
        {
            Ok((true, _, _)) => {
                crate::features::observability::activity::record(
                    "backup.pre_action",
                    &format!("tagged {image} -> {prev_tag} before upgrade of {id}"),
                    "ok",
                );
                Some(prev_tag)
            }
            _ => {
                crate::features::observability::activity::record(
                    "backup.pre_action",
                    &format!("could not tag {image} before upgrade of {id}"),
                    "error",
                );
                None
            }
        }
    };
    let pull = run_bounded("docker", &["pull".to_string(), image.clone()], 300).await;
    match pull {
        Ok((true, _, _)) => {}
        Ok((false, _, stderr)) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({ "error": stderr.trim().to_string() })),
            )
                .into_response()
        }
        Err(e) => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    }
    if !compose_file.is_empty() && std::path::Path::new(&compose_file).exists() {
        let up = run_bounded(
            "docker",
            &[
                "compose".to_string(),
                "-f".to_string(),
                compose_file.clone(),
                "up".to_string(),
                "-d".to_string(),
                "--pull".to_string(),
                "always".to_string(),
            ],
            300,
        )
        .await;
        match up {
            Ok((true, _, _)) => {
                crate::features::observability::activity::record(
                    "container",
                    &format!("upgraded & recreated {id} ({image})"),
                    "ok",
                );
                return (
                    StatusCode::OK,
                    Json(serde_json::json!({
                        "ok": true, "recreated": true, "image": image,
                        "rollback_tag": pre_backup_note,
                    })),
                )
                    .into_response();
            }
            Ok((false, _, stderr)) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": stderr.trim().to_string() })),
                )
                    .into_response()
            }
            Err(e) => {
                return (
                    StatusCode::SERVICE_UNAVAILABLE,
                    Json(serde_json::json!({ "error": e })),
                )
                    .into_response()
            }
        }
    }
    crate::features::observability::activity::record(
        "container",
        &format!("pulled latest {image} for {id}"),
        "ok",
    );
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "ok": true,
            "recreated": false,
            "image": image,
            "rollback_tag": pre_backup_note,
            "note": "Image pulled. Recreate standalone container to switch to the new image."
        })),
    )
        .into_response()
}
