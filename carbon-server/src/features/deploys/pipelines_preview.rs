//! PR preview environments, HMAC webhooks, repo detection, and rollback.
//! Extracted from `deploys/pipelines.rs`.

use axum::{
    body::Bytes,
    extract::Path as AxumPath,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use std::{fs, path::Path};

use super::pipelines::{
    allocate_preview_port, build_conflict, deploy_base_dir, is_preview_close, load_pipelines,
    parse_used_ports, persist_pipeline_result, pipeline_env_path, preview_domain,
    preview_event_from_webhook, publish_upstream_for, push_history, ssh_prefix_for, target_of,
    verify_github_signature, DeployPipeline, DeployRun, DetectDeployRequest, LiveBuildStore,
    PreviewRecord,
};
use super::pipelines_engine::{probe_http_health, read_git_head, run_logged, run_pipeline};
use super::pipelines_handlers::{redacted_pipeline, valid_relative_deploy_path};
use crate::core::time::now_secs;

/// Build & run an ephemeral preview for one PR (`DEP-04`): clone the PR
/// head into its own checkout, build the pipeline's Dockerfile, start the
/// container on a free preview port, health-probe it, and publish
/// `pr-<n>.<base>` to it. On any failure the preview container is removed
/// and the error returned (the production deployment is never touched).
pub async fn run_preview(
    p: &mut DeployPipeline,
    pr: u32,
    head_ref: &str,
) -> Result<PreviewRecord, String> {
    if target_of(p) != "dockerfile" {
        return Err("previews support dockerfile targets only".to_string());
    }
    let base = if !p.preview_base_domain.trim().is_empty() {
        p.preview_base_domain.trim().to_string()
    } else {
        p.domain.trim().to_string()
    };
    let domain =
        preview_domain(&base, pr).ok_or_else(|| format!("invalid preview base domain '{base}'"))?;
    let app_port = if p.app_port == 0 { 80 } else { p.app_port };
    let dir = format!("{}/{}-pr{}", deploy_base_dir().display(), p.id, pr);
    let mut log = String::new();
    let ssh_prefix = ssh_prefix_for(&p.id);
    let head_ref = if head_ref.trim().is_empty() {
        p.branch.as_str()
    } else {
        head_ref.trim()
    };
    // Clone (fresh) or converge existing checkout to the PR head.
    let cloned = if !Path::new(&dir).join(".git").exists() {
        let _ = fs::create_dir_all(deploy_base_dir());
        if Path::new(&dir).exists() {
            let _ = fs::remove_dir_all(&dir);
        }
        let mut args = ssh_prefix.clone();
        args.extend([
            "clone".to_string(),
            "--branch".to_string(),
            head_ref.to_string(),
            "--single-branch".to_string(),
            p.repo_url.clone(),
            dir.clone(),
        ]);
        run_logged(
            &mut log,
            "git clone (preview)",
            "git",
            &args,
            None,
            600,
            None,
        )
        .await
    } else {
        let mut fetch = ssh_prefix.clone();
        fetch.extend([
            "-C".to_string(),
            dir.clone(),
            "fetch".to_string(),
            "origin".to_string(),
            head_ref.to_string(),
        ]);
        let fetched = run_logged(
            &mut log,
            "git fetch (preview)",
            "git",
            &fetch,
            None,
            600,
            None,
        )
        .await;
        if !fetched {
            false
        } else {
            let mut reset = ssh_prefix.clone();
            reset.extend([
                "-C".to_string(),
                dir.clone(),
                "reset".to_string(),
                "--hard".to_string(),
                "FETCH_HEAD".to_string(),
            ]);
            run_logged(
                &mut log,
                "git reset --hard (preview)",
                "git",
                &reset,
                None,
                120,
                None,
            )
            .await
        }
    };
    if !cloned {
        return Err(format!("preview clone failed: {}", log.trim()));
    }
    // Resolve the Dockerfile exactly like the main dockerfile pipeline.
    let requested = p.dockerfile.trim();
    let dockerfile = if !requested.is_empty() && Path::new(&dir).join(requested).exists() {
        requested.to_string()
    } else if requested.is_empty() && Path::new(&dir).join("Dockerfile").exists() {
        "Dockerfile".to_string()
    } else if let Some(ref gen_df) = p.generated_dockerfile {
        if requested.is_empty() || requested == "Dockerfile" {
            let target_df = Path::new(&dir).join("Dockerfile.carbon");
            let _ = crate::platform::paths::atomic_write(&target_df, gen_df);
            "Dockerfile.carbon".to_string()
        } else {
            requested.to_string()
        }
    } else if requested.is_empty() {
        "Dockerfile".to_string()
    } else {
        requested.to_string()
    };
    if !valid_relative_deploy_path(&dockerfile) {
        return Err("dockerfile path escapes the repo checkout".to_string());
    }
    let image = format!("carbon-deploy-{}:pr{}", p.id, pr);
    let built = run_logged(
        &mut log,
        "docker build (preview)",
        "docker",
        &[
            "build".to_string(),
            "-t".to_string(),
            image.clone(),
            "-f".to_string(),
            Path::new(&dir)
                .join(&dockerfile)
                .to_string_lossy()
                .into_owned(),
            dir.clone(),
        ],
        None,
        900,
        None,
    )
    .await;
    if !built {
        return Err(format!("preview build failed: {}", log.trim()));
    }
    // Allocate a free loopback host port for the preview.
    let used = match crate::features::containers::run_bounded(
        "docker",
        &[
            "ps".to_string(),
            "--format".to_string(),
            "{{.Ports}}".to_string(),
        ],
        30,
    )
    .await
    {
        Ok((_, out, _)) => parse_used_ports(&out),
        Err(_) => std::collections::HashSet::new(),
    };
    let port = allocate_preview_port(&used)
        .ok_or_else(|| "no free preview port in range 31000-51000".to_string())?;
    let cname = format!("carbon-{}-pr{}", p.id, pr);
    let _ = run_logged(
        &mut log,
        "docker rm stale preview",
        "docker",
        &["rm".to_string(), "-f".to_string(), cname.clone()],
        None,
        60,
        None,
    )
    .await;
    let env_file = pipeline_env_path(&p.id);
    let mut run_args = vec![
        "run".to_string(),
        "-d".to_string(),
        "--name".to_string(),
        cname.clone(),
        "--restart".to_string(),
        "unless-stopped".to_string(),
        "-p".to_string(),
        format!("127.0.0.1:{port}:{app_port}"),
    ];
    if env_file.exists() {
        run_args.push("--env-file".to_string());
        run_args.push(env_file.to_string_lossy().into_owned());
    }
    run_args.push(image.clone());
    let started = run_logged(
        &mut log,
        "docker run (preview)",
        "docker",
        &run_args,
        None,
        120,
        None,
    )
    .await;
    let healthy = started && probe_http_health(port, &p.health_path, &mut log).await;
    if !healthy {
        let _ = run_logged(
            &mut log,
            "docker rm unhealthy preview",
            "docker",
            &["rm".to_string(), "-f".to_string(), cname.clone()],
            None,
            60,
            None,
        )
        .await;
        return Err(format!("preview unhealthy: {}", log.trim()));
    }
    let site_name = crate::features::sites::vhosts::slugify(&format!("{}-pr{}", p.name, pr));
    if !publish_upstream_for(&site_name, &domain, port).await {
        let _ = run_logged(
            &mut log,
            "docker rm unpublished preview",
            "docker",
            &["rm".to_string(), "-f".to_string(), cname.clone()],
            None,
            60,
            None,
        )
        .await;
        return Err("preview publish failed".to_string());
    }
    let sha = read_git_head(&dir).await;
    let record = PreviewRecord {
        pr_number: pr,
        domain: domain.clone(),
        container: cname.clone(),
        port,
        image: image.clone(),
        created_epoch: now_secs(),
        sha,
    };
    p.previews.retain(|r| r.pr_number != pr);
    p.previews.push(record.clone());
    crate::features::observability::activity::record(
        "deploy.preview",
        &format!(
            "preview PR #{pr} for {} at https://{domain} (port {port})",
            p.name
        ),
        "ok",
    );
    Ok(record)
}

/// Tear a preview down: container, image, site, and record.
pub async fn destroy_preview(p: &mut DeployPipeline, pr: u32) -> Result<(), String> {
    let Some(record) = p.previews.iter().find(|r| r.pr_number == pr).cloned() else {
        return Err(format!("no preview for PR #{pr}"));
    };
    let mut log = String::new();
    let _ = run_logged(
        &mut log,
        "docker rm preview",
        "docker",
        &["rm".to_string(), "-f".to_string(), record.container.clone()],
        None,
        60,
        None,
    )
    .await;
    let _ = run_logged(
        &mut log,
        "docker rmi preview",
        "docker",
        &["rmi".to_string(), "-f".to_string(), record.image.clone()],
        None,
        120,
        None,
    )
    .await;
    crate::features::sites::vhosts::delete_site_by_domain(&record.domain);
    p.previews.retain(|r| r.pr_number != pr);
    crate::features::observability::activity::record(
        "deploy.preview",
        &format!("tore down preview PR #{pr} for {}", p.name),
        "ok",
    );
    Ok(())
}

#[derive(Deserialize)]
pub struct PreviewRequest {
    pub pr_number: u32,
    #[serde(default)]
    pub action: Option<String>, // "down" destroys; anything else upserts
    #[serde(default)]
    pub head_ref: Option<String>,
}

/// `POST /api/deploys/{id}/preview` — manually upsert/tear down a PR preview.
pub async fn upsert_preview(
    AxumPath(id): AxumPath<String>,
    Json(req): Json<PreviewRequest>,
) -> impl IntoResponse {
    let mut list = load_pipelines();
    let Some(pos) = list.iter().position(|p| p.id == id) else {
        return crate::core::error::CarbonError::not_found("pipeline not found").into_response();
    };
    if !list[pos].preview_enabled {
        return crate::core::error::CarbonError::bad_request(
            "preview deployments are not enabled on this pipeline",
        )
        .into_response();
    }
    let destroy = matches!(
        req.action
            .as_deref()
            .map(|a| a.trim().to_ascii_lowercase())
            .as_deref(),
        Some("down" | "destroy" | "teardown")
    );
    if destroy {
        return match destroy_preview(&mut list[pos], req.pr_number).await {
            Ok(()) => {
                persist_pipeline_result(&list[pos].clone());
                (
                    StatusCode::OK,
                    Json(serde_json::json!({ "status": "destroyed", "pr": req.pr_number })),
                )
                    .into_response()
            }
            Err(e) => crate::core::error::CarbonError::bad_request(e).into_response(),
        };
    }
    let head_ref = req
        .head_ref
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| list[pos].branch.clone());
    match run_preview(&mut list[pos], req.pr_number, &head_ref).await {
        Ok(record) => {
            persist_pipeline_result(&list[pos].clone());
            (
                StatusCode::OK,
                Json(serde_json::json!({
                    "status": "preview-ready",
                    "pr": req.pr_number,
                    "domain": record.domain,
                    "port": record.port,
                    "container": record.container,
                })),
            )
                .into_response()
        }
        Err(e) => crate::core::error::CarbonError::bad_gateway(e).into_response(),
    }
}

