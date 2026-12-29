//! Compose stacks: deploy from YAML, stack list/delete/action, write-only `.env` handling, YAML editor updates, publish-to-site.

use crate::core::exec::run_bounded;
use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct ComposeDeployRequest {
    pub name: String,
    pub yaml: String,
}

pub async fn compose_deploy(Json(body): Json<ComposeDeployRequest>) -> impl IntoResponse {
    let name = body.name.trim().to_ascii_lowercase();
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid stack name" })),
        )
            .into_response();
    }
    let dir = format!("{}/{name}", crate::platform::paths::compose_dir().display());
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }
    let file = format!("{dir}/compose.yml");
    if let Err(e) =
        crate::platform::paths::atomic_write(std::path::Path::new(&file), body.yaml.as_bytes())
    {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }
    let mut compose_args = vec!["compose".to_string(), "-f".to_string(), file.clone()];
    let env_path = format!("{dir}/.env");
    if std::path::Path::new(&env_path).exists() {
        compose_args.push("--env-file".to_string());
        compose_args.push(env_path);
    }
    compose_args.push("up".to_string());
    compose_args.push("-d".to_string());
    match run_bounded("docker", &compose_args, 900).await {
        Ok((true, stdout, _)) => {
            crate::features::observability::activity::record(
                "compose",
                &format!("deployed stack {name}"),
                "ok",
            );
            (
                StatusCode::OK,
                Json(serde_json::json!({ "status": "deployed", "name": name, "output": stdout })),
            )
                .into_response()
        }
        Ok((false, _, stderr)) => {
            crate::features::observability::activity::record(
                "compose",
                &format!("deploy failed for {name}"),
                "error",
            );
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": stderr })),
            )
                .into_response()
        }
        Err(e) => {
            crate::features::observability::activity::record(
                "compose",
                &format!("deploy failed for {name}: {e}"),
                "error",
            );
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    }
}

pub async fn list_stacks() -> Json<Vec<serde_json::Value>> {
    let base = crate::platform::paths::compose_dir();
    let mut stacks = Vec::new();
    if let Ok(rd) = std::fs::read_dir(base) {
        for entry in rd.flatten() {
            let p = entry.path();
            if !p.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if name == "deploys" {
                continue;
            }
            let yaml_path = if p.join("compose.yml").exists() {
                p.join("compose.yml")
            } else if p.join("docker-compose.yml").exists() {
                p.join("docker-compose.yml")
            } else {
                continue;
            };
            let yaml = std::fs::read_to_string(&yaml_path).unwrap_or_default();
            let env_file = p.join(".env");
            let env_keys: Vec<String> = if env_file.exists() {
                parse_env_keys(&std::fs::read_to_string(&env_file).unwrap_or_default())
            } else {
                Vec::new()
            };
            stacks.push(serde_json::json!({
                "name": name,
                "path": yaml_path.to_string_lossy(),
                "yaml": yaml,
                "env_keys": env_keys,
            }));
        }
    }
    stacks.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Json(stacks)
}

pub async fn delete_stack(AxumPath(name): AxumPath<String>) -> impl IntoResponse {
    if name.is_empty()
        || name == "deploys"
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid stack name" })),
        )
            .into_response();
    }
    let dir = format!("{}/{name}", crate::platform::paths::compose_dir().display());
    let file = if std::path::Path::new(&format!("{dir}/compose.yml")).exists() {
        format!("{dir}/compose.yml")
    } else {
        format!("{dir}/docker-compose.yml")
    };
    let mut down_args = vec!["compose".to_string(), "-f".to_string(), file.clone()];
    let down_env = format!("{dir}/.env");
    if std::path::Path::new(&down_env).exists() {
        down_args.push("--env-file".to_string());
        down_args.push(down_env);
    }
    down_args.push("down".to_string());
    let _ = run_bounded("docker", &down_args, 300).await;
    let _ = std::fs::remove_dir_all(&dir);
    crate::features::observability::activity::record(
        "compose",
        &format!("removed stack {name}"),
        "ok",
    );
    (
        StatusCode::OK,
        Json(serde_json::json!({ "status": "deleted", "name": name })),
    )
        .into_response()
}

