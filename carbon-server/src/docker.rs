use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path as AxumPath, Query,
    },
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
pub struct LogsQuery {
    pub tail: Option<u32>,
}

#[derive(Deserialize)]
pub struct ComposeDeployRequest {
    pub name: String,
    pub yaml: String,
}

#[derive(Deserialize)]
pub struct PullImageRequest {
    pub image: String,
}

#[derive(Deserialize)]
pub struct CreateContainerRequest {
    pub name: String,
    pub image: String,
    pub ports: Option<Vec<String>>,
    pub env: Option<Vec<String>>,
    pub volumes: Option<Vec<String>>,
    pub restart: Option<String>,
}

pub use crate::catalog::list_templates;

/// Strip Docker's 8-byte multiplexed stream header ([stream_type,0,0,0,len_be32]) if present.
pub fn strip_docker_stream_headers(raw: &[u8]) -> String {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    let mut looked_multiplexed = false;
    while i + 8 <= raw.len() {
        let st = raw[i];
        if (st == 1 || st == 2 || st == 0) && raw[i + 1] == 0 && raw[i + 2] == 0 && raw[i + 3] == 0
        {
            let len = u32::from_be_bytes([raw[i + 4], raw[i + 5], raw[i + 6], raw[i + 7]]) as usize;
            if i + 8 + len <= raw.len() {
                looked_multiplexed = true;
                out.extend_from_slice(&raw[i + 8..i + 8 + len]);
                i += 8 + len;
                continue;
            }
        }
        break;
    }
    if looked_multiplexed && i == raw.len() {
        String::from_utf8_lossy(&out).to_string()
    } else {
        String::from_utf8_lossy(raw).to_string()
    }
}

/// Upper bound for any single docker.sock request, so a wedged daemon can
/// never hang a panel handler (and its connection/task) forever.
#[cfg(unix)]
const DOCKER_HTTP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

#[cfg(unix)]
async fn docker_http_bytes_inner(method: &str, path: &str) -> Result<(u16, Vec<u8>), String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::UnixStream;

    let mut stream = UnixStream::connect("/var/run/docker.sock")
        .await
        .map_err(|e| format!("docker.sock connect failed: {e}"))?;

    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
    );
    stream
        .write_all(req.as_bytes())
        .await
        .map_err(|e| format!("docker.sock write failed: {e}"))?;

    let mut buf = Vec::with_capacity(8192);
    stream
        .read_to_end(&mut buf)
        .await
        .map_err(|e| format!("docker.sock read failed: {e}"))?;

    let sep = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| "invalid HTTP response from docker.sock".to_string())?;
    let head = String::from_utf8_lossy(&buf[..sep]);
    let body = &buf[sep + 4..];

    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(500);

    let is_chunked = head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked");
    let decoded = if is_chunked {
        decode_chunked_bytes(body)
    } else {
        body.to_vec()
    };
    Ok((status, decoded))
}

#[cfg(unix)]
async fn docker_http_bytes(method: &str, path: &str) -> Result<(u16, Vec<u8>), String> {
    match tokio::time::timeout(DOCKER_HTTP_TIMEOUT, docker_http_bytes_inner(method, path)).await {
        Ok(r) => r,
        Err(_) => Err(format!(
            "docker.sock request timed out after {}s",
            DOCKER_HTTP_TIMEOUT.as_secs()
        )),
    }
}

/// Run a host command with captured output, a hard timeout and
/// kill-on-drop, instead of unbounded blocking `Command::output()` calls
/// that a stuck pull/apply could hang forever. Output is capped.
pub async fn run_bounded(
    program: &str,
    args: &[String],
    timeout_secs: u64,
) -> Result<(bool, String, String), String> {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args).kill_on_drop(true);
    let fut = cmd.output();
    let out = match tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), fut).await {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => return Err(format!("failed to run {program}: {e}")),
        Err(_) => return Err(format!("{program} timed out after {timeout_secs}s")),
    };
    let cap = 64 * 1024usize;
    let mut stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let mut stderr = String::from_utf8_lossy(&out.stderr).to_string();
    stdout.truncate(cap);
    stderr.truncate(cap);
    Ok((out.status.success(), stdout, stderr))
}