pub async fn webhook_deploy(
    axum::Extension(live): axum::Extension<LiveBuildStore>,
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> impl IntoResponse {
    let list = load_pipelines();
    let Some(target) = list.iter().find(|p| p.id == id) else {
        return crate::core::error::CarbonError::not_found("pipeline not found").into_response();
    };
    let sig = headers
        .get("x-hub-signature-256")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !verify_github_signature(&target.webhook_secret, &body, sig) {
        return crate::core::error::CarbonError::unauthorized("invalid webhook signature")
            .into_response();
    }
    // PR preview routing (DEP-04): when previews are enabled and this is a
    // pull/merge-request event, drive the ephemeral preview lifecycle
    // instead of the production pipeline.
    if target.preview_enabled {
        if let Some((pr, action, head_ref)) = preview_event_from_webhook(&body) {
            let id_clone = id.clone();
            let action_for_task = action.clone();
            tokio::spawn(async move {
                let action = action_for_task;
                let mut all = load_pipelines();
                if let Some(pos) = all.iter().position(|p| p.id == id_clone) {
                    let res = if is_preview_close(&action) {
                        destroy_preview(&mut all[pos], pr).await
                    } else {
                        run_preview(&mut all[pos], pr, &head_ref).await.map(|_| ())
                    };
                    if let Err(e) = &res {
                        crate::features::observability::activity::record(
                            "deploy.preview",
                            &format!("preview PR #{pr} failed for {}: {e}", all[pos].name),
                            "error",
                        );
                    }
                    persist_pipeline_result(&all[pos].clone());
                }
            });
            return (
                StatusCode::ACCEPTED,
                Json(serde_json::json!({
                    "status": "preview-queued",
                    "id": id,
                    "pr": pr,
                    "action": action,
                })),
            )
                .into_response();
        }
    }
    let id_clone = id.clone();
    if !live.try_start(&id_clone) {
        return build_conflict(&id);
    }
    let live_task = live.clone();
    let handle = tokio::spawn(async move {
        let mut all = load_pipelines();
        if let Some(pos) = all.iter().position(|p| p.id == id_clone) {
            run_pipeline(&live_task, &mut all[pos]).await;
            persist_pipeline_result(&all[pos].clone());
        }
        live_task.finish(&id_clone);
    });
    live.set_abort(&id, handle.abort_handle());
    (
        StatusCode::ACCEPTED,
        Json(serde_json::json!({ "status": "deploying", "id": id })),
    )
        .into_response()
}

/// Core repo stack detector reused by REST and MCP (`detect_repo_stack`).
/// Validate a git repository URL. Only `https://` and `git@` are accepted,
/// and loopback/link-local/private-literal hosts are refused so a caller
/// cannot turn `git clone` into an SSRF probe of cloud metadata or host-local
/// services.
pub fn validate_repo_url(repo_url: &str) -> Result<(), String> {
    let url = repo_url.trim();
    if url.is_empty()
        || url.len() > 2048
        || url.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err("valid https:// or git@ repo URL required".into());
    }
    let authority = if let Some(rest) = url.strip_prefix("https://") {
        rest.split('/').next().unwrap_or("")
    } else if let Some(rest) = url.strip_prefix("git@") {
        rest.split(':').next().unwrap_or("")
    } else {
        return Err("valid https:// or git@ repo URL required".into());
    };
    let hostport = authority.rsplit('@').next().unwrap_or("");
    let host = if let Some(rest) = hostport.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        hostport.split(':').next().unwrap_or("")
    };
    let h = host.to_ascii_lowercase();
    // Local validation mode (WSL golden-path runner serves a fixture repo on
    // 127.0.0.1). Off by default; production never sets this.
    let allow_local = std::env::var("CARBON_ALLOW_LOCAL_REPO_HOSTS")
        .ok()
        .as_deref()
        == Some("1");
    if allow_local && matches!(h.as_str(), "localhost" | "127.0.0.1" | "::1") {
        return Ok(());
    }
    if h.is_empty()
        || h == "localhost"
        || h.ends_with(".localhost")
        || h.ends_with(".local")
        || h.ends_with(".internal")
    {
        return Err("repo host is not allowed".into());
    }
    if let Ok(ip) = h.parse::<std::net::IpAddr>() {
        let blocked = match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_broadcast()
                    || v4.is_multicast()
            }
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_multicast()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
            }
        };
        if blocked {
            return Err("repo host is not allowed".into());
        }
    }
    Ok(())
}

