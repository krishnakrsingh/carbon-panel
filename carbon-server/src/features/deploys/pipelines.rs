use axum::{
    body::Bytes,
    extract::{Path as AxumPath, Query as AxumQuery},
    http::{HeaderMap, StatusCode},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse,
    },
    Json,
};
use futures_util::stream;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::{
    collections::HashMap,
    convert::Infallible,
    fs,
    path::Path,
    sync::{Mutex, OnceLock},
};
use tokio::sync::broadcast;

const DONE_SENTINEL: &str = "[CARBON:DONE]";
const MAX_LIVE_LINES: usize = 500;

/// Blue/green host-port pair for an app port (`DEP-05`): the live container
/// serves from one side of the pair, the next release from the other, so
/// the nginx upstream flip is a single-site rewrite with no port clash.
/// Pure — unit-tested.
pub fn bg_port_pair(app_port: u16) -> (u16, u16) {
    let bg = if app_port <= 55535 {
        app_port + 10000
    } else {
        app_port - 10000
    };
    (app_port, bg)
}

/// The alternate port of the pair given the port the current container is
/// actually published on. Pure — unit-tested.
pub fn alternate_port(current: u16, app_port: u16) -> u16 {
    let (a, b) = bg_port_pair(app_port);
    if current == a {
        b
    } else {
        a
    }
}

/// Parse `docker port <c> <container_port>/tcp` output
/// (`127.0.0.1:18250` lines) into the host port. Pure — unit-tested.
pub fn parse_published_port(output: &str, container_port: u16) -> Option<u16> {
    let needle = format!("{container_port}/tcp");
    for line in output.lines() {
        if line.trim_start().starts_with(&needle) {
            if let Some(port) = line.rsplit(':').next() {
                if let Ok(p) = port.trim().parse::<u16>() {
                    if p > 0 {
                        return Some(p);
                    }
                }
            }
        }
    }
    None
}

/// Preview subdomain for a PR/MR number: `pr-42.app.example.com`.
/// Pure — unit-tested.
pub fn preview_domain(base: &str, pr: u32) -> Option<String> {
    let base = base.trim().trim_start_matches('.').to_ascii_lowercase();
    if pr == 0 || base.is_empty() || !crate::features::sites::vhosts::is_valid_domain(&base) {
        return None;
    }
    Some(format!("pr-{pr}.{base}"))
}