// ---------- Stack env manager + domain publish (APP-09 core / WEB-03 core) ----------

pub fn valid_stack_name(name: &str) -> bool {
    !name.is_empty()
        && name != "deploys"
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn stack_env_path(name: &str) -> std::path::PathBuf {
    crate::platform::paths::compose_dir()
        .join(name)
        .join(".env")
}

/// Variable names in dotenv content (values are never surfaced).
pub fn parse_env_keys(content: &str) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, _)) = line.split_once('=') {
            let key = key.trim();
            if !key.is_empty() && !keys.iter().any(|k| k == key) {
                keys.push(key.to_string());
            }
        }
    }
    keys
}

/// Validate dotenv content: `KEY=value` lines, sane keys, ≤64 KiB.
/// Error messages never echo line content (it may hold secrets). Pure.
pub fn validate_env_content(content: &str) -> Result<Vec<String>, String> {
    if content.len() > 64 * 1024 {
        return Err("env content exceeds 64 KiB".to_string());
    }
    let mut keys: Vec<String> = Vec::new();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, _)) = line.split_once('=') else {
            return Err("invalid env line: expected KEY=value".to_string());
        };
        let key = key.trim();
        let valid = !key.is_empty()
            && key
                .chars()
                .next()
                .map(|c| c.is_ascii_alphabetic() || c == '_')
                .unwrap_or(false)
            && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !valid {
            return Err("invalid env var name".to_string());
        }
        if !keys.iter().any(|k| k == key) {
            keys.push(key.to_string());
        }
    }
    Ok(keys)
}

#[derive(Deserialize)]
pub struct StackEnvBody {
    pub env: String,
}