/// Git branch names are passed to `git clone --branch`; reject values that
/// could be parsed as an option (`-x`) or that contain ref/control syntax.
pub fn validate_git_branch(branch: &str) -> Result<(), String> {
    let b = branch.trim();
    if b.is_empty() || b.len() > 255 || b.starts_with('-') || b.contains("..") || b.ends_with('/') {
        return Err("invalid git branch name".into());
    }
    let bad = |c: char| {
        c.is_whitespace()
            || c.is_control()
            || matches!(
                c,
                '~' | '^'
                    | ':'
                    | '?'
                    | '*'
                    | '['
                    | '\\'
                    | ';'
                    | '&'
                    | '|'
                    | '`'
                    | '$'
                    | '('
                    | ')'
                    | '\''
                    | '"'
                    | '{'
                    | '}'
                    | '!'
                    | '<'
                    | '>'
            )
    };
    if b.chars().any(bad) {
        return Err("invalid git branch name".into());
    }
    Ok(())
}

/// Deploy `build_command` runs in a shell during a deploy; keep it sized and
/// subject to the same catastrophic-command deny-list as exec tools.
pub fn validate_build_command(cmd: &str) -> Result<(), String> {
    let c = cmd.trim();
    if c.len() > 8192 {
        return Err("build_command exceeds 8192 bytes".into());
    }
    if c.is_empty() {
        return Ok(());
    }
    if let Some(reason) = crate::features::mcp::exec::blocked_reason(c) {
        return Err(format!(
            "build_command refused by safety deny-list: {reason}"
        ));
    }
    Ok(())
}