/// Extract `(number, action, head_ref)` from a GitHub pull_request or
/// GitLab merge_request webhook payload. Pure — unit-tested.
pub fn preview_event_from_webhook(body: &[u8]) -> Option<(u32, String, String)> {
    let v: serde_json::Value = serde_json::from_slice(body).ok()?;
    if let Some(pr) = v.get("pull_request") {
        let number = pr.get("number")?.as_u64()? as u32;
        let action = v
            .get("action")
            .and_then(|a| a.as_str())
            .unwrap_or("")
            .to_string();
        let head_ref = pr
            .pointer("/head/ref")
            .and_then(|r| r.as_str())
            .unwrap_or("")
            .to_string();
        return Some((number, action, head_ref));
    }
    if let Some(attrs) = v.get("object_attributes") {
        let number = attrs.get("iid")?.as_u64()? as u32;
        let raw_action = attrs
            .get("action")
            .and_then(|a| a.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let action = match raw_action.as_str() {
            "open" | "opened" | "reopen" | "reopened" => "opened",
            "update" => "synchronize",
            "close" | "closed" | "merge" | "merged" => "closed",
            other => other,
        }
        .to_string();
        let head_ref = attrs
            .get("source_branch")
            .and_then(|r| r.as_str())
            .unwrap_or("")
            .to_string();
        return Some((number, action, head_ref));
    }
    None
}

pub fn is_preview_close(action: &str) -> bool {
    matches!(
        action.trim().to_ascii_lowercase().as_str(),
        "closed" | "close" | "merged"
    )
}

/// Extract every host port from `docker ps --format '{{.Ports}}'` output
/// (`127.0.0.1:18250->18250/tcp, 443/tcp`). Pure — unit-tested.
pub fn parse_used_ports(ps_output: &str) -> std::collections::HashSet<u16> {
    let mut used = std::collections::HashSet::new();
    for token in ps_output.split(|c: char| c == ',' || c.is_whitespace()) {
        let token = token.trim();
        // Format: [ip:]hostPort->containerPort/proto — host port precedes "->".
        if let Some((host_side, _)) = token.split_once("->") {
            if let Some(port) = host_side.rsplit(':').next() {
                if let Ok(p) = port.trim().trim_matches(['[', ']']).parse::<u16>() {
                    if p > 0 {
                        used.insert(p);
                    }
                }
            }
        }
    }
    used
}

/// First free port in the preview range. Pure — unit-tested.
pub fn allocate_preview_port(used: &std::collections::HashSet<u16>) -> Option<u16> {
    (31000..51000u16).find(|p| !used.contains(p))
}

/// Point a site (pipeline domain by default) at `127.0.0.1:<port>` via the
/// unified publisher. Returns true on a 2xx response.
async fn publish_pipeline_upstream(p: &DeployPipeline, port: u16) -> bool {
    publish_upstream_for(&p.name, &p.domain, port).await
}

async fn publish_upstream_for(name: &str, domain: &str, port: u16) -> bool {
    let Some(cfg) = crate::features::identity::auth::read_config_snapshot() else {
        return false;
    };
    let upstream = format!("http://127.0.0.1:{port}");
    let resp = crate::features::edge::publish::publish_with_mode(
        cfg.exposure_mode.clone(),
        cfg.cloudflare_enabled,
        crate::features::edge::publish::UnifiedPublishRequest {
            name: name.to_string(),
            host: Some(domain.to_string()),
            upstream_url: upstream,
            mode: None,
            protect_access: None,
            allow_email: None,
        },
    )
    .await;
    resp.status().is_success()
}

async fn container_is_running(cname: &str) -> bool {
    match crate::features::containers::run_bounded(
        "docker",
        &[
            "inspect".to_string(),
            "-f".to_string(),
            "{{.State.Running}}".to_string(),
            cname.to_string(),
        ],
        30,
    )
    .await
    {
        Ok((true, out, _)) => out.trim() == "true",
        _ => false,
    }
}

async fn container_published_port(cname: &str, container_port: u16) -> Option<u16> {
    // NOTE: `docker port <c> <port>/tcp` prints a bare `127.0.0.1:NNN` line
    // with no `port/tcp ->` prefix, which parse_published_port would miss;
    // the no-argument form prints the prefixed lines it expects.
    match crate::features::containers::run_bounded(
        "docker",
        &["port".to_string(), cname.to_string()],
        30,
    )
    .await
    {
        Ok((true, out, _)) => parse_published_port(&out, container_port),
        _ => None,
    }
}

struct LiveBuild {
    running: bool,
    lines: Vec<String>,
    tx: broadcast::Sender<String>,
    abort: Option<tokio::task::AbortHandle>,
}

fn live_logs() -> &'static Mutex<HashMap<String, LiveBuild>> {
    static LIVE: OnceLock<Mutex<HashMap<String, LiveBuild>>> = OnceLock::new();
    LIVE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Atomically claim the live-build slot for `id`. Returns `false` when a
/// build is already running — callers must refuse (409) instead of
/// clobbering the running build's log/abort state. Check-and-insert under
/// one lock acquisition closes the webhook-vs-manual-trigger race.
fn try_start_live_build(id: &str) -> bool {
    let mut map = live_logs().lock().unwrap_or_else(|e| e.into_inner());
    if map.get(id).map(|b| b.running).unwrap_or(false) {
        return false;
    }
    let (tx, _) = broadcast::channel(256);
    map.insert(
        id.to_string(),
        LiveBuild {
            running: true,
            lines: Vec::new(),
            tx,
            abort: None,
        },
    );
    true
}

fn build_conflict(id: &str) -> axum::response::Response<axum::body::Body> {
    (
        StatusCode::CONFLICT,
        Json(serde_json::json!({ "error": format!("a deploy is already running for pipeline {id}") })),
    )
        .into_response()
}

fn set_live_abort(id: &str, handle: tokio::task::AbortHandle) {
    let mut map = live_logs().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(build) = map.get_mut(id) {
        build.abort = Some(handle);
    }
}

fn push_live_chunk(id: &str, chunk: &str) {
    let mut map = live_logs().lock().unwrap_or_else(|e| e.into_inner());
    let Some(build) = map.get_mut(id) else {
        return;
    };
    for line in chunk.lines() {
        if build.lines.len() >= MAX_LIVE_LINES {
            build.lines.remove(0);
        }
        let s = line.to_string();
        let _ = build.tx.send(s.clone());
        build.lines.push(s);
    }
}

fn finish_live_build(id: &str) {
    let mut map = live_logs().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(build) = map.get_mut(id) {
        build.running = false;
        let _ = build.tx.send(DONE_SENTINEL.to_string());
    }
}

type HmacSha256 = Hmac<Sha256>;

fn deploy_base_dir() -> std::path::PathBuf {
    crate::platform::paths::deploy_base_dir()
}

/// Path to the persisted deploy pipelines (`<config-dir>/deploys.json`).
fn deploys_path() -> std::path::PathBuf {
    crate::platform::paths::config_file("deploys.json")
}

#[derive(Clone, Serialize, Deserialize)]
pub struct DeployRun {
    pub status: String,
    pub started_epoch: u64,
    pub duration_secs: u64,
    #[serde(default)]
    pub commit: Option<String>,
    #[serde(default)]
    pub commit_message: Option<String>,
    #[serde(default)]
    pub note: String,
}

/// One live PR preview deployment (`DEP-04`).
#[derive(Clone, Serialize, Deserialize)]
pub struct PreviewRecord {
    pub pr_number: u32,
    pub domain: String,
    pub container: String,
    pub port: u16,
    pub image: String,
    pub created_epoch: u64,
    #[serde(default)]
    pub sha: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct DeployPipeline {
    pub id: String,
    pub name: String,
    pub repo_url: String,
    pub branch: String,
    pub compose_file: String,
    pub webhook_secret: String,
    #[serde(default)]
    pub target_type: String,
    #[serde(default)]
    pub env_vars: String,
    #[serde(default)]
    pub app_port: u16,
    #[serde(default)]
    pub build_command: String,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub dockerfile: String,
    #[serde(default)]
    pub health_path: String,
    #[serde(default)]
    pub auto_publish: bool,
    /// Zero-downtime blue/green swap for dockerfile deploys with a domain
    /// (`DEP-05`): build → start beside current → health-probe → flip the
    /// nginx upstream → drain the old container.
    #[serde(default)]
    pub blue_green: bool,
    /// PR preview deployments (`DEP-04`): ephemeral per-PR containers at
    /// `pr-<n>.<preview_base_domain>` (falls back to the pipeline domain).
    #[serde(default)]
    pub preview_enabled: bool,
    #[serde(default)]
    pub preview_base_domain: String,
    #[serde(default)]
    pub previews: Vec<PreviewRecord>,
    #[serde(default)]
    pub generated_dockerfile: Option<String>,
    #[serde(default)]
    pub prev_image_tag: Option<String>,
    #[serde(default)]
    pub prev_commit: Option<String>,
    #[serde(default)]
    pub prev_deployed_epoch: Option<u64>,
    #[serde(default)]
    pub history: Vec<DeployRun>,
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
    #[serde(default)]
    pub target_type: Option<String>,
    #[serde(default)]
    pub env_vars: Option<String>,
    #[serde(default)]
    pub app_port: Option<u16>,
    #[serde(default)]
    pub build_command: Option<String>,
    #[serde(default)]
    pub domain: Option<String>,
    #[serde(default)]
    pub dockerfile: Option<String>,
    #[serde(default)]
    pub health_path: Option<String>,
    #[serde(default)]
    pub auto_publish: Option<bool>,
    #[serde(default)]
    pub blue_green: Option<bool>,
    #[serde(default)]
    pub preview_enabled: Option<bool>,
    #[serde(default)]
    pub preview_base_domain: Option<String>,
    #[serde(default)]
    pub generated_dockerfile: Option<String>,
}

#[derive(Deserialize)]
pub struct DetectDeployRequest {
    pub repo_url: String,
    #[serde(default)]
    pub branch: Option<String>,
}

fn push_history(history: &mut Vec<DeployRun>, run: DeployRun) {
    history.insert(0, run);
    if history.len() > 10 {
        history.truncate(10);
    }
}

pub fn valid_target_type(t: &str) -> bool {
    matches!(
        t.trim().to_ascii_lowercase().as_str(),
        "compose" | "dockerfile" | "static"
    )
}

fn target_of(p: &DeployPipeline) -> String {
    let t = p.target_type.trim().to_ascii_lowercase();
    if t.is_empty() {
        "compose".to_string()
    } else {
        t
    }
}

fn site_slug(name: &str, fallback: &str) -> String {
    let slug: String = name
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        fallback.to_string()
    } else {
        slug
    }
}

use crate::core::time::now_secs;

pub fn verify_github_signature(secret: &str, payload: &[u8], header_sig: &str) -> bool {
    let Some(sig_hex) = header_sig.strip_prefix("sha256=") else {
        return false;
    };
    let Ok(mut mac) = HmacSha256::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(payload);
    let expected = hex::encode(mac.finalize().into_bytes());
    crate::features::identity::auth::constant_time_eq(
        expected.as_bytes(),
        sig_hex.trim().as_bytes(),
    )
}

fn load_pipelines() -> Vec<DeployPipeline> {
    crate::store::state_db::load("deploys", &deploys_path()).unwrap_or_default()
}

/// Serializes load-modify-save cycles for pipeline results. Concurrent
/// deploy tasks previously snapshot the whole file at spawn and saved it at
/// completion — the last writer silently erased every other pipeline's
/// result (lost-update race).
fn pipelines_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

/// Persist one pipeline's post-run state without clobbering other pipelines
/// that finished (or were created) while this deploy was running.
fn persist_pipeline_result(updated: &DeployPipeline) {
    let _guard = pipelines_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut list = load_pipelines();
    if let Some(pos) = list.iter().position(|p| p.id == updated.id) {
        list[pos] = updated.clone();
        let _ = save_pipelines(&list);
    }
}

fn save_pipelines(list: &[DeployPipeline]) -> Result<(), String> {
    crate::store::state_db::save("deploys", &deploys_path(), &list.to_vec())
}

/// Run a command, streaming its stdout/stderr line-by-line into `log` (and
/// to the live SSE channel when `live_id` is set). The previous
/// `cmd.output()` implementation buffered everything until exit, so the
/// "live" build log stayed frozen for the whole build and multi-MB docker
/// output was held in memory twice.
#[allow(clippy::too_many_arguments)]
async fn run_logged(
    log: &mut String,
    label: &str,
    program: &str,
    args: &[String],
    cwd: Option<&str>,
    timeout_secs: u64,
    live_id: Option<&str>,
) -> bool {
    use tokio::io::AsyncReadExt;

    fn spawn_reader<R>(reader: R, tx: tokio::sync::mpsc::UnboundedSender<String>)
    where
        R: tokio::io::AsyncRead + Unpin + Send + 'static,
    {
        tokio::spawn(async move {
            let mut reader = tokio::io::BufReader::new(reader);
            let mut buf = [0u8; 8192];
            let mut partial = String::new();
            loop {
                match reader.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        partial.push_str(&String::from_utf8_lossy(&buf[..n]));
                        while let Some(pos) = partial.find('\n') {
                            let line: String = partial.drain(..=pos).collect();
                            let line = line.trim_end_matches(['\n', '\r']).to_string();
                            if tx.send(line).is_err() {
                                return;
                            }
                        }
                    }
                }
            }
            let tail = partial.trim_end_matches(['\n', '\r']);
            if !tail.is_empty() {
                let _ = tx.send(tail.to_string());
            }
        });
    }

    log.push_str(&format!("\n--- {label} ---\n"));
    if let Some(id) = live_id {
        push_live_chunk(id, &format!("--- {label} ---"));
    }
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .kill_on_drop(true)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            log.push_str(&format!("\n--- {label} failed to start: {e}\n"));
            return false;
        }
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    if let Some(out) = child.stdout.take() {
        spawn_reader(out, tx.clone());
    }
    if let Some(err) = child.stderr.take() {
        spawn_reader(err, tx.clone());
    }
    drop(tx);

    let collect = async {
        while let Some(line) = rx.recv().await {
            log.push_str(&line);
            log.push('\n');
            if log.len() > 512 * 1024 {
                let mut cut = log.len() - 512 * 1024;
                while cut < log.len() && !log.is_char_boundary(cut) {
                    cut += 1;
                }
                log.drain(..cut);
            }
            if let Some(id) = live_id {
                push_live_chunk(id, &line);
            }
        }
        child.wait().await
    };
    match tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), collect).await {
        Ok(Ok(status)) => status.success(),
        Ok(Err(e)) => {
            log.push_str(&format!("\n--- {label} failed: {e}\n"));
            false
        }
        Err(_) => {
            let msg = format!("\n--- {label} timed out after {timeout_secs}s\n");
            log.push_str(&msg);
            if let Some(id) = live_id {
                push_live_chunk(id, msg.trim());
            }
            let _ = child.kill().await;
            false
        }
    }
}

