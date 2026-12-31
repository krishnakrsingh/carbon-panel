//! Deploy pipeline CRUD, trigger, cancel, and live SSE log-stream handlers.
//! Extracted from `deploys/pipelines.rs`.

use axum::{
    extract::{Path as AxumPath, Query as AxumQuery},
    http::StatusCode,
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse,
    },
    Json,
};
use futures_util::stream;
use serde::Deserialize;
use std::convert::Infallible;
use std::path::Path;

use super::pipelines::{
    build_conflict, load_pipelines, persist_pipeline_result, pipelines_lock, save_pipelines,
    valid_target_type, CreateDeployRequest, DeployPipeline, LiveBuildStore, DONE_SENTINEL,
};
use super::pipelines_engine::run_pipeline;

/// Pipeline copy safe to serialize in a response: env *values* are secrets,
/// so responses carry key names only (matching `list_deploys`). The webhook
/// secret is intentionally retained — the signed-in operator needs it to
/// configure the GitHub webhook.
pub fn redacted_pipeline(mut p: DeployPipeline) -> DeployPipeline {
    if !p.env_vars.trim().is_empty() {
        p.env_vars = crate::features::containers::parse_env_keys(&p.env_vars)
            .iter()
            .map(|k| format!("{k}="))
            .collect::<Vec<_>>()
            .join("\n");
    }
    p
}

/// Merge edited env content against the stored values: list/edit responses
/// only expose `KEY=` (values redacted), so a blank incoming value for a key
/// that already has one must keep the stored secret instead of wiping it.
/// Pure — unit-tested below.
pub fn merge_preserving_env_values(old: &str, new: &str) -> String {
    let mut old_values: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    for line in old.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            old_values.insert(k.trim().to_string(), v.to_string());
        }
    }
    let mut out: Vec<String> = Vec::new();
    for line in new.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match line.split_once('=') {
            Some((k, "")) => {
                let k = k.trim();
                match old_values.get(k) {
                    Some(old_v) => out.push(format!("{k}={old_v}")),
                    None => out.push(format!("{k}=")),
                }
            }
            Some(_) => out.push(line.to_string()),
            None => out.push(line.to_string()),
        }
    }
    out.join("\n")
}

/// A deploy file path must stay inside the checkout: relative, with no
/// `..`, root, or prefix components.
pub fn valid_relative_deploy_path(s: &str) -> bool {
    let s = s.trim();
    if s.is_empty() || s.starts_with('/') || s.starts_with('\\') {
        return false;
    }
    let path = Path::new(s);
    !path.is_absolute()
        && path
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
}

pub async fn list_deploys() -> Json<Vec<DeployPipeline>> {
    Json(
        load_pipelines()
            .into_iter()
            .map(redacted_pipeline)
            .collect(),
    )
}

#[derive(Deserialize)]
pub struct BranchesQuery {
    pub url: String,
}

/// `GET /api/deploys/branches?url=...` — branch picker for the UI.
pub async fn list_branches(AxumQuery(q): AxumQuery<BranchesQuery>) -> impl IntoResponse {
    use axum::response::IntoResponse as _;
    let url = q.url.trim().to_string();
    if !url.starts_with("https://") && !url.starts_with("git@") {
        return crate::core::error::CarbonError::bad_request(
            "valid https:// or git@ repo URL required",
        )
        .into_response();
    }
    match crate::features::containers::run_bounded(
        "git",
        &["ls-remote".to_string(), "--heads".to_string(), url],
        30,
    )
    .await
    {
        Ok((true, stdout, _)) => {
            let mut branches: Vec<String> = stdout
                .lines()
                .filter_map(|l| l.split_whitespace().last())
                .filter_map(|r| r.strip_prefix("refs/heads/"))
                .map(|b| b.to_string())
                .collect();
            branches.sort();
            Json(serde_json::json!({ "branches": branches })).into_response()
        }
        Ok((false, _, stderr)) => crate::core::error::CarbonError::new(
            StatusCode::BAD_GATEWAY,
            format!("git ls-remote failed: {}", stderr.trim()),
        )
        .into_response(),
        Err(e) => crate::core::error::CarbonError::internal(e).into_response(),
    }
}

