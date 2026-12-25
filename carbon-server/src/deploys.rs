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
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::broadcast;

const DONE_SENTINEL: &str = "[CARBON:DONE]";
const MAX_LIVE_LINES: usize = 500;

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

fn start_live_build(id: &str) {
    let mut map = live_logs().lock().unwrap_or_else(|e| e.into_inner());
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
    crate::paths::deploy_base_dir()
}

/// Path to the persisted deploy pipelines (`<config-dir>/deploys.json`).
fn deploys_path() -> std::path::PathBuf {
    crate::paths::config_file("deploys.json")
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
    crate::paths::atomic_write(&path, json).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

async fn run_logged(
    log: &mut String,
    label: &str,
    program: &str,
    args: &[String],
    cwd: Option<&str>,
    timeout_secs: u64,
) -> bool {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args).kill_on_drop(true);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let out = match tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), cmd.output())
        .await
    {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => {
            log.push_str(&format!("\n--- {label} failed to start: {e}\n"));
            return false;
        }
        Err(_) => {
            log.push_str(&format!("\n--- {label} timed out after {timeout_secs}s\n"));
            return false;
        }
    };
    log.push_str(&format!("\n--- {label} ---\n"));
    log.push_str(&String::from_utf8_lossy(&out.stdout));
    log.push_str(&String::from_utf8_lossy(&out.stderr));
    out.status.success()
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
        Some(if msg.len() > 140 {
            msg[..140].to_string()
        } else {
            msg
        })
    }
}