async fn probe_http_health(port: u16, health_path: &str, log: &mut String) -> bool {
    let path = if health_path.trim().is_empty() {
        "/"
    } else if health_path.starts_with('/') {
        health_path.trim()
    } else {
        return true;
    };
    let url = format!("http://127.0.0.1:{port}{path}");
    for _ in 0..10 {
        let ok = tokio::process::Command::new("curl")
            .args(["-fsS", "--max-time", "2", "-o", "/dev/null", &url])
            .status()
            .await
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            log.push_str(&format!("\n--- health check passed: {url}\n"));
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    }
    log.push_str(&format!(
        "\n--- health check warning: {url} did not respond 2xx within 20s\n"
    ));
    false
}

async fn read_git_head(dir: &str) -> Option<String> {
    let out = tokio::process::Command::new("git")
        .args(["-C", dir, "rev-parse", "--short", "HEAD"])
        .output()
        .await
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let sha = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if sha.is_empty() {
        None
    } else {
        Some(sha)
    }
}

async fn read_git_head_message(dir: &str) -> Option<String> {
    let out = tokio::process::Command::new("git")
        .args(["-C", dir, "log", "-1", "--pretty=%s"])
        .output()
        .await
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let msg = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if msg.is_empty() {
        None
    } else {
        // Char-based truncation: byte-slicing panics when a multi-byte
        // character straddles byte 140, killing the deploy task.
        Some(msg.chars().take(140).collect())
    }
}

/// Per-pipeline env file, kept *outside* the checkout: writing `.env` into
/// the repo dirties the worktree and makes `git pull --ff-only` fail
/// whenever upstream touches `.env` (or any tracked path we overwrote).
fn pipeline_env_path(id: &str) -> std::path::PathBuf {
    deploy_base_dir().join(format!("{id}-pipeline.env"))
}

/// `git -c core.sshCommand=...` prefix using the pipeline's deploy key
/// (empty for plain https clones). Shared by main and preview deploys.
pub fn ssh_prefix_for(id: &str) -> Vec<String> {
    let key_path = deploy_key_path(id);
    if key_path.exists() {
        vec![
            "-c".to_string(),
            format!(
                "core.sshCommand=ssh -i {} -o StrictHostKeyChecking=accept-new -o IdentitiesOnly=yes",
                key_path.to_string_lossy()
            ),
        ]
    } else {
        Vec::new()
    }
}