pub async fn create_deploy(Json(req): Json<CreateDeployRequest>) -> impl IntoResponse {
    let name = req.name.trim().to_string();
    let repo_url = req.repo_url.trim().to_string();
    if name.is_empty() || (!repo_url.starts_with("https://") && !repo_url.starts_with("git@")) {
        return crate::core::error::CarbonError::new(
            StatusCode::BAD_REQUEST,
            "valid name and https:// or git@ repo URL required",
        )
        .into_response();
    }
    if let Err(e) = super::pipelines_preview::validate_repo_url(&repo_url) {
        return crate::core::error::CarbonError::bad_request(e).into_response();
    }
    let branch = req
        .branch
        .clone()
        .unwrap_or_else(|| "main".to_string())
        .trim()
        .to_string();
    if let Err(e) = super::pipelines_preview::validate_git_branch(&branch) {
        return crate::core::error::CarbonError::bad_request(e).into_response();
    }
    if let Some(bc) = req.build_command.as_deref() {
        if let Err(e) = super::pipelines_preview::validate_build_command(bc) {
            return crate::core::error::CarbonError::bad_request(e).into_response();
        }
    }
    let target_type = req
        .target_type
        .clone()
        .unwrap_or_else(|| "compose".to_string())
        .trim()
        .to_ascii_lowercase();
    if !valid_target_type(&target_type) {
        return crate::core::error::CarbonError::new(
            StatusCode::BAD_REQUEST,
            "target_type must be compose, dockerfile or static",
        )
        .into_response();
    }
    let domain = req
        .domain
        .clone()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if target_type == "static" && !crate::features::sites::vhosts::is_valid_domain(&domain) {
        return crate::core::error::CarbonError::bad_request(
            "static target requires a valid domain",
        )
        .into_response();
    }
    let compose_file = req
        .compose_file
        .clone()
        .unwrap_or_else(|| "compose.yml".to_string());
    let dockerfile = req
        .dockerfile
        .clone()
        .unwrap_or_else(|| "Dockerfile".to_string());
    if !valid_relative_deploy_path(&compose_file) || !valid_relative_deploy_path(&dockerfile) {
        return crate::core::error::CarbonError::bad_request("compose_file and dockerfile must be relative paths inside the repo (no leading /, no ..)").into_response();
    }
    let env_vars = req.env_vars.clone().unwrap_or_default();
    if !env_vars.trim().is_empty() {
        if let Err(e) = crate::features::containers::validate_env_content(&env_vars) {
            return crate::core::error::CarbonError::bad_request(e).into_response();
        }
    }
    let _lock = pipelines_lock();
    let _guard = _lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut list = load_pipelines();
    if list.len() >= 200 {
        return crate::core::error::CarbonError::bad_request("deploy pipeline limit reached (200)")
            .into_response();
    }
    let p = DeployPipeline {
        id: crate::features::identity::auth::random_hex(6),
        name,
        repo_url,
        branch,
        compose_file: req
            .compose_file
            .unwrap_or_else(|| "compose.yml".to_string())
            .trim()
            .to_string(),
        webhook_secret: crate::features::identity::auth::random_hex(20),
        target_type,
        env_vars,
        app_port: req.app_port.unwrap_or(80),
        build_command: req
            .build_command
            .clone()
            .unwrap_or_default()
            .trim()
            .to_string(),
        domain,
        dockerfile: req
            .dockerfile
            .clone()
            .unwrap_or_else(|| "Dockerfile".to_string())
            .trim()
            .to_string(),
        health_path: req
            .health_path
            .clone()
            .unwrap_or_else(|| "/".to_string())
            .trim()
            .to_string(),
        auto_publish: req.auto_publish.unwrap_or(false),
        blue_green: req.blue_green.unwrap_or(false),
        preview_enabled: req.preview_enabled.unwrap_or(false),
        preview_base_domain: req.preview_base_domain.clone().unwrap_or_default(),
        previews: Vec::new(),
        generated_dockerfile: req.generated_dockerfile.clone(),
        prev_image_tag: None,
        prev_commit: None,
        prev_deployed_epoch: None,
        history: Vec::new(),
        last_status: None,
        last_deploy_epoch: None,
        last_log: None,
    };
    list.push(p.clone());
    match save_pipelines(&list) {
        Ok(_) => (
            StatusCode::OK,
            Json(serde_json::json!(redacted_pipeline(p))),
        )
            .into_response(),
        Err(e) => crate::core::error::CarbonError::internal(e).into_response(),
    }
}

#[derive(Deserialize)]
pub struct UpdateDeployRequest {
    pub name: Option<String>,
    pub branch: Option<String>,
    pub app_port: Option<u16>,
    pub domain: Option<String>,
    pub health_path: Option<String>,
    pub env_vars: Option<String>,
    pub build_command: Option<String>,
    pub auto_publish: Option<bool>,
    pub blue_green: Option<bool>,
    pub preview_enabled: Option<bool>,
    pub preview_base_domain: Option<String>,
}