fn deploy_key_path(id: &str) -> std::path::PathBuf {
    crate::paths::config_dir()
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
            crate::activity::record(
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
    push_live_chunk(
        &p.id,
        &format!("==> Starting deploy for {} ({})", p.name, p.branch),
    );
    let key_path = deploy_key_path(&p.id);
    let ssh_prefix: Vec<String> = if key_path.exists() {
        vec![
            "-c".to_string(),
            format!(
                "core.sshCommand=ssh -i {} -o StrictHostKeyChecking=accept-new -o IdentitiesOnly=yes",
                key_path.to_string_lossy()
            ),
        ]
    } else {
        Vec::new()
    };
    let cloned = if !Path::new(&dir).join(".git").exists() {
        let _ = fs::create_dir_all(deploy_base_dir());
        let mut args = ssh_prefix.clone();
        args.extend([
            "clone".to_string(),
            "--branch".to_string(),
            p.branch.clone(),
            "--single-branch".to_string(),
            p.repo_url.clone(),
            dir.clone(),
        ]);
        run_logged(&mut log, "git clone", "git", &args, None, 600).await
    } else {
        let mut args = ssh_prefix.clone();
        args.extend([
            "-C".to_string(),
            dir.clone(),
            "pull".to_string(),
            "--ff-only".to_string(),
            "origin".to_string(),
            p.branch.clone(),
        ]);
        run_logged(&mut log, "git pull", "git", &args, None, 600).await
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
        )
        .await;
    }

    // Per-pipeline env: written to the checkout as .env (0600) and injected
    // via --env-file / docker run. Values never appear in argv or logs.
    let env_file = Path::new(&dir).join(".env");
    if ok && !p.env_vars.trim().is_empty() {
        match crate::docker::validate_env_content(&p.env_vars) {
            Ok(_) => {
                let mut content = p.env_vars.clone();
                if !content.ends_with('\n') {
                    content.push('\n');
                }
                if let Err(e) = crate::paths::atomic_write(&env_file, content) {
                    log.push_str(&format!("\n--- failed to write pipeline .env: {e}\n"));
                    ok = false;
                }
            }
            Err(e) => {
                log.push_str(&format!("\n--- invalid pipeline env: {e}\n"));
                ok = false;
            }
        }
    }

    let deploy_ok = if ok {
        match target.as_str() {
            "dockerfile" => {
                let image = format!("carbon-deploy-{}:latest", p.id);
                let prev_image = format!("carbon-deploy-{}:prev", p.id);
                let dockerfile = if p.dockerfile.trim().is_empty() {
                    if let Some(ref gen_df) = p.generated_dockerfile {
                        if !Path::new(&dir).join("Dockerfile").exists() {
                            let target_df = Path::new(&dir).join("Dockerfile.carbon");
                            let _ = crate::paths::atomic_write(&target_df, gen_df);
                            log.push_str("\n--- wrote generated Dockerfile.carbon\n");
                            "Dockerfile.carbon".to_string()
                        } else {
                            "Dockerfile".to_string()
                        }
                    } else {
                        "Dockerfile".to_string()
                    }
                } else {
                    p.dockerfile.clone()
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
                let built = run_logged(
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
                )
                .await;
                if !built {
                    false
                } else {
                    let cname = format!("carbon-{}", p.id);
                    let _ = run_logged(
                        &mut log,
                        "docker rm previous",
                        "docker",
                        &["rm".to_string(), "-f".to_string(), cname.clone()],
                        None,
                        60,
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
                    let started_ok =
                        run_logged(&mut log, "docker run", "docker", &run_args, None, 120).await;
                    if started_ok {
                        let _ = probe_http_health(port, &p.health_path, &mut log).await;
                    }
                    started_ok
                }
            }
            "static" => {
                let domain = p.domain.trim().to_ascii_lowercase();
                if domain.is_empty() || !crate::sites::is_valid_domain(&domain) {
                    log.push_str("\n--- static target requires a valid pipeline domain\n");
                    false
                } else {
                    let dist = Path::new(&dir).join("dist");
                    let docroot = if dist.is_dir() {
                        dist
                    } else {
                        Path::new(&dir).to_path_buf()
                    };
                    match crate::sites::upsert_static_site(
                        &site_slug(&p.name, &p.id),
                        vec![domain],
                        &docroot.to_string_lossy(),
                    )
                    .await
                    {
                        Ok(_) => {
                            log.push_str("\n--- static site updated\n");
                            true
                        }
                        Err(e) => {
                            log.push_str(&format!("\n--- static site update failed: {e}\n"));
                            false
                        }
                    }
                }
            }
            _ => {
                // compose (default, backward compatible)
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
                run_logged(&mut log, "docker compose", "docker", &args, None, 900).await
            }
        }
    } else {
        false
    };

    if deploy_ok && p.auto_publish && !p.domain.trim().is_empty() {
        if let Some(auth_state) = crate::profile::global_auth() {
            let port = if p.app_port == 0 { 80 } else { p.app_port };
            let upstream = format!("http://127.0.0.1:{port}");
            let pub_resp = axum::response::IntoResponse::into_response(
                crate::publish::publish_app(
                    axum::extract::State(auth_state),
                    Json(crate::publish::UnifiedPublishRequest {
                        name: p.name.clone(),
                        host: Some(p.domain.clone()),
                        upstream_url: upstream,
                        mode: None,
                        protect_access: None,
                        allow_email: None,
                    }),
                )
                .await,
            );
            if pub_resp.status().is_success() {
                log.push_str(&format!("\n--- auto-published {}\n", p.domain));
            } else {
                log.push_str(&format!(
                    "\n--- auto-publish warning: {} returned {}\n",
                    p.domain,
                    pub_resp.status()
                ));
            }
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
        log.truncate(16384);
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
    push_live_chunk(&p.id, &log);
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

pub async fn list_deploys() -> Json<Vec<DeployPipeline>> {
    // Env values are secrets: list responses carry key names only.
    let redacted: Vec<DeployPipeline> = load_pipelines()
        .into_iter()
        .map(|mut p| {
            if !p.env_vars.trim().is_empty() {
                p.env_vars = crate::docker::parse_env_keys(&p.env_vars)
                    .iter()
                    .map(|k| format!("{k}="))
                    .collect::<Vec<_>>()
                    .join("\n");
            }
            p
        })
        .collect();
    Json(redacted)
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
    match crate::docker::run_bounded(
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
    if target_type == "static" && !crate::sites::is_valid_domain(&domain) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "static target requires a valid domain" })),
        )
            .into_response();
    }
    let env_vars = req.env_vars.clone().unwrap_or_default();
    if !env_vars.trim().is_empty() {
        if let Err(e) = crate::docker::validate_env_content(&env_vars) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response();
        }
    }
    let mut list = load_pipelines();
    let p = DeployPipeline {
        id: crate::auth::random_hex(6),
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
        webhook_secret: crate::auth::random_hex(20),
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
        Ok(_) => (StatusCode::OK, Json(serde_json::json!(p))).into_response(),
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
}

pub async fn update_deploy(
    AxumPath(id): AxumPath<String>,
    Json(req): Json<UpdateDeployRequest>,
) -> impl IntoResponse {
    let mut list = load_pipelines();
    let Some(pos) = list.iter().position(|p| p.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "pipeline not found" })),
        )
            .into_response();
    };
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
        p.env_vars = env;
    }
    if let Some(bc) = req.build_command {
        p.build_command = bc;
    }
    if let Some(ap) = req.auto_publish {
        p.auto_publish = ap;
    }
    let updated = p.clone();
    match save_pipelines(&list) {
        Ok(_) => {
            crate::activity::record(
                "deploys",
                &format!("updated project {}", updated.name),
                "ok",
            );
            (StatusCode::OK, Json(serde_json::json!(updated))).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn delete_deploy(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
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
    start_live_build(&id);
    run_pipeline(&mut list[pos]).await;
    finish_live_build(&id);
    let updated = list[pos].clone();
    let _ = save_pipelines(&list);
    (StatusCode::OK, Json(serde_json::json!(updated))).into_response()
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
    start_live_build(&id);
    let build_id = id.clone();
    let handle = tokio::spawn(async move {
        let mut list = load_pipelines();
        if let Some(pos) = list.iter().position(|p| p.id == build_id) {
            run_pipeline(&mut list[pos]).await;
            let _ = save_pipelines(&list);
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
    let mut list = load_pipelines();
    if let Some(p) = list.iter_mut().find(|p| p.id == id) {
        p.last_status = Some("cancelled".into());
        let _ = save_pipelines(&list);
    }
    (
        StatusCode::OK,
        Json(serde_json::json!({ "ok": true, "id": id, "status": "cancelled" })),
    )
        .into_response()
}

/// Streams buffered + live deploy log lines over Server-Sent Events (`DEP-01`).
pub async fn stream_deploy_logs(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let (buffered, rx, running) = {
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

    let s = stream::unfold(
        (buffered.into_iter(), rx, !running),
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
    let id_clone = id.clone();
    tokio::spawn(async move {
        let mut all = load_pipelines();
        if let Some(pos) = all.iter().position(|p| p.id == id_clone) {
            run_pipeline(&mut all[pos]).await;
            let _ = save_pipelines(&all);
        }
    });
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
) -> Result<crate::detect::StackDetection, String> {
    let url = repo_url.trim().to_string();
    if !url.starts_with("https://") && !url.starts_with("git@") {
        return Err("valid https:// or git@ repo URL required".to_string());
    }
    let tmp = std::env::temp_dir().join(format!("carbon-detect-{}", crate::auth::random_hex(6)));
    let _ = fs::remove_dir_all(&tmp);
    let mut args = vec!["clone".to_string(), "--depth".to_string(), "1".to_string()];
    if let Some(b) = branch.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--branch".to_string());
        args.push(b.to_string());
    }
    args.push(url);
    args.push(tmp.to_string_lossy().into_owned());
    let mut log = String::new();
    let ok = run_logged(&mut log, "git clone --depth 1", "git", &args, None, 120).await;
    if !ok {
        let _ = fs::remove_dir_all(&tmp);
        return Err(format!("failed to clone repository: {}", log.trim()));
    }
    let detection = crate::detect::detect_repo(&tmp);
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
    )
    .await;
    let env_file = Path::new(&deploy_base_dir()).join(id).join(".env");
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
    save_pipelines(&list)?;
    crate::activity::record("deploy.rollback", &updated.name, "ok");
    Ok(updated)
}

/// `POST /api/deploys/{id}/rollback` — roll back to the previous retained image.
pub async fn rollback_deploy(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    match rollback_by_id(&id).await {
        Ok(p) => (StatusCode::OK, Json(serde_json::json!(p))).into_response(),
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
        start_live_build(id);
        push_live_chunk(id, "line 1\nline 2");
        finish_live_build(id);
        let map = live_logs().lock().unwrap_or_else(|e| e.into_inner());
        let b = map.get(id).unwrap();
        assert!(!b.running);
        assert_eq!(b.lines, vec!["line 1", "line 2"]);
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