fn deploy_key_path(id: &str) -> std::path::PathBuf {
    crate::platform::paths::config_dir()
        .join("deploy-keys")
        .join(format!("id_ed25519_{id}"))
}

fn valid_deploy_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

/// Returns the public SSH deploy key for a pipeline if generated (`DEP-03`).
pub async fn get_deploy_key(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    if !valid_deploy_id(&id) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid pipeline id" })),
        )
            .into_response();
    }
    let pub_path = deploy_key_path(&id).with_extension("pub");
    if let Ok(pub_key) = fs::read_to_string(&pub_path) {
        return (
            StatusCode::OK,
            Json(serde_json::json!({ "has_key": true, "public_key": pub_key.trim() })),
        )
            .into_response();
    }
    (
        StatusCode::OK,
        Json(serde_json::json!({ "has_key": false, "public_key": "" })),
    )
        .into_response()
}

/// Generates a per-project ed25519 SSH deploy key (`DEP-03`).
pub async fn generate_deploy_key(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    if !valid_deploy_id(&id) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid pipeline id" })),
        )
            .into_response();
    }
    let key_path = deploy_key_path(&id);
    if let Some(parent) = key_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::remove_file(&key_path);
    let _ = fs::remove_file(key_path.with_extension("pub"));
    let kp_str = key_path.to_string_lossy().to_string();
    let comment = format!("carbon-deploy-{id}");
    let out = tokio::task::spawn_blocking(move || {
        std::process::Command::new("ssh-keygen")
            .args(["-t", "ed25519", "-N", "", "-C", &comment, "-f", &kp_str])
            .output()
    })
    .await;
    match out {
        Ok(Ok(o)) if o.status.success() => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&key_path, fs::Permissions::from_mode(0o600));
            }
            let pub_key = fs::read_to_string(key_path.with_extension("pub"))
                .unwrap_or_default()
                .trim()
                .to_string();
            crate::features::observability::activity::record(
                "deploy.key",
                &format!("generated ed25519 deploy key for {id}"),
                "ok",
            );
            (
                StatusCode::CREATED,
                Json(serde_json::json!({ "ok": true, "public_key": pub_key })),
            )
                .into_response()
        }
        Ok(Ok(o)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": String::from_utf8_lossy(&o.stderr).trim() })),
        )
            .into_response(),
        _ => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "ssh-keygen is unavailable on this host" })),
        )
            .into_response(),
    }
}

/// Deletes a per-project SSH deploy key (`DEP-03`).
pub async fn delete_deploy_key(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    if !valid_deploy_id(&id) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid pipeline id" })),
        )
            .into_response();
    }
    let key_path = deploy_key_path(&id);
    let _ = fs::remove_file(&key_path);
    let _ = fs::remove_file(key_path.with_extension("pub"));
    (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response()
}

