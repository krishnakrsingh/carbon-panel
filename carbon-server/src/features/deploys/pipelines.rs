use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::{collections::HashMap, fs, sync::Mutex};
use tokio::sync::broadcast;

pub(super) const DONE_SENTINEL: &str = "[CARBON:DONE]";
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
pub(super) async fn publish_pipeline_upstream(p: &DeployPipeline, port: u16) -> bool {
    publish_upstream_for(&p.name, &p.domain, port).await
}

pub(super) async fn publish_upstream_for(name: &str, domain: &str, port: u16) -> bool {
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

pub(super) async fn container_is_running(cname: &str) -> bool {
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

pub(super) async fn container_published_port(cname: &str, container_port: u16) -> Option<u16> {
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

pub(super) struct LiveBuild {
    pub(super) running: bool,
    pub(super) lines: Vec<String>,
    pub(super) tx: broadcast::Sender<String>,
    pub(super) abort: Option<tokio::task::AbortHandle>,
}

/// Shared registry of active live-build SSE log buffers and abort handles,
/// owned by `AppState` and shared with `McpState`.
#[derive(Clone, Default)]
pub struct LiveBuildStore(pub(super) std::sync::Arc<Mutex<HashMap<String, LiveBuild>>>);

impl LiveBuildStore {
    pub(super) fn try_start(&self, id: &str) -> bool {
        let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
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

    pub(super) fn set_abort(&self, id: &str, handle: tokio::task::AbortHandle) {
        let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(build) = map.get_mut(id) {
            build.abort = Some(handle);
        }
    }

    pub(super) fn push_chunk(&self, id: &str, chunk: &str) {
        let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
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

    pub(super) fn finish(&self, id: &str) {
        let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(build) = map.get_mut(id) {
            build.running = false;
            let _ = build.tx.send(DONE_SENTINEL.to_string());
        }
    }
}

pub(super) fn build_conflict(id: &str) -> axum::response::Response<axum::body::Body> {
    crate::core::error::CarbonError::new(
        StatusCode::CONFLICT,
        format!("a deploy is already running for pipeline {id}"),
    )
    .into_response()
}

type HmacSha256 = Hmac<Sha256>;

pub(super) fn deploy_base_dir() -> std::path::PathBuf {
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
    #[serde(default)]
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

pub(super) fn push_history(history: &mut Vec<DeployRun>, run: DeployRun) {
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

pub(super) fn target_of(p: &DeployPipeline) -> String {
    let t = p.target_type.trim().to_ascii_lowercase();
    if t.is_empty() {
        "compose".to_string()
    } else {
        t
    }
}

pub(super) fn site_slug(name: &str, fallback: &str) -> String {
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

pub fn load_pipelines() -> Vec<DeployPipeline> {
    // Secrets (`webhook_secret`, `env_vars`) are encrypted in the stored JSON
    // and decrypted only in memory: API responses go through `redacted_pipeline`.
    let Some(mut raw) =
        crate::store::state_db::load::<serde_json::Value>("deploys", &deploys_path())
    else {
        return Vec::new();
    };
    crate::core::secrets::open_json_paths(
        &mut raw,
        crate::core::secrets::secret_json_pointers("deploys"),
    );
    serde_json::from_value(raw).unwrap_or_default()
}

/// Serializes load-modify-save cycles for pipeline results. Concurrent
/// deploy tasks previously snapshot the whole file at spawn and saved it at
/// completion — the last writer silently erased every other pipeline's
/// result (lost-update race).
pub(super) fn pipelines_lock() -> std::sync::Arc<Mutex<()>> {
    crate::platform::paths::named_lock("deploys-pipelines")
}

/// Persist one pipeline's post-run state without clobbering other pipelines
/// that finished (or were created) while this deploy was running.
pub(super) fn persist_pipeline_result(updated: &DeployPipeline) {
    let _lock = pipelines_lock();
    let _guard = _lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut list = load_pipelines();
    if let Some(pos) = list.iter().position(|p| p.id == updated.id) {
        list[pos] = updated.clone();
        let _ = save_pipelines(&list);
    }
}

pub(super) fn save_pipelines(list: &[DeployPipeline]) -> Result<(), String> {
    let mut raw = serde_json::to_value(list).map_err(|e| e.to_string())?;
    crate::core::secrets::seal_json_paths(
        &mut raw,
        crate::core::secrets::secret_json_pointers("deploys"),
    );
    let bytes = serde_json::to_vec_pretty(&raw).map_err(|e| e.to_string())?;
    crate::store::state_db::save_encoded("deploys", &deploys_path(), &bytes)
}

/// Per-pipeline env file, kept *outside* the checkout: writing `.env` into
/// the repo dirties the worktree and makes `git pull --ff-only` fail
/// whenever upstream touches `.env` (or any tracked path we overwrote).
pub(super) fn pipeline_env_path(id: &str) -> std::path::PathBuf {
    deploy_base_dir().join(format!("{id}-pipeline.env"))
}

/// Compose override that puts the project's default network onto Carbon's
/// shared app network, so services can resolve agent-provisioned DB
/// containers by name.
pub(super) fn pipeline_compose_override_path(id: &str) -> std::path::PathBuf {
    deploy_base_dir().join(format!("{id}-compose.override.yml"))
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
        return crate::core::error::CarbonError::bad_request("invalid pipeline id").into_response();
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
        return crate::core::error::CarbonError::bad_request("invalid pipeline id").into_response();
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
        Ok(Ok(o)) => {
            crate::core::error::CarbonError::internal(String::from_utf8_lossy(&o.stderr).trim())
                .into_response()
        }
        _ => crate::core::error::CarbonError::internal("ssh-keygen is unavailable on this host")
            .into_response(),
    }
}

/// Deletes a per-project SSH deploy key (`DEP-03`).
pub async fn delete_deploy_key(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    if !valid_deploy_id(&id) {
        return crate::core::error::CarbonError::bad_request("invalid pipeline id").into_response();
    }
    let key_path = deploy_key_path(&id);
    let _ = fs::remove_file(&key_path);
    let _ = fs::remove_file(key_path.with_extension("pub"));
    (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response()
}

pub use super::pipelines_handlers::{
    cancel_deploy, create_deploy, delete_deploy, list_branches, list_deploys, stream_deploy_logs,
    trigger_deploy, trigger_deploy_async, update_deploy,
};
#[cfg(test)]
use super::pipelines_handlers::{merge_preserving_env_values, valid_relative_deploy_path};
pub use super::pipelines_preview::{
    detect_deploy, detect_repo_url, rollback_by_id, rollback_deploy, upsert_preview,
    validate_git_branch, validate_repo_url, webhook_deploy,
};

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
        let store = LiveBuildStore::default();
        let id = "test-live-log-dep01";
        assert!(store.try_start(id));
        store.push_chunk(id, "line 1\nline 2");
        store.finish(id);
        let map = store.0.lock().unwrap_or_else(|e| e.into_inner());
        let b = map.get(id).unwrap();
        assert!(!b.running);
        assert_eq!(b.lines, vec!["line 1", "line 2"]);
    }

    #[test]
    fn try_start_live_build_rejects_concurrent_deploy() {
        let store = LiveBuildStore::default();
        let id = "test-live-log-concurrent1";
        store.finish(id);
        assert!(store.try_start(id));
        // Second claim while running is refused (409 at the API layer).
        assert!(!store.try_start(id));
        store.finish(id);
        // After finishing, a new build may claim the slot again.
        assert!(store.try_start(id));
        store.finish(id);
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