pub async fn detect_repo_url(
    repo_url: &str,
    branch: Option<&str>,
) -> Result<crate::features::deploys::detect::StackDetection, String> {
    let url = repo_url.trim().to_string();
    validate_repo_url(&url)?;
    if let Some(b) = branch.map(str::trim).filter(|s| !s.is_empty()) {
        validate_git_branch(b)?;
    }
    let tmp = std::env::temp_dir().join(format!(
        "carbon-detect-{}",
        crate::features::identity::auth::random_hex(6)
    ));
    let _ = fs::remove_dir_all(&tmp);
    let mut args = vec!["clone".to_string(), "--depth".to_string(), "1".to_string()];
    if let Some(b) = branch.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--branch".to_string());
        args.push(b.to_string());
    }
    args.push(url.clone());
    args.push(tmp.to_string_lossy().into_owned());
    let mut log = String::new();
    let ok = run_logged(
        &mut log,
        "git clone --depth 1",
        "git",
        &args,
        None,
        120,
        None,
    )
    .await;
    if !ok && branch.map(str::trim).filter(|s| !s.is_empty()).is_some() {
        // Wrong/default branch name (wizard defaults to `main`): retry with
        // the repository's default branch so detection still works.
        let _ = fs::remove_dir_all(&tmp);
        let args2 = vec![
            "clone".to_string(),
            "--depth".to_string(),
            "1".to_string(),
            url.clone(),
            tmp.to_string_lossy().into_owned(),
        ];
        let mut log2 = String::new();
        if run_logged(
            &mut log2,
            "git clone --depth 1 (default branch)",
            "git",
            &args2,
            None,
            120,
            None,
        )
        .await
        {
            let detection = crate::features::deploys::detect::detect_repo(&tmp);
            let _ = fs::remove_dir_all(&tmp);
            let mut detection = detection;
            detection.warnings.push(format!(
                "Branch '{}' could not be cloned; detected the repository's default branch instead. Set the correct branch before deploying.",
                branch.unwrap_or_default().trim()
            ));
            return Ok(detection);
        }
        log.push_str(&log2);
    }
    if !ok {
        let _ = fs::remove_dir_all(&tmp);
        return Err(format!("failed to clone repository: {}", log.trim()));
    }
    let detection = crate::features::deploys::detect::detect_repo(&tmp);
    let _ = fs::remove_dir_all(&tmp);
    Ok(detection)
}