async fn run_pipeline(p: &mut DeployPipeline) {
    let started = now_secs();
    let dir = format!("{}/{}", deploy_base_dir().display(), p.id);
    let previous_head = read_git_head(&dir).await;
    let mut log = String::new();
    // Append a note to the saved log *and* the live stream.
    macro_rules! note {
        ($msg:expr) => {{
            let text = $msg.to_string();
            log.push_str(&text);
            push_live_chunk(&p.id, text.trim());
        }};
    }
    push_live_chunk(
        &p.id,
        &format!("==> Starting deploy for {} ({})", p.name, p.branch),
    );
    let ssh_prefix: Vec<String> = ssh_prefix_for(&p.id);
    let cloned = if !Path::new(&dir).join(".git").exists() {
        let _ = fs::create_dir_all(deploy_base_dir());
        // A previous failed clone can leave a non-empty dir without .git,
        // which would make every later clone fail ("already exists").
        if Path::new(&dir).exists() {
            let _ = fs::remove_dir_all(&dir);
        }
        let mut args = ssh_prefix.clone();
        args.extend([
            "clone".to_string(),
            "--branch".to_string(),
            p.branch.clone(),
            "--single-branch".to_string(),
            p.repo_url.clone(),
            dir.clone(),
        ]);
        let first = run_logged(&mut log, "git clone", "git", &args, None, 600, Some(&p.id)).await;
        if first {
            true
        } else {
            // The configured branch may not exist (e.g. wizard default
            // `main` on a `master`-default repo). Retry with the repo's
            // default branch instead of failing every deploy forever.
            note!(format!(
                "\n--- clone of branch '{}' failed; retrying with the repository's default branch\n",
                p.branch
            ));
            let _ = fs::remove_dir_all(&dir);
            let mut args2 = ssh_prefix.clone();
            args2.extend(["clone".to_string(), p.repo_url.clone(), dir.clone()]);
            let second = run_logged(
                &mut log,
                "git clone (default branch)",
                "git",
                &args2,
                None,
                600,
                Some(&p.id),
            )
            .await;
            if second {
                let mut co = ssh_prefix.clone();
                co.extend([
                    "-C".to_string(),
                    dir.clone(),
                    "checkout".to_string(),
                    p.branch.clone(),
                ]);
                let checked = run_logged(
                    &mut log,
                    "git checkout branch",
                    "git",
                    &co,
                    None,
                    120,
                    Some(&p.id),
                )
                .await;
                if !checked {
                    note!(format!(
                        "\n--- branch '{}' not found; deploying the default branch instead\n",
                        p.branch
                    ));
                }
            }
            second
        }
    } else {
        // Converge the checkout to the exact remote branch state via
        // fetch + reset --hard. `pull --ff-only` silently keeps a stale
        // local HEAD when upstream is rewound ("Already up to date") and
        // fails forever after a force-push; a deploy pipeline must always
        // build precisely what the branch points at right now.
        let mut fetch = ssh_prefix.clone();
        fetch.extend([
            "-C".to_string(),
            dir.clone(),
            "fetch".to_string(),
            "origin".to_string(),
            p.branch.clone(),
        ]);
        let fetched =
            run_logged(&mut log, "git fetch", "git", &fetch, None, 600, Some(&p.id)).await;
        let reset_target: Option<&str> = if fetched {
            Some("FETCH_HEAD")
        } else {
            note!(format!(
                "\n--- fetch of branch '{}' failed; falling back to origin/HEAD\n",
                p.branch
            ));
            let mut fetch_all = ssh_prefix.clone();
            fetch_all.extend([
                "-C".to_string(),
                dir.clone(),
                "fetch".to_string(),
                "origin".to_string(),
            ]);
            let fetched_all = run_logged(
                &mut log,
                "git fetch (all)",
                "git",
                &fetch_all,
                None,
                600,
                Some(&p.id),
            )
            .await;
            if fetched_all {
                Some("origin/HEAD")
            } else {
                None
            }
        };
        match reset_target {
            Some(target) => {
                let mut reset = ssh_prefix.clone();
                reset.extend([
                    "-C".to_string(),
                    dir.clone(),
                    "reset".to_string(),
                    "--hard".to_string(),
                    target.to_string(),
                ]);
                run_logged(
                    &mut log,
                    "git reset --hard",
                    "git",
                    &reset,
                    None,
                    120,
                    Some(&p.id),
                )
                .await
            }
            None => false,
        }
    };

    let target = target_of(p);
    let mut ok = cloned;

    // Optional build step (dockerfile/static targets): operators run their
    // own build (npm run build, etc.) inside the checkout.
    if ok && !p.build_command.trim().is_empty() && target != "compose" {
        ok = run_logged(
            &mut log,
            "build command",
            "sh",
            &["-c".to_string(), p.build_command.clone()],
            Some(&dir),
            900,
            Some(&p.id),
        )
        .await;
    }

    // Per-pipeline env: written next to (not inside) the checkout, 0600,
    // injected via --env-file / docker run. Values never appear in argv/logs.
    let env_file = pipeline_env_path(&p.id);
    if ok && !p.env_vars.trim().is_empty() {
        match crate::features::containers::validate_env_content(&p.env_vars) {
            Ok(_) => {
                let mut content = p.env_vars.clone();
                if !content.ends_with('\n') {
                    content.push('\n');
                }
                if let Err(e) = crate::platform::paths::atomic_write(&env_file, content) {
                    note!(format!("\n--- failed to write pipeline .env: {e}\n"));
                    ok = false;
                }
            }
            Err(e) => {
                note!(format!("\n--- invalid pipeline env: {e}\n"));
                ok = false;
            }
        }
    }

    // Set when blue/green already flipped the upstream (DEP-05) so the
    // generic auto-publish below doesn't repoint it at the old port.
    let mut bg_active_port: Option<u16> = None;
    let deploy_ok = if ok {
        match target.as_str() {
            "dockerfile" => {
                let image = format!("carbon-deploy-{}:latest", p.id);
                let prev_image = format!("carbon-deploy-{}:prev", p.id);
                // `create_deploy` defaults dockerfile to "Dockerfile" when the
                // wizard sends none, so "requested file exists" — not
                // "requested is non-empty" — decides. Previously a detected
                // Node/Python/Go repo (no Dockerfile, generated one present)
                // still built `-f Dockerfile` and failed every deploy.
                let requested = p.dockerfile.trim();
                let dockerfile =
                    if !requested.is_empty() && Path::new(&dir).join(requested).exists() {
                        requested.to_string()
                    } else if requested.is_empty() && Path::new(&dir).join("Dockerfile").exists() {
                        "Dockerfile".to_string()
                    } else if let Some(ref gen_df) = p.generated_dockerfile {
                        if requested.is_empty() || requested == "Dockerfile" {
                            let target_df = Path::new(&dir).join("Dockerfile.carbon");
                            let _ = crate::platform::paths::atomic_write(&target_df, gen_df);
                            note!("\n--- wrote generated Dockerfile.carbon\n");
                            "Dockerfile.carbon".to_string()
                        } else {
                            requested.to_string()
                        }
                    } else if requested.is_empty() {
                        "Dockerfile".to_string()
                    } else {
                        requested.to_string()
                    };
                // Retain the currently-running image as `:prev` for 1-click rollback.
                let tagged_prev = tokio::process::Command::new("docker")
                    .args(["tag", &image, &prev_image])
                    .status()
                    .await
                    .map(|s| s.success())
                    .unwrap_or(false);
                if tagged_prev {
                    p.prev_image_tag = Some(prev_image.clone());
                    p.prev_deployed_epoch = p.last_deploy_epoch;
                }
                if !valid_relative_deploy_path(&dockerfile) {
                    note!("\n--- dockerfile path escapes the repo checkout; refusing to build\n");
                }
                let built = if valid_relative_deploy_path(&dockerfile) {
                    run_logged(
                        &mut log,
                        "docker build",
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
                        Some(&p.id),
                    )
                    .await
                } else {
                    false
                };
                if !built {
                    false
                } else if p.blue_green
                    && !p.domain.trim().is_empty()
                    && container_is_running(&format!("carbon-{}", p.id)).await
                {
                    // ---- Blue/green swap (DEP-05) ----
                    let cname = format!("carbon-{}", p.id);
                    let bg_name = format!("{cname}-bg");
                    let port = if p.app_port == 0 { 80 } else { p.app_port };
                    let current_port = container_published_port(&cname, port).await.unwrap_or(port);
                    let new_port = alternate_port(current_port, port);
                    let bg_image = format!("carbon-deploy-{}:bg-{}", p.id, started);
                    let tagged = run_logged(
                        &mut log,
                        "docker tag bg image",
                        "docker",
                        &["tag".to_string(), image.clone(), bg_image.clone()],
                        None,
                        60,
                        Some(&p.id),
                    )
                    .await;
                    let _ = run_logged(
                        &mut log,
                        "docker rm stale bg",
                        "docker",
                        &["rm".to_string(), "-f".to_string(), bg_name.clone()],
                        None,
                        60,
                        Some(&p.id),
                    )
                    .await;
                    let mut bg_args = vec![
                        "run".to_string(),
                        "-d".to_string(),
                        "--name".to_string(),
                        bg_name.clone(),
                        "--restart".to_string(),
                        "unless-stopped".to_string(),
                        "-p".to_string(),
                        format!("127.0.0.1:{new_port}:{port}"),
                    ];
                    if env_file.exists() {
                        bg_args.push("--env-file".to_string());
                        bg_args.push(env_file.to_string_lossy().into_owned());
                    }
                    bg_args.push(bg_image.clone());
                    let bg_started = tagged
                        && run_logged(
                            &mut log,
                            "docker run bg",
                            "docker",
                            &bg_args,
                            None,
                            120,
                            Some(&p.id),
                        )
                        .await;
                    let healthy =
                        bg_started && probe_http_health(new_port, &p.health_path, &mut log).await;
                    if !healthy {
                        note!("\n--- blue/green aborted: new version unhealthy; old version keeps serving\n");
                        let _ = run_logged(
                            &mut log,
                            "docker rm failed bg",
                            "docker",
                            &["rm".to_string(), "-f".to_string(), bg_name.clone()],
                            None,
                            60,
                            Some(&p.id),
                        )
                        .await;
                        false
                    } else if !publish_pipeline_upstream(p, new_port).await {
                        note!("\n--- blue/green aborted: upstream switch failed; old version keeps serving\n");
                        let _ = run_logged(
                            &mut log,
                            "docker rm failed bg",
                            "docker",
                            &["rm".to_string(), "-f".to_string(), bg_name.clone()],
                            None,
                            60,
                            Some(&p.id),
                        )
                        .await;
                        false
                    } else {
                        // Upstream flipped: drain + remove the old container,
                        // promote bg under the canonical name.
                        let _ = run_logged(
                            &mut log,
                            "docker stop old",
                            "docker",
                            &["stop".to_string(), cname.clone()],
                            None,
                            120,
                            Some(&p.id),
                        )
                        .await;
                        let _ = run_logged(
                            &mut log,
                            "docker rm old",
                            "docker",
                            &["rm".to_string(), cname.clone()],
                            None,
                            60,
                            Some(&p.id),
                        )
                        .await;
                        let _ = run_logged(
                            &mut log,
                            "docker rename bg",
                            "docker",
                            &["rename".to_string(), bg_name.clone(), cname.clone()],
                            None,
                            60,
                            Some(&p.id),
                        )
                        .await;
                        note!(format!(
                            "\n--- blue/green complete: {} now served from port {} (was {})\n",
                            p.domain, new_port, current_port
                        ));
                        bg_active_port = Some(new_port);
                        true
                    }
                } else {
                    let cname = format!("carbon-{}", p.id);
                    let _ = run_logged(
                        &mut log,
                        "docker rm previous",
                        "docker",
                        &["rm".to_string(), "-f".to_string(), cname.clone()],
                        None,
                        60,
                        Some(&p.id),
                    )
                    .await;
                    let port = if p.app_port == 0 { 80 } else { p.app_port };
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
                    let started_ok = run_logged(
                        &mut log,
                        "docker run",
                        "docker",
                        &run_args,
                        None,
                        120,
                        Some(&p.id),
                    )
                    .await;
                    if started_ok {
                        let _ = probe_http_health(port, &p.health_path, &mut log).await;
                        // First blue/green deploy (no prior container to
                        // swap against): publish the upstream on the app
                        // port so the next deploy has a site to flip.
                        if p.blue_green
                            && !p.domain.trim().is_empty()
                            && publish_pipeline_upstream(p, port).await
                        {
                            bg_active_port = Some(port);
                            note!(format!(
                                "\n--- blue/green: published {} -> 127.0.0.1:{port} (first deploy)\n",
                                p.domain
                            ));
                        }
                    }
                    started_ok
                }
            }
            "static" => {
                let domain = p.domain.trim().to_ascii_lowercase();
                if domain.is_empty() || !crate::features::sites::vhosts::is_valid_domain(&domain) {
                    note!("\n--- static target requires a valid pipeline domain\n");
                    false
                } else {
                    let dist = Path::new(&dir).join("dist");
                    let docroot = if dist.is_dir() {
                        dist
                    } else {
                        Path::new(&dir).to_path_buf()
                    };
                    match crate::features::sites::vhosts::upsert_static_site(
                        &site_slug(&p.name, &p.id),
                        vec![domain],
                        &docroot.to_string_lossy(),
                    )
                    .await
                    {
                        Ok(_) => {
                            note!("\n--- static site updated\n");
                            true
                        }
                        Err(e) => {
                            note!(format!("\n--- static site update failed: {e}\n"));
                            false
                        }
                    }
                }
            }
            _ => {
                // compose (default, backward compatible)
                if !valid_relative_deploy_path(&p.compose_file) {
                    note!("\n--- compose_file escapes the repo checkout; refusing to deploy\n");
                    false
                } else {
                    let compose = Path::new(&dir).join(&p.compose_file);
                    let mut args = vec![
                        "compose".to_string(),
                        "-f".to_string(),
                        compose.to_string_lossy().into_owned(),
                    ];
                    if env_file.exists() {
                        args.push("--env-file".to_string());
                        args.push(env_file.to_string_lossy().into_owned());
                    }
                    args.push("up".to_string());
                    args.push("-d".to_string());
                    args.push("--build".to_string());
                    run_logged(
                        &mut log,
                        "docker compose",
                        "docker",
                        &args,
                        None,
                        900,
                        Some(&p.id),
                    )
                    .await
                }
            }
        }
    } else {
        false
    };

    if deploy_ok && p.auto_publish && bg_active_port.is_none() && !p.domain.trim().is_empty() {
        let port = if p.app_port == 0 { 80 } else { p.app_port };
        if publish_pipeline_upstream(p, port).await {
            note!(format!("\n--- auto-published {}\n", p.domain));
        } else {
            note!(format!(
                "\n--- auto-publish warning: {} publishing failed\n",
                p.domain
            ));
        }
    }

    let current_head = if cloned {
        read_git_head(&dir).await
    } else {
        None
    };
    let commit_message = if cloned {
        read_git_head_message(&dir).await
    } else {
        None
    };
    if deploy_ok && previous_head.is_some() && previous_head != current_head {
        p.prev_commit = previous_head;
    }

    if log.len() > 16384 {
        // Keep the tail: the failure reason is at the end of a long build.
        let mut cut = log.len() - 16384;
        while cut < log.len() && !log.is_char_boundary(cut) {
            cut += 1;
        }
        log.drain(..cut);
    }
    let finished = now_secs();
    let status = if deploy_ok {
        "success".to_string()
    } else {
        "failed".to_string()
    };
    push_history(
        &mut p.history,
        DeployRun {
            status: status.clone(),
            started_epoch: started,
            duration_secs: finished.saturating_sub(started),
            commit: current_head,
            commit_message,
            note: if deploy_ok {
                "deploy succeeded".to_string()
            } else {
                "deploy failed".to_string()
            },
        },
    );
    // Lines were already streamed (and buffered for replay) by run_logged;
    // pushing the whole log again here duplicated every line for viewers.
    push_live_chunk(
        &p.id,
        &format!(
            "==> Deploy {} in {}s",
            status,
            finished.saturating_sub(started)
        ),
    );
    p.last_deploy_epoch = Some(finished);
    p.last_status = Some(status);
    p.last_log = Some(log);
}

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
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "valid https:// or git@ repo URL required" })),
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
        Ok((false, _, stderr)) => (
            StatusCode::BAD_GATEWAY,
            Json(
                serde_json::json!({ "error": format!("git ls-remote failed: {}", stderr.trim()) }),
            ),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn create_deploy(Json(req): Json<CreateDeployRequest>) -> impl IntoResponse {
    let name = req.name.trim().to_string();
    let repo_url = req.repo_url.trim().to_string();
    if name.is_empty() || (!repo_url.starts_with("https://") && !repo_url.starts_with("git@")) {
        return (
            StatusCode::BAD_REQUEST,
            Json(
                serde_json::json!({ "error": "valid name and https:// or git@ repo URL required" }),
            ),
        )
            .into_response();
    }
    let target_type = req
        .target_type
        .clone()
        .unwrap_or_else(|| "compose".to_string())
        .trim()
        .to_ascii_lowercase();
    if !valid_target_type(&target_type) {
        return (
            StatusCode::BAD_REQUEST,
            Json(
                serde_json::json!({ "error": "target_type must be compose, dockerfile or static" }),
            ),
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
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "static target requires a valid domain" })),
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
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "compose_file and dockerfile must be relative paths inside the repo (no leading /, no ..)" })),
        )
            .into_response();
    }
    let env_vars = req.env_vars.clone().unwrap_or_default();
    if !env_vars.trim().is_empty() {
        if let Err(e) = crate::features::containers::validate_env_content(&env_vars) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response();
        }
    }
    let _guard = pipelines_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut list = load_pipelines();
    if list.len() >= 200 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "deploy pipeline limit reached (200)" })),
        )
            .into_response();
    }
    let p = DeployPipeline {
        id: crate::features::identity::auth::random_hex(6),
        name,
        repo_url,
        branch: req
            .branch
            .unwrap_or_else(|| "main".to_string())
            .trim()
            .to_string(),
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
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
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
    let _guard = pipelines_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut list = load_pipelines();
    let Some(pos) = list.iter().position(|p| p.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "pipeline not found" })),
        )
            .into_response();
    };
    // Same validation as create: updates must not smuggle invalid env
    // content, a non-domain host, or a malformed health path past the gate.
    if let Some(env) = req.env_vars.as_ref() {
        if !env.trim().is_empty() {
            if let Err(e) = crate::features::containers::validate_env_content(env) {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": e })),
                )
                    .into_response();
            }
        }
    }
    if let Some(domain) = req.domain.as_ref() {
        let d = domain.trim().to_ascii_lowercase();
        if !d.is_empty() && !crate::features::sites::vhosts::is_valid_domain(&d) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "invalid domain" })),
            )
                .into_response();
        }
    }
    if let Some(hp) = req.health_path.as_ref() {
        let hp = hp.trim();
        if !hp.is_empty() && !hp.starts_with('/') {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "health_path must start with /" })),
            )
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
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn delete_deploy(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let _guard = pipelines_lock().lock().unwrap_or_else(|e| e.into_inner());
    let mut list = load_pipelines();
    let before = list.len();
    list.retain(|p| p.id != id);
    if list.len() == before {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "pipeline not found" })),
        )
            .into_response();
    }
    let _ = save_pipelines(&list);
    (
        StatusCode::OK,
        Json(serde_json::json!({ "status": "deleted" })),
    )
        .into_response()
}