pub async fn update_deploy(
    AxumPath(id): AxumPath<String>,
    Json(req): Json<UpdateDeployRequest>,
) -> impl IntoResponse {
    let _lock = pipelines_lock();
    let _guard = _lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut list = load_pipelines();
    let Some(pos) = list.iter().position(|p| p.id == id) else {
        return crate::core::error::CarbonError::not_found("pipeline not found").into_response();
    };
    // Same validation as create: updates must not smuggle invalid env
    // content, a non-domain host, or a malformed health path past the gate.
    if let Some(env) = req.env_vars.as_ref() {
        if !env.trim().is_empty() {
            if let Err(e) = crate::features::containers::validate_env_content(env) {
                return crate::core::error::CarbonError::bad_request(e).into_response();
            }
        }
    }
    if let Some(domain) = req.domain.as_ref() {
        let d = domain.trim().to_ascii_lowercase();
        if !d.is_empty() && !crate::features::sites::vhosts::is_valid_domain(&d) {
            return crate::core::error::CarbonError::bad_request("invalid domain").into_response();
        }
    }
    if let Some(hp) = req.health_path.as_ref() {
        let hp = hp.trim();
        if !hp.is_empty() && !hp.starts_with('/') {
            return crate::core::error::CarbonError::bad_request("health_path must start with /")
                .into_response();
        }
    }
    let p = &mut list[pos];
    if let Some(name) = req
        .name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        p.name = name;
    }
    if let Some(branch) = req
        .branch
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        if let Err(e) = super::pipelines_preview::validate_git_branch(&branch) {
            return crate::core::error::CarbonError::bad_request(e).into_response();
        }
        p.branch = branch;
    }
    if let Some(port) = req.app_port {
        p.app_port = port;
    }
    if let Some(domain) = req.domain {
        p.domain = domain.trim().to_string();
    }
    if let Some(hp) = req.health_path {
        p.health_path = hp.trim().to_string();
    }
    if let Some(env) = req.env_vars {
        // Responses redact values to `KEY=`; preserve stored secrets for
        // keys submitted blank so a routine edit cannot wipe them.
        p.env_vars = merge_preserving_env_values(&p.env_vars.clone(), &env);
    }
    if let Some(bc) = req.build_command {
        if let Err(e) = super::pipelines_preview::validate_build_command(&bc) {
            return crate::core::error::CarbonError::bad_request(e).into_response();
        }
        p.build_command = bc;
    }
    if let Some(ap) = req.auto_publish {
        p.auto_publish = ap;
    }
    if let Some(bg) = req.blue_green {
        p.blue_green = bg;
    }
    if let Some(pe) = req.preview_enabled {
        p.preview_enabled = pe;
    }
    if let Some(pbd) = req.preview_base_domain {
        p.preview_base_domain = pbd.trim().to_ascii_lowercase();
    }
    let updated = p.clone();
    match save_pipelines(&list) {
        Ok(_) => {
            crate::features::observability::activity::record(
                "deploys",
                &format!("updated project {}", updated.name),
                "ok",
            );
            (
                StatusCode::OK,
                Json(serde_json::json!(redacted_pipeline(updated))),
            )
                .into_response()
        }
        Err(e) => crate::core::error::CarbonError::internal(e).into_response(),
    }
}

pub async fn delete_deploy(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let _lock = pipelines_lock();
    let _guard = _lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut list = load_pipelines();
    let before = list.len();
    list.retain(|p| p.id != id);
    if list.len() == before {
        return crate::core::error::CarbonError::not_found("pipeline not found").into_response();
    }
    let _ = save_pipelines(&list);
    (
        StatusCode::OK,
        Json(serde_json::json!({ "status": "deleted" })),
    )
        .into_response()
}

pub async fn trigger_deploy(
    axum::Extension(live): axum::Extension<LiveBuildStore>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    let mut list = load_pipelines();
    let Some(pos) = list.iter().position(|p| p.id == id) else {
        return crate::core::error::CarbonError::not_found("pipeline not found").into_response();
    };
    if !live.try_start(&id) {
        return build_conflict(&id);
    }
    run_pipeline(&live, &mut list[pos]).await;
    live.finish(&id);
    let updated = list[pos].clone();
    persist_pipeline_result(&updated);
    (
        StatusCode::OK,
        Json(serde_json::json!(redacted_pipeline(updated))),
    )
        .into_response()
}

