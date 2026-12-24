use axum::{
    body::Bytes,
    extract::{Path as AxumPath, Query as AxumQuery},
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
    time::{SystemTime, UNIX_EPOCH},
};

type HmacSha256 = Hmac<Sha256>;

fn deploy_base_dir() -> std::path::PathBuf {
    crate::paths::deploy_base_dir()
}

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

async fn run_pipeline(p: &mut DeployPipeline) {
    let dir = format!("{}/{}", deploy_base_dir().display(), p.id);
    let mut log = String::new();
    let cloned = if !Path::new(&dir).join(".git").exists() {
        let _ = fs::create_dir_all(deploy_base_dir());
        run_logged(
            &mut log,
            "git clone",
            "git",
            &[
                "clone".to_string(),
                "--branch".to_string(),
                p.branch.clone(),
                "--single-branch".to_string(),
                p.repo_url.clone(),
                dir.clone(),
            ],
            None,
            600,
        )
        .await
    } else {
        run_logged(
            &mut log,
            "git pull",
            "git",
            &[
                "-C".to_string(),
                dir.clone(),
                "pull".to_string(),
                "--ff-only".to_string(),
                "origin".to_string(),
                p.branch.clone(),
            ],
            None,
            600,
        )
        .await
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
                let dockerfile = if p.dockerfile.trim().is_empty() {
                    "Dockerfile".to_string()
                } else {
                    p.dockerfile.clone()
                };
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
                    run_logged(&mut log, "docker run", "docker", &run_args, None, 120).await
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

    if log.len() > 16384 {
        log.truncate(16384);
    }
    p.last_deploy_epoch = Some(now_secs());
    p.last_status = Some(if deploy_ok {
        "success".to_string()
    } else {
        "failed".to_string()
    });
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
    run_pipeline(&mut list[pos]).await;
    let updated = list[pos].clone();
    let _ = save_pipelines(&list);
    (StatusCode::OK, Json(serde_json::json!(updated))).into_response()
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

#[cfg(test)]
mod tests {
    use super::*;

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