pub async fn trigger_deploy(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut list = load_pipelines();
    let Some(pos) = list.iter().position(|p| p.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "pipeline not found" })),
        )
            .into_response();
    };
    if !try_start_live_build(&id) {
        return build_conflict(&id);
    }
    run_pipeline(&mut list[pos]).await;
    finish_live_build(&id);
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
pub async fn trigger_deploy_async(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let exists = load_pipelines().iter().any(|p| p.id == id);
    if !exists {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "pipeline not found" })),
        )
            .into_response();
    }
    if !try_start_live_build(&id) {
        return build_conflict(&id);
    }
    let build_id = id.clone();
    let handle = tokio::spawn(async move {
        let mut list = load_pipelines();
        if let Some(pos) = list.iter().position(|p| p.id == build_id) {
            run_pipeline(&mut list[pos]).await;
            persist_pipeline_result(&list[pos].clone());
        }
        finish_live_build(&build_id);
    });
    set_live_abort(&id, handle.abort_handle());
    (
        StatusCode::ACCEPTED,
        Json(serde_json::json!({ "ok": true, "id": id, "status": "running" })),
    )
        .into_response()
}

/// Cancels a running async deploy (`DEP-06`).
pub async fn cancel_deploy(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let aborted = {
        let mut map = live_logs().lock().unwrap_or_else(|e| e.into_inner());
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
        return (
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": "No running build for this pipeline" })),
        )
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
pub async fn stream_deploy_logs(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let (buffered, rx, _running) = {
        let map = live_logs().lock().unwrap_or_else(|e| e.into_inner());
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
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "pipeline not found" })),
        )
            .into_response();
    };
    if !list[pos].preview_enabled {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "preview deployments are not enabled on this pipeline" })),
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
            Err(e) => (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response(),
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
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn webhook_deploy(
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> impl IntoResponse {
    let list = load_pipelines();
    let Some(target) = list.iter().find(|p| p.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "pipeline not found" })),
        )
            .into_response();
    };
    let sig = headers
        .get("x-hub-signature-256")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !verify_github_signature(&target.webhook_secret, &body, sig) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "invalid webhook signature" })),
        )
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
    if !try_start_live_build(&id_clone) {
        return build_conflict(&id);
    }
    let handle = tokio::spawn(async move {
        let mut all = load_pipelines();
        if let Some(pos) = all.iter().position(|p| p.id == id_clone) {
            run_pipeline(&mut all[pos]).await;
            persist_pipeline_result(&all[pos].clone());
        }
        finish_live_build(&id_clone);
    });
    set_live_abort(&id, handle.abort_handle());
    (
        StatusCode::ACCEPTED,
        Json(serde_json::json!({ "status": "deploying", "id": id })),
    )
        .into_response()
}