/// Starts a deploy asynchronously and returns `202 Accepted` immediately so
/// clients can attach to `GET /api/deploys/{id}/logs/stream` (`DEP-01`).
pub async fn trigger_deploy_async(
    axum::Extension(live): axum::Extension<LiveBuildStore>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    let exists = load_pipelines().iter().any(|p| p.id == id);
    if !exists {
        return crate::core::error::CarbonError::not_found("pipeline not found").into_response();
    }
    if !live.try_start(&id) {
        return build_conflict(&id);
    }
    let build_id = id.clone();
    let live_task = live.clone();
    let handle = tokio::spawn(async move {
        let mut list = load_pipelines();
        if let Some(pos) = list.iter().position(|p| p.id == build_id) {
            run_pipeline(&live_task, &mut list[pos]).await;
            persist_pipeline_result(&list[pos].clone());
        }
        live_task.finish(&build_id);
    });
    live.set_abort(&id, handle.abort_handle());
    (
        StatusCode::ACCEPTED,
        Json(serde_json::json!({ "ok": true, "id": id, "status": "running" })),
    )
        .into_response()
}

/// Cancels a running async deploy (`DEP-06`).
pub async fn cancel_deploy(
    axum::Extension(live): axum::Extension<LiveBuildStore>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    let aborted = {
        let mut map = live.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(build) = map.get_mut(&id) {
            if build.running {
                if let Some(h) = build.abort.take() {
                    h.abort();
                }
                build.running = false;
                let msg = "Build cancelled by user.".to_string();
                let _ = build.tx.send(msg.clone());
                build.lines.push(msg);
                let _ = build.tx.send(DONE_SENTINEL.to_string());
                true
            } else {
                false
            }
        } else {
            false
        }
    };
    if !aborted {
        return crate::core::error::CarbonError::conflict("No running build for this pipeline")
            .into_response();
    }
    if let Some(mut p) = load_pipelines().into_iter().find(|p| p.id == id) {
        p.last_status = Some("cancelled".into());
        persist_pipeline_result(&p);
    }
    (
        StatusCode::OK,
        Json(serde_json::json!({ "ok": true, "id": id, "status": "cancelled" })),
    )
        .into_response()
}

/// Streams buffered + live deploy log lines over Server-Sent Events (`DEP-01`).
pub async fn stream_deploy_logs(
    axum::Extension(live): axum::Extension<LiveBuildStore>,
    AxumPath(id): AxumPath<String>,
) -> impl IntoResponse {
    let (buffered, rx, _running) = {
        let map = live.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(build) = map.get(&id) {
            (
                build.lines.clone(),
                if build.running {
                    Some(build.tx.subscribe())
                } else {
                    None
                },
                build.running,
            )
        } else {
            let fallback = load_pipelines()
                .into_iter()
                .find(|p| p.id == id)
                .and_then(|p| p.last_log)
                .map(|s| s.lines().map(|l| l.to_string()).collect())
                .unwrap_or_default();
            (fallback, None, false)
        }
    };

    // `done` starts false even for finished builds: the None-receiver arm
    // below emits the terminal `done` event once buffered lines drain.
    // Initializing it to `!running` ended the stream silently, leaving
    // late-connecting viewers hanging on a reconnect loop.
    let s = stream::unfold(
        (buffered.into_iter(), rx, false),
        |(mut buf, mut rx, done)| async move {
            if let Some(line) = buf.next() {
                return Some((
                    Ok::<Event, Infallible>(Event::default().data(line)),
                    (buf, rx, done),
                ));
            }
            if done {
                return None;
            }
            let Some(ref mut receiver) = rx else {
                return Some((
                    Ok::<Event, Infallible>(Event::default().event("done").data("complete")),
                    (buf, None, true),
                ));
            };
            match receiver.recv().await {
                Ok(line) if line == DONE_SENTINEL => Some((
                    Ok::<Event, Infallible>(Event::default().event("done").data("complete")),
                    (buf, rx, true),
                )),
                Ok(line) => Some((
                    Ok::<Event, Infallible>(Event::default().data(line)),
                    (buf, rx, false),
                )),
                Err(_) => Some((
                    Ok::<Event, Infallible>(Event::default().event("done").data("closed")),
                    (buf, rx, true),
                )),
            }
        },
    );

    Sse::new(s).keep_alive(KeepAlive::default())
}