/// `POST /api/docker/stacks/{name}/env` — write-only secret store for the
/// stack (`.env`, 0600, injected via `--env-file` on compose up/down).
/// Values are never returned by any endpoint.
pub async fn set_stack_env(
    AxumPath(name): AxumPath<String>,
    Json(body): Json<StackEnvBody>,
) -> impl IntoResponse {
    if !valid_stack_name(&name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid stack name" })),
        )
            .into_response();
    }
    // Deliberately no "stack must exist" check: the App Store saves the
    // write-only .env *before* `compose/deploy` writes compose.yml (the
    // YAML's `${VAR:?}` interpolation needs the env present at `up` time).
    // `atomic_write` below creates the stack directory; `compose_deploy`
    // preserves the .env. An env-only directory is not listed as a stack
    // until its compose file lands.
    if body.env.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "env content is empty; refusing to erase existing stack env (type KEY=value lines to replace)" })),
        )
            .into_response();
    }
    let keys = match validate_env_content(&body.env) {
        Ok(k) => k,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    };
    let mut content = body.env.clone();
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    match crate::platform::paths::atomic_write(&stack_env_path(&name), content) {
        Ok(()) => {
            crate::features::observability::activity::record(
                "compose",
                &format!("updated env for stack {name} ({} keys)", keys.len()),
                "ok",
            );
            (
                StatusCode::OK,
                Json(serde_json::json!({ "status": "saved", "name": name, "env_keys": keys })),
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

/// `GET /api/docker/stacks/{name}/env` — key names only, never values.
pub async fn stack_env_keys(AxumPath(name): AxumPath<String>) -> impl IntoResponse {
    if !valid_stack_name(&name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid stack name" })),
        )
            .into_response();
    }
    let path = stack_env_path(&name);
    let keys = if path.exists() {
        parse_env_keys(&std::fs::read_to_string(&path).unwrap_or_default())
    } else {
        Vec::new()
    };
    Json(serde_json::json!({ "name": name, "env_keys": keys })).into_response()
}

#[derive(Deserialize)]
pub struct PublishStackBody {
    pub domain: String,
    pub port: u16,
}

/// `POST /api/docker/stacks/{name}/publish` — put a stack container behind a
/// domain via a Carbon-managed reverse-proxy site (127.0.0.1:port). TLS is
/// issued afterwards from the Sites page (ACME) or via Cloudflare Tunnel.
pub async fn publish_stack_site(
    AxumPath(name): AxumPath<String>,
    Json(body): Json<PublishStackBody>,
) -> impl IntoResponse {
    let domain = body.domain.trim().to_ascii_lowercase();
    if !valid_stack_name(&name)
        || !crate::features::sites::vhosts::is_valid_domain(&domain)
        || body.port == 0
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "valid stack name, domain and port 1-65535 required" })),
        )
            .into_response();
    }
    let resp = crate::features::sites::vhosts::create_site(Json(
        crate::features::sites::vhosts::CreateSiteBody {
            name: Some(name.clone()),
            domains: vec![domain.clone()],
            docroot: None,
            proxy_to: Some(format!("http://127.0.0.1:{}", body.port)),
            ssl_cert: None,
            ssl_key: None,
        },
    ))
    .await
    .into_response();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap_or_default();
    let value: serde_json::Value = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| serde_json::json!({ "error": "site creation failed" }));
    if status.is_success() {
        crate::features::observability::activity::record(
            "compose",
            &format!("published stack {name} on {domain} -> :{}", body.port),
            "ok",
        );
        (
            status,
            Json(serde_json::json!({
                "status": "published",
                "stack": name,
                "domain": domain,
                "port": body.port,
                "site": value,
                "note": "Reverse proxy live via Nginx. Issue TLS (ACME) from the Sites page, or front it with a Cloudflare Tunnel route for automatic HTTPS.",
            })),
        )
            .into_response()
    } else {
        (status, Json(value)).into_response()
    }
}

#[derive(Deserialize)]
pub struct StackYamlBody {
    pub yaml: String,
    #[serde(default = "default_true")]
    pub redeploy: bool,
}

fn default_true() -> bool {
    true
}

fn stack_yaml_file(name: &str) -> Option<std::path::PathBuf> {
    let dir = crate::platform::paths::compose_dir().join(name);
    let a = dir.join("compose.yml");
    if a.exists() {
        return Some(a);
    }
    let b = dir.join("docker-compose.yml");
    if b.exists() {
        return Some(b);
    }
    None
}

/// `PUT /api/docker/stacks/{name}/yaml` — update an existing Compose stack's
/// YAML and optionally run `docker compose up -d`.
pub async fn update_stack_yaml(
    AxumPath(name): AxumPath<String>,
    Json(body): Json<StackYamlBody>,
) -> impl IntoResponse {
    if !valid_stack_name(&name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid stack name" })),
        )
            .into_response();
    }
    let Some(file) = stack_yaml_file(&name) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "stack not found" })),
        )
            .into_response();
    };
    // BKP-02: the previous YAML is the rollback point for a critical config
    // edit — keep a timestamped copy in the backup dir before overwriting.
    let previous_copy = std::fs::read(&file)
        .ok()
        .map(|prev| {
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let copy = crate::platform::paths::backup_dir().join(format!(
                "carbon-pre-yaml-{}-{}.compose.yml",
                crate::features::backups::local::sanitise_label(&name),
                ts
            ));
            let _ = crate::platform::paths::atomic_write(&copy, prev);
            copy
        })
        .filter(|p| p.exists());
    if body.yaml.trim().is_empty() || body.yaml.len() > 256 * 1024 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "yaml must be non-empty and <= 256 KiB" })),
        )
            .into_response();
    }
    if let Err(e) = crate::platform::paths::atomic_write(&file, &body.yaml) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }
    let mut output = String::new();
    if body.redeploy {
        let mut args = vec![
            "compose".to_string(),
            "-f".to_string(),
            file.to_string_lossy().to_string(),
        ];
        let env_p = stack_env_path(&name);
        if env_p.exists() {
            args.push("--env-file".to_string());
            args.push(env_p.to_string_lossy().to_string());
        }
        args.push("up".to_string());
        args.push("-d".to_string());
        match run_bounded("docker", &args, 300).await {
            Ok((ok, stdout, stderr)) => {
                output = if stderr.is_empty() {
                    stdout
                } else {
                    format!("{stdout}\n{stderr}")
                };
                if !ok {
                    return (
                        StatusCode::BAD_GATEWAY,
                        Json(serde_json::json!({ "error": "compose up failed", "output": output })),
                    )
                        .into_response();
                }
            }
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e })),
                )
                    .into_response();
            }
        }
    }
    crate::features::observability::activity::record(
        "compose",
        &format!("updated yaml for stack {name}"),
        "ok",
    );
    Json(serde_json::json!({
        "status": "ok",
        "name": name,
        "output": output,
        "previous_yaml_backup": previous_copy
            .map(|p| p.to_string_lossy().into_owned()),
    }))
    .into_response()
}