/// Redact secret-looking values from a container env list before it leaves
/// the server (`inspect` responses go to the UI and MCP read scope).
/// Pure — unit-tested.
pub fn redact_env(env: &[serde_json::Value]) -> Vec<serde_json::Value> {
    const SECRET_HINTS: &[&str] = &[
        "PASSWORD",
        "PASSWD",
        "SECRET",
        "TOKEN",
        "API_KEY",
        "APIKEY",
        "PRIVATE",
        "CREDENTIAL",
        "AUTH",
    ];
    env.iter()
        .map(|v| {
            let Some(s) = v.as_str() else {
                return v.clone();
            };
            let Some((key, _)) = s.split_once('=') else {
                return v.clone();
            };
            let upper = key.to_ascii_uppercase();
            if SECRET_HINTS.iter().any(|h| upper.contains(h)) {
                serde_json::Value::String(format!("{key}=***"))
            } else {
                v.clone()
            }
        })
        .collect()
}

#[cfg(unix)]
fn decode_chunked_bytes(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let Some(pos) = bytes[i..].windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let size_line = String::from_utf8_lossy(&bytes[i..i + pos]);
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let Ok(chunk_len) = usize::from_str_radix(size_hex, 16) else {
            break;
        };
        if chunk_len == 0 {
            break;
        }
        i += pos + 2;
        if i + chunk_len > bytes.len() {
            out.extend_from_slice(&bytes[i..]);
            break;
        }
        out.extend_from_slice(&bytes[i..i + chunk_len]);
        i += chunk_len + 2;
    }
    out
}

pub async fn docker_http_raw(method: &str, path: &str) -> Result<(u16, String), String> {
    docker_http(method, path).await
}

#[cfg(unix)]
async fn docker_http(method: &str, path: &str) -> Result<(u16, String), String> {
    let (status, bytes) = docker_http_bytes(method, path).await?;
    Ok((status, String::from_utf8_lossy(&bytes).to_string()))
}

#[cfg(not(unix))]
async fn docker_http(_method: &str, _path: &str) -> Result<(u16, String), String> {
    Err("docker.sock is only available on Linux".to_string())
}

#[cfg(not(unix))]
async fn docker_http_bytes(_method: &str, _path: &str) -> Result<(u16, Vec<u8>), String> {
    Err("docker.sock is only available on Linux".to_string())
}