/// `POST /api/deploys/detect` - shallow-clone a repo and auto-detect its stack.
pub async fn detect_deploy(Json(req): Json<DetectDeployRequest>) -> impl IntoResponse {
    match detect_repo_url(&req.repo_url, req.branch.as_deref()).await {
        Ok(d) => (StatusCode::OK, Json(serde_json::json!(d))).into_response(),
        Err(e) => crate::core::error::CarbonError::bad_request(e).into_response(),
    }
}

/// Core rollback helper reused by REST and MCP (`rollback_deploy`).
pub async fn rollback_by_id(id: &str) -> Result<DeployPipeline, String> {
    let mut list = load_pipelines();
    let Some(pos) = list.iter().position(|p| p.id == id) else {
        return Err("pipeline not found".to_string());
    };
    let prev = list[pos]
        .prev_image_tag
        .clone()
        .ok_or_else(|| "no previous image retained for rollback".to_string())?;
    let image = format!("carbon-deploy-{id}:latest");
    let cname = format!("carbon-{id}");
    let port = if list[pos].app_port == 0 {
        80
    } else {
        list[pos].app_port
    };
    let started = now_secs();
    let mut log = String::new();
    let tagged = run_logged(
        &mut log,
        "docker tag rollback",
        "docker",
        &["tag".to_string(), prev, image.clone()],
        None,
        60,
        None,
    )
    .await;
    if !tagged {
        return Err("failed to restore previous image tag".to_string());
    }
    let _ = run_logged(
        &mut log,
        "docker rm current",
        "docker",
        &["rm".to_string(), "-f".to_string(), cname.clone()],
        None,
        60,
        None,
    )
    .await;
    let env_file = pipeline_env_path(id);
    let mut run_args = vec![
        "run".to_string(),
        "-d".to_string(),
        "--name".to_string(),
        cname,
        "--restart".to_string(),
        "unless-stopped".to_string(),
        "-p".to_string(),
        format!("127.0.0.1:{port}:{port}"),
    ];
    if env_file.exists() {
        run_args.push("--env-file".to_string());
        run_args.push(env_file.to_string_lossy().into_owned());
    }
    run_args.push(image);
    let ok = run_logged(
        &mut log,
        "docker run rollback",
        "docker",
        &run_args,
        None,
        120,
        None,
    )
    .await;
    if ok {
        let _ = probe_http_health(port, &list[pos].health_path, &mut log).await;
    }
    let finished = now_secs();
    let status = if ok { "rolled_back" } else { "failed" }.to_string();
    let prev_commit = list[pos].prev_commit.clone();
    push_history(
        &mut list[pos].history,
        DeployRun {
            status: status.clone(),
            started_epoch: started,
            duration_secs: finished.saturating_sub(started),
            commit: prev_commit,
            commit_message: None,
            note: "manual rollback to :prev".to_string(),
        },
    );
    list[pos].last_deploy_epoch = Some(finished);
    list[pos].last_status = Some(status);
    list[pos].last_log = Some(log);
    let updated = list[pos].clone();
    drop(list);
    persist_pipeline_result(&updated);
    crate::features::observability::activity::record("deploy.rollback", &updated.name, "ok");
    Ok(updated)
}