/// `POST /api/docker/stacks/{name}/{action}` — lifecycle actions for Compose
/// stacks: `start`, `stop`, `restart`, `update` (pull + up -d).
pub async fn stack_action(
    AxumPath((name, action)): AxumPath<(String, String)>,
) -> impl IntoResponse {
    if !valid_stack_name(&name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid stack name" })),
        )
            .into_response();
    }
    let Some(file) = stack_yaml_file(&name) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "stack not found" })),
        )
            .into_response();
    };
    let mut base = vec![
        "compose".to_string(),
        "-f".to_string(),
        file.to_string_lossy().to_string(),
    ];
    let env_p = stack_env_path(&name);
    if env_p.exists() {
        base.push("--env-file".to_string());
        base.push(env_p.to_string_lossy().to_string());
    }
    let run_result = match action.as_str() {
        "start" | "stop" | "restart" => {
            base.push(action.clone());
            run_bounded("docker", &base, 180).await
        }
        "update" => {
            let mut pull_args = base.clone();
            pull_args.push("pull".to_string());
            let _ = run_bounded("docker", &pull_args, 600).await;
            base.push("up".to_string());
            base.push("-d".to_string());
            run_bounded("docker", &base, 300).await
        }
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "unsupported stack action" })),
            )
                .into_response();
        }
    };
    match run_result {
        Ok((ok, stdout, stderr)) => {
            let output = if stderr.is_empty() {
                stdout
            } else {
                format!("{stdout}\n{stderr}")
            };
            if !ok {
                return (
                    StatusCode::BAD_GATEWAY,
                    Json(serde_json::json!({ "error": format!("stack {action} failed"), "output": output })),
                )
                    .into_response();
            }
            crate::features::observability::activity::record(
                "compose",
                &format!("{action} stack {name}"),
                "ok",
            );
            Json(serde_json::json!({ "status": "ok", "name": name, "action": action, "output": output }))
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_env_content_validation() {
        assert_eq!(
            validate_env_content("A=1\n# comment\nB_TWO=x=2\n").unwrap(),
            vec!["A".to_string(), "B_TWO".to_string()]
        );
        assert!(validate_env_content("no-equals-here").is_err());
        assert!(validate_env_content("1BAD=x").is_err());
        assert!(validate_env_content("BAD-NAME=x").is_err());
        assert_eq!(
            parse_env_keys("SECRET_KEY=abc\nEMPTY=\n"),
            vec!["SECRET_KEY".to_string(), "EMPTY".to_string()]
        );
        assert!(valid_stack_name("my-stack_1"));
        assert!(!valid_stack_name("deploys"));
        assert!(!valid_stack_name("../etc"));
    }
}