/// Core repo stack detector reused by REST and MCP (`detect_repo_stack`).
pub async fn detect_repo_url(
    repo_url: &str,
    branch: Option<&str>,
) -> Result<crate::features::deploys::detect::StackDetection, String> {
    let url = repo_url.trim().to_string();
    if !url.starts_with("https://") && !url.starts_with("git@") {
        return Err("valid https:// or git@ repo URL required".to_string());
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

/// `POST /api/deploys/detect` — shallow-clone a repo and auto-detect its stack.
pub async fn detect_deploy(Json(req): Json<DetectDeployRequest>) -> impl IntoResponse {
    match detect_repo_url(&req.repo_url, req.branch.as_deref()).await {
        Ok(d) => (StatusCode::OK, Json(serde_json::json!(d))).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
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
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_domain_and_webhook_parsing() {
        assert_eq!(
            preview_domain("app.example.com", 42).as_deref(),
            Some("pr-42.app.example.com")
        );
        assert_eq!(
            preview_domain(" example.com ", 7).as_deref(),
            Some("pr-7.example.com")
        );
        assert_eq!(preview_domain("", 7), None);
        assert_eq!(preview_domain("bad_domain!", 7), None);
        assert_eq!(preview_domain("example.com", 0), None);

        let gh = br#"{"action":"opened","pull_request":{"number":7,"head":{"ref":"feature-x","sha":"abc"}}}"#;
        assert_eq!(
            preview_event_from_webhook(gh),
            Some((7, "opened".to_string(), "feature-x".to_string()))
        );
        let gh_close =
            br#"{"action":"closed","pull_request":{"number":7,"head":{"ref":"feature-x"}}}"#;
        let (_, act, _) = preview_event_from_webhook(gh_close).unwrap();
        assert!(is_preview_close(&act));
        let gl = br#"{"object_attributes":{"iid":12,"action":"update","source_branch":"feat-y"}}"#;
        assert_eq!(
            preview_event_from_webhook(gl),
            Some((12, "synchronize".to_string(), "feat-y".to_string()))
        );
        let gl_close =
            br#"{"object_attributes":{"iid":12,"action":"merge","source_branch":"feat-y"}}"#;
        let (_, act2, _) = preview_event_from_webhook(gl_close).unwrap();
        assert!(is_preview_close(&act2));
        assert_eq!(preview_event_from_webhook(b"{}"), None);
        assert_eq!(preview_event_from_webhook(b"not json"), None);
        assert!(!is_preview_close("opened"));
    }

    #[test]
    fn used_ports_parsing_and_allocation() {
        let ps = "carbon-x 127.0.0.1:18250->18250/tcp, 443/tcp\nweb 0.0.0.0:31000->9000/tcp\n";
        let used = parse_used_ports(ps);
        assert!(used.contains(&18250));
        assert!(used.contains(&31000));
        assert_eq!(allocate_preview_port(&used), Some(31001));
        let empty = std::collections::HashSet::new();
        assert_eq!(allocate_preview_port(&empty), Some(31000));
    }

    #[test]
    fn bg_port_pair_and_alternate_logic() {
        assert_eq!(bg_port_pair(3000), (3000, 13000));
        assert_eq!(bg_port_pair(80), (80, 10080));
        assert_eq!(bg_port_pair(60000), (60000, 50000));
        assert_eq!(alternate_port(3000, 3000), 13000);
        assert_eq!(alternate_port(13000, 3000), 3000);
        // Unknown current port falls back to the primary side.
        assert_eq!(alternate_port(9999, 3000), 3000);
    }

    #[test]
    fn parse_published_port_from_docker_port_output() {
        let out = "127.0.0.1:18250\n[::]:18250\n";
        assert_eq!(parse_published_port(out, 80), None);
        let out = "80/tcp -> 127.0.0.1:18250\n80/tcp -> [::]:18250\n";
        assert_eq!(parse_published_port(out, 80), Some(18250));
        assert_eq!(parse_published_port("", 80), None);
        assert_eq!(
            parse_published_port("3000/tcp -> 0.0.0.0:3000\n", 3000),
            Some(3000)
        );
    }

    #[test]
    fn merge_env_preserves_redacted_secrets() {
        let old = "API_KEY=supersecret\nMODE=prod\nEMPTY_OK=";
        // Edit round-trip of the redacted list must not wipe values.
        assert_eq!(
            merge_preserving_env_values(old, "API_KEY=\nMODE=prod\nEMPTY_OK="),
            old
        );
        // Explicit new values win; new keys are added.
        assert_eq!(
            merge_preserving_env_values(old, "API_KEY=newsecret\nEXTRA=1"),
            "API_KEY=newsecret\nEXTRA=1"
        );
    }

    #[test]
    fn relative_deploy_paths_stay_in_checkout() {
        assert!(valid_relative_deploy_path("compose.yml"));
        assert!(valid_relative_deploy_path("docker/Dockerfile.web"));
        assert!(!valid_relative_deploy_path("/etc/passwd"));
        assert!(!valid_relative_deploy_path("../outside.yml"));
        assert!(!valid_relative_deploy_path("a/../../b"));
        assert!(!valid_relative_deploy_path(""));
    }

    #[test]
    fn history_caps_at_ten_entries() {
        let mut h = Vec::new();
        for i in 0..15 {
            push_history(
                &mut h,
                DeployRun {
                    status: "success".into(),
                    started_epoch: i,
                    duration_secs: 1,
                    commit: None,
                    commit_message: None,
                    note: format!("run {i}"),
                },
            );
        }
        assert_eq!(h.len(), 10);
        assert_eq!(h[0].started_epoch, 14);
    }

    #[test]
    fn live_log_buffer_and_finish_work() {
        let id = "test-live-log-dep01";
        assert!(try_start_live_build(id));
        push_live_chunk(id, "line 1\nline 2");
        finish_live_build(id);
        let map = live_logs().lock().unwrap_or_else(|e| e.into_inner());
        let b = map.get(id).unwrap();
        assert!(!b.running);
        assert_eq!(b.lines, vec!["line 1", "line 2"]);
    }

    #[test]
    fn try_start_live_build_rejects_concurrent_deploy() {
        let id = "test-live-log-concurrent1";
        finish_live_build(id);
        assert!(try_start_live_build(id));
        // Second claim while running is refused (409 at the API layer).
        assert!(!try_start_live_build(id));
        finish_live_build(id);
        // After finishing, a new build may claim the slot again.
        assert!(try_start_live_build(id));
        finish_live_build(id);
    }

    #[test]
    fn deploy_target_validation_and_legacy_defaults() {
        assert!(valid_target_type("compose"));
        assert!(valid_target_type("Dockerfile"));
        assert!(valid_target_type(" static "));
        assert!(!valid_target_type("kubernetes"));
        // Legacy pipelines without the new fields still load and mean compose.
        let legacy = r#"{"id":"x","name":"n","repo_url":"https://example.com/r.git","branch":"main","compose_file":"compose.yml","webhook_secret":"s","last_status":null,"last_deploy_epoch":null,"last_log":null}"#;
        let p: DeployPipeline = serde_json::from_str(legacy).expect("legacy pipeline parses");
        assert_eq!(target_of(&p), "compose");
    }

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