/// `POST /api/deploys/{id}/rollback` — roll back to the previous retained image.
pub async fn rollback_deploy(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    match rollback_by_id(&id).await {
        Ok(p) => (
            StatusCode::OK,
            Json(serde_json::json!(redacted_pipeline(p))),
        )
            .into_response(),
        Err(e) => crate::core::error::CarbonError::bad_request(e).into_response(),
    }
}

#[cfg(test)]
mod validation_tests {
    use super::{validate_git_branch, validate_repo_url};

    #[test]
    fn repo_url_blocks_ssrf_hosts() {
        assert!(validate_repo_url("https://github.com/acme/app.git").is_ok());
        assert!(validate_repo_url("git@github.com:acme/app.git").is_ok());
        assert!(validate_repo_url("https://127.0.0.1/repo.git").is_err());
        assert!(validate_repo_url("https://169.254.169.254/latest").is_err());
        assert!(validate_repo_url("https://localhost/repo.git").is_err());
        assert!(validate_repo_url("https://10.0.0.5/repo.git").is_err());
        assert!(validate_repo_url("https://[::1]/repo.git").is_err());
        assert!(validate_repo_url("https://metadata.internal/repo.git").is_err());
        assert!(validate_repo_url("http://github.com/acme/app.git").is_err());
        assert!(validate_repo_url("https://github.com/acme/app.git --upload-pack=x").is_err());
    }

    #[test]
    fn git_branch_rejects_option_and_ref_injection() {
        assert!(validate_git_branch("main").is_ok());
        assert!(validate_git_branch("release/v1.2").is_ok());
        assert!(validate_git_branch("--upload-pack=sh").is_err());
        assert!(validate_git_branch("-b").is_err());
        assert!(validate_git_branch("main..evil").is_err());
        assert!(validate_git_branch("main; rm -rf /").is_err());
    }
}