fn valid_id(id: &str) -> bool {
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
    let mut args = vec![
        "run".to_string(),
        "-d".to_string(),
        "--name".to_string(),
        name.clone(),
        "--restart".to_string(),
        restart,
    ];
    for p in req.ports.unwrap_or_default() {
        let pt = p.trim();
        if !pt.is_empty() {
            args.push("-p".to_string());
            args.push(pt.to_string());
        }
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
            crate::activity::record("container", &format!("created {name} ({image})"), "ok");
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
            crate::activity::record("container", &format!("{action} {id}"), "ok");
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

pub async fn container_logs(
    AxumPath(id): AxumPath<String>,
    Query(q): Query<LogsQuery>,
) -> impl IntoResponse {
    if !valid_id(&id) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid container id" })),
        )
            .into_response();
    }
    let tail = q.tail.unwrap_or(150).min(1000);
    let path = format!("/containers/{id}/logs?stdout=1&stderr=1&tail={tail}");
    match docker_http_bytes("GET", &path).await {
        Ok((code, bytes)) => {
            let clean = strip_docker_stream_headers(&bytes);
            (
                StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
                Json(serde_json::json!({ "id": id, "logs": clean })),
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

pub async fn container_logs_ws(
    AxumPath(id): AxumPath<String>,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| stream_logs_ws(id, socket))
}

#[cfg(unix)]
async fn stream_logs_ws(id: String, mut socket: WebSocket) {
    use tokio::io::AsyncReadExt;
    use tokio::process::Command as TokioCommand;

    if !valid_id(&id) {
        let _ = socket
            .send(Message::Text("invalid container id".into()))
            .await;
        return;
    }
    let mut child = match TokioCommand::new("docker")
        .args(["logs", "-f", "--tail", "120", &id])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            let _ = socket
                .send(Message::Text(format!("failed to tail logs: {e}").into()))
                .await;
            return;
        }
    };

    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(64);
    if let Some(mut stdout) = child.stdout.take() {
        let tx1 = tx.clone();
        tokio::spawn(async move {
            let mut buf = [0u8; 4096];
            while let Ok(n) = stdout.read(&mut buf).await {
                if n == 0
                    || tx1
                        .send(String::from_utf8_lossy(&buf[..n]).to_string())
                        .await
                        .is_err()
                {
                    break;
                }
            }
        });
    }
    if let Some(mut stderr) = child.stderr.take() {
        let tx2 = tx.clone();
        tokio::spawn(async move {
            let mut buf = [0u8; 4096];
            while let Ok(n) = stderr.read(&mut buf).await {
                if n == 0
                    || tx2
                        .send(String::from_utf8_lossy(&buf[..n]).to_string())
                        .await
                        .is_err()
                {
                    break;
                }
            }
        });
    }
    drop(tx);

    loop {
        tokio::select! {
            chunk = rx.recv() => {
                match chunk {
                    Some(text) => {
                        if socket.send(Message::Text(text.into())).await.is_err() {
                            break;
                        }
                    }
                    None => break,
                }
            }
            msg = socket.recv() => {
                match msg {
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                }
            }
        }
    }
    let _ = child.kill().await;
}

#[cfg(not(unix))]
async fn stream_logs_ws(_id: String, mut socket: WebSocket) {
    let _ = socket
        .send(Message::Text("live logs require Linux".into()))
        .await;
}

pub async fn list_images() -> impl IntoResponse {
    match docker_http("GET", "/images/json").await {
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

pub async fn pull_image(Json(body): Json<PullImageRequest>) -> impl IntoResponse {
    let image = body.image.trim().to_string();
    if image.is_empty() || image.contains(' ') || image.starts_with('-') {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid image name" })),
        )
            .into_response();
    }
    match run_bounded("docker", &["pull".to_string(), image.clone()], 900).await {
        Ok((true, stdout, _)) => (
            StatusCode::OK,
            Json(serde_json::json!({ "status": "pulled", "output": stdout })),
        )
            .into_response(),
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

pub async fn delete_image(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    if !valid_id(&id) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid image id" })),
        )
            .into_response();
    }
    match docker_http("DELETE", &format!("/images/{id}?force=1")).await {
        Ok((code, body)) if (200..400).contains(&code) => (
            StatusCode::OK,
            Json(serde_json::json!({ "status": "deleted", "body": body })),
        )
            .into_response(),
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

#[derive(Deserialize)]
pub struct UpdateResourcesRequest {
    pub cpus: Option<f64>,
    pub memory_mb: Option<u64>,
    pub restart: Option<String>,
}

/// Pure validator for restart policies (`DKR-06`).
pub fn valid_restart_policy(policy: &str) -> bool {
    matches!(
        policy.trim(),
        "no" | "always" | "unless-stopped" | "on-failure"
    )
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
            crate::activity::record("container", &format!("updated limits on {id}"), "ok");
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
                crate::activity::record(
                    "container",
                    &format!("upgraded & recreated {id} ({image})"),
                    "ok",
                );
                return (
                    StatusCode::OK,
                    Json(serde_json::json!({ "ok": true, "recreated": true, "image": image })),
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
    crate::activity::record(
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
            "note": "Image pulled. Recreate standalone container to switch to the new image."
        })),
    )
        .into_response()
}

#[derive(Clone, Serialize, Deserialize)]
pub struct RegistryEntry {
    pub id: String,
    pub name: String,
    pub server: String,
    pub username: String,
}

#[derive(Deserialize)]
pub struct AddRegistryRequest {
    pub name: String,
    pub server: String,
    pub username: String,
    pub password: String,
}

fn registries_path() -> std::path::PathBuf {
    crate::paths::config_file("registries.json")
}

fn load_registries() -> Vec<RegistryEntry> {
    std::fs::read_to_string(registries_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_registries(list: &[RegistryEntry]) -> Result<(), String> {
    let p = registries_path();
    crate::paths::atomic_write(
        &p,
        serde_json::to_string_pretty(list).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn valid_registry_server(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty()
        && !t.starts_with('-')
        && !t.contains("://")
        && !t.chars().any(char::is_whitespace)
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '-' | '_'))
}

pub async fn list_registries() -> Json<Vec<RegistryEntry>> {
    Json(load_registries())
}

/// Logs into a private container registry using `--password-stdin` (zero secrets
/// on argv) and persists metadata in `0600` `registries.json` (`DKR-08`).
pub async fn add_registry(Json(req): Json<AddRegistryRequest>) -> impl IntoResponse {
    let server = req.server.trim().to_string();
    let username = req.username.trim().to_string();
    let name = req.name.trim().to_string();
    if name.is_empty()
        || !valid_registry_server(&server)
        || username.is_empty()
        || req.password.is_empty()
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "name, valid registry host (no scheme), username, and password are required" })),
        )
            .into_response();
    }
    let srv_clone = server.clone();
    let usr_clone = username.clone();
    let pw = req.password;
    let login_res = tokio::task::spawn_blocking(move || {
        use std::io::Write;
        let mut child = std::process::Command::new("docker")
            .args([
                "login",
                "--username",
                &usr_clone,
                "--password-stdin",
                &srv_clone,
            ])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(pw.as_bytes());
        }
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    if let Err(e) = login_res {
        return (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": format!("docker login failed: {e}") })),
        )
            .into_response();
    }
    let mut list = load_registries();
    let id = format!(
        "reg-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    );
    let entry = RegistryEntry {
        id,
        name,
        server: server.clone(),
        username,
    };
    list.retain(|r| r.server != server);
    list.push(entry.clone());
    if let Err(e) = save_registries(&list) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    crate::activity::record("docker.registry", &format!("logged into {server}"), "ok");
    (StatusCode::CREATED, Json(serde_json::json!(entry))).into_response()
}

pub async fn delete_registry(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut list = load_registries();
    let Some(pos) = list.iter().position(|r| r.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "registry not found" })),
        )
            .into_response();
    };
    let removed = list.remove(pos);
    let _ = run_bounded(
        "docker",
        &["logout".to_string(), removed.server.clone()],
        15,
    )
    .await;
    let _ = save_registries(&list);
    (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response()
}

pub async fn system_df() -> impl IntoResponse {
    match docker_http("GET", "/system/df").await {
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

pub async fn prune_images() -> impl IntoResponse {
    match docker_http(
        "POST",
        "/images/prune?filters=%7B%22dangling%22%3A%5B%22false%22%5D%7D",
    )
    .await
    {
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

pub async fn list_volumes() -> impl IntoResponse {
    match docker_http("GET", "/volumes").await {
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

pub async fn delete_volume(AxumPath(name): AxumPath<String>) -> impl IntoResponse {
    if !valid_id(&name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid volume name" })),
        )
            .into_response();
    }
    match docker_http("DELETE", &format!("/volumes/{name}")).await {
        Ok((code, body)) if (200..400).contains(&code) => (
            StatusCode::OK,
            Json(serde_json::json!({ "status": "deleted", "body": body })),
        )
            .into_response(),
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

pub async fn list_networks() -> impl IntoResponse {
    match docker_http("GET", "/networks").await {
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

pub async fn delete_network(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    if !valid_id(&id) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid network id" })),
        )
            .into_response();
    }
    match docker_http("DELETE", &format!("/networks/{id}")).await {
        Ok((code, body)) if (200..400).contains(&code) => (
            StatusCode::OK,
            Json(serde_json::json!({ "status": "deleted", "body": body })),
        )
            .into_response(),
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
    let dir = format!("{}/{name}", crate::paths::compose_dir().display());
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }
    let file = format!("{dir}/compose.yml");
    if let Err(e) = crate::paths::atomic_write(std::path::Path::new(&file), body.yaml.as_bytes()) {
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
            crate::activity::record("compose", &format!("deployed stack {name}"), "ok");
            (
                StatusCode::OK,
                Json(serde_json::json!({ "status": "deployed", "name": name, "output": stdout })),
            )
                .into_response()
        }
        Ok((false, _, stderr)) => {
            crate::activity::record("compose", &format!("deploy failed for {name}"), "error");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": stderr })),
            )
                .into_response()
        }
        Err(e) => {
            crate::activity::record(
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
    let base = crate::paths::compose_dir();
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
    let dir = format!("{}/{name}", crate::paths::compose_dir().display());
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
    crate::activity::record("compose", &format!("removed stack {name}"), "ok");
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
    crate::paths::compose_dir().join(name).join(".env")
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
    let dir = crate::paths::compose_dir().join(&name);
    if !dir.join("compose.yml").exists() && !dir.join("docker-compose.yml").exists() {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "stack not found" })),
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
    match crate::paths::atomic_write(&stack_env_path(&name), content) {
        Ok(()) => {
            crate::activity::record(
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
    if !valid_stack_name(&name) || !crate::sites::is_valid_domain(&domain) || body.port == 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "valid stack name, domain and port 1-65535 required" })),
        )
            .into_response();
    }
    let resp = crate::sites::create_site(Json(crate::sites::CreateSiteBody {
        name: Some(name.clone()),
        domains: vec![domain.clone()],
        docroot: None,
        proxy_to: Some(format!("http://127.0.0.1:{}", body.port)),
        ssl_cert: None,
        ssl_key: None,
    }))
    .await
    .into_response();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap_or_default();
    let value: serde_json::Value = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| serde_json::json!({ "error": "site creation failed" }));
    if status.is_success() {
        crate::activity::record(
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
    let dir = crate::paths::compose_dir().join(name);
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
    if body.yaml.trim().is_empty() || body.yaml.len() > 256 * 1024 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "yaml must be non-empty and <= 256 KiB" })),
        )
            .into_response();
    }
    if let Err(e) = crate::paths::atomic_write(&file, &body.yaml) {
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
    crate::activity::record("compose", &format!("updated yaml for stack {name}"), "ok");
    Json(serde_json::json!({ "status": "ok", "name": name, "output": output })).into_response()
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
            crate::activity::record("compose", &format!("{action} stack {name}"), "ok");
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

    #[test]
    fn test_redact_env_hides_secrets() {
        let env = vec![
            serde_json::json!("POSTGRES_PASSWORD=hunter2"),
            serde_json::json!("MY_API_TOKEN=abc123"),
            serde_json::json!("PLAIN=value"),
            serde_json::json!("NOEQUALS"),
        ];
        let out = redact_env(&env);
        assert_eq!(out[0], serde_json::json!("POSTGRES_PASSWORD=***"));
        assert_eq!(out[1], serde_json::json!("MY_API_TOKEN=***"));
        assert_eq!(out[2], serde_json::json!("PLAIN=value"));
        assert_eq!(out[3], serde_json::json!("NOEQUALS"));
    }

    #[test]
    fn test_strip_docker_multiplexed_header() {
        let mut frame = vec![1, 0, 0, 0, 0, 0, 0, 5];
        frame.extend_from_slice(b"hello");
        assert_eq!(strip_docker_stream_headers(&frame), "hello");
        assert_eq!(
            strip_docker_stream_headers(b"plain log line"),
            "plain log line"
        );
    }
}
