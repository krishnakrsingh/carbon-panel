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
use std::process::Command;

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

#[derive(Serialize)]
pub struct StackTemplate {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub description: &'static str,
    pub port: &'static str,
    pub color: &'static str,
    pub yaml: &'static str,
}

/// Strip Docker's 8-byte multiplexed stream header ([stream_type,0,0,0,len_be32]) if present.
pub fn strip_docker_stream_headers(raw: &[u8]) -> String {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    let mut looked_multiplexed = false;
    while i + 8 <= raw.len() {
        let st = raw[i];
        if (st == 1 || st == 2 || st == 0) && raw[i + 1] == 0 && raw[i + 2] == 0 && raw[i + 3] == 0 {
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

#[cfg(unix)]
async fn docker_http_bytes(method: &str, path: &str) -> Result<(u16, Vec<u8>), String> {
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

    let is_chunked = head.to_ascii_lowercase().contains("transfer-encoding: chunked");
    let decoded = if is_chunked { decode_chunked_bytes(body) } else { body.to_vec() };
    Ok((status, decoded))
}

#[cfg(unix)]
fn decode_chunked_bytes(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let Some(pos) = bytes[i..].windows(2).position(|w| w == b"\r\n") else { break };
        let size_line = String::from_utf8_lossy(&bytes[i..i + pos]);
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let Ok(chunk_len) = usize::from_str_radix(size_hex, 16) else { break };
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
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == ':' || c == '.')
}

pub async fn list_containers() -> impl IntoResponse {
    match docker_http("GET", "/containers/json?all=1").await {
        Ok((code, body)) => {
            let parsed: serde_json::Value = serde_json::from_str(&body).unwrap_or_else(|_| serde_json::json!({ "raw": body }));
            (StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), Json(parsed)).into_response()
        }
        Err(e) => (StatusCode::SERVICE_UNAVAILABLE, Json(serde_json::json!({ "error": e }))).into_response(),
    }
}

pub async fn container_stats(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    if !valid_id(&id) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "invalid container id" }))).into_response();
    }
    match docker_http("GET", &format!("/containers/{id}/stats?stream=false")).await {
        Ok((code, body)) if (200..300).contains(&code) => {
            let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
            let cpu_delta = v.pointer("/cpu_stats/cpu_usage/total_usage").and_then(|x| x.as_f64()).unwrap_or(0.0)
                - v.pointer("/precpu_stats/cpu_usage/total_usage").and_then(|x| x.as_f64()).unwrap_or(0.0);
            let sys_delta = v.pointer("/cpu_stats/system_cpu_usage").and_then(|x| x.as_f64()).unwrap_or(0.0)
                - v.pointer("/precpu_stats/system_cpu_usage").and_then(|x| x.as_f64()).unwrap_or(0.0);
            let cpus = v.pointer("/cpu_stats/online_cpus").and_then(|x| x.as_f64()).unwrap_or(1.0);
            let cpu_percent = if sys_delta > 0.0 && cpu_delta > 0.0 {
                (cpu_delta / sys_delta) * cpus * 100.0
            } else {
                0.0
            };
            let mem_usage = v.pointer("/memory_stats/usage").and_then(|x| x.as_u64()).unwrap_or(0);
            let mem_limit = v.pointer("/memory_stats/limit").and_then(|x| x.as_u64()).unwrap_or(0);
            (StatusCode::OK, Json(serde_json::json!({
                "cpu_percent": (cpu_percent * 100.0).round() / 100.0,
                "mem_usage_bytes": mem_usage,
                "mem_limit_bytes": mem_limit,
                "networks": v.get("networks").cloned().unwrap_or_else(|| serde_json::json!({})),
                "pids": v.pointer("/pids_stats/current").and_then(|x| x.as_u64()).unwrap_or(0),
            }))).into_response()
        }
        Ok((code, body)) => (StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), Json(serde_json::json!({ "error": body }))).into_response(),
        Err(e) => (StatusCode::SERVICE_UNAVAILABLE, Json(serde_json::json!({ "error": e }))).into_response(),
    }
}

pub async fn create_container(Json(req): Json<CreateContainerRequest>) -> impl IntoResponse {
    let name = req.name.trim().to_string();
    let image = req.image.trim().to_string();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "invalid container name" }))).into_response();
    }
    if image.is_empty() || image.contains(' ') || image.starts_with('-') {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "invalid image" }))).into_response();
    }
    let restart = req.restart.unwrap_or_else(|| "unless-stopped".to_string());
    let mut args = vec!["run".to_string(), "-d".to_string(), "--name".to_string(), name.clone(), "--restart".to_string(), restart];
    for p in req.ports.unwrap_or_default() {
        let pt = p.trim();
        if !pt.is_empty() { args.push("-p".to_string()); args.push(pt.to_string()); }
    }
    for e in req.env.unwrap_or_default() {
        let ev = e.trim();
        if !ev.is_empty() && ev.contains('=') { args.push("-e".to_string()); args.push(ev.to_string()); }
    }
    for v in req.volumes.unwrap_or_default() {
        let vv = v.trim();
        if !vv.is_empty() { args.push("-v".to_string()); args.push(vv.to_string()); }
    }
    args.push(image.clone());
    let out = tokio::task::spawn_blocking(move || Command::new("docker").args(&args).output()).await;
    match out {
        Ok(Ok(o)) if o.status.success() => {
            crate::activity::record("container", &format!("created {name} ({image})"), "ok");
            (StatusCode::OK, Json(serde_json::json!({ "status": "created", "id": String::from_utf8_lossy(&o.stdout).trim().to_string() }))).into_response()
        }
        Ok(Ok(o)) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": String::from_utf8_lossy(&o.stderr).trim().to_string() }))).into_response(),
        _ => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": "docker run failed" }))).into_response(),
    }
}

pub async fn container_action(AxumPath((id, action)): AxumPath<(String, String)>) -> impl IntoResponse {
    if !["start", "stop", "restart", "remove"].contains(&action.as_str()) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "unsupported action" }))).into_response();
    }
    if !valid_id(&id) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "invalid container id" }))).into_response();
    }
    let (method, path) = if action == "remove" {
        ("DELETE", format!("/containers/{id}?force=1"))
    } else {
        ("POST", format!("/containers/{id}/{action}"))
    };
    match docker_http(method, &path).await {
        Ok((code, body)) if (200..400).contains(&code) => {
            crate::activity::record("container", &format!("{action} {id}"), "ok");
            (StatusCode::OK, Json(serde_json::json!({ "status": "ok", "id": id, "action": action, "body": body }))).into_response()
        }
        Ok((code, body)) => (StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), Json(serde_json::json!({ "error": body }))).into_response(),
        Err(e) => (StatusCode::SERVICE_UNAVAILABLE, Json(serde_json::json!({ "error": e }))).into_response(),
    }
}

pub async fn inspect_container(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    if !valid_id(&id) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "invalid container id" }))).into_response();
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
                "env": v.pointer("/Config/Env").cloned().unwrap_or_else(|| serde_json::json!([])),
                "mounts": v.get("Mounts").cloned().unwrap_or_else(|| serde_json::json!([])),
                "ports": v.pointer("/NetworkSettings/Ports").cloned().unwrap_or_else(|| serde_json::json!({})),
                "networks": v.pointer("/NetworkSettings/Networks").cloned().unwrap_or_else(|| serde_json::json!({})),
                "cmd": v.pointer("/Config/Cmd").cloned().unwrap_or_else(|| serde_json::json!([])),
            });
            (StatusCode::OK, Json(clean)).into_response()
        }
        Ok((code, body)) => (StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), Json(serde_json::json!({ "error": body }))).into_response(),
        Err(e) => (StatusCode::SERVICE_UNAVAILABLE, Json(serde_json::json!({ "error": e }))).into_response(),
    }
}

pub async fn container_logs(AxumPath(id): AxumPath<String>, Query(q): Query<LogsQuery>) -> impl IntoResponse {
    if !valid_id(&id) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "invalid container id" }))).into_response();
    }
    let tail = q.tail.unwrap_or(150).min(1000);
    let path = format!("/containers/{id}/logs?stdout=1&stderr=1&tail={tail}");
    match docker_http_bytes("GET", &path).await {
        Ok((code, bytes)) => {
            let clean = strip_docker_stream_headers(&bytes);
            (StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), Json(serde_json::json!({ "id": id, "logs": clean }))).into_response()
        }
        Err(e) => (StatusCode::SERVICE_UNAVAILABLE, Json(serde_json::json!({ "error": e }))).into_response(),
    }
}

pub async fn container_logs_ws(AxumPath(id): AxumPath<String>, ws: WebSocketUpgrade) -> impl IntoResponse {
    ws.on_upgrade(move |socket| stream_logs_ws(id, socket))
}

#[cfg(unix)]
async fn stream_logs_ws(id: String, mut socket: WebSocket) {
    use tokio::io::AsyncReadExt;
    use tokio::process::Command as TokioCommand;

    if !valid_id(&id) {
        let _ = socket.send(Message::Text("invalid container id".into())).await;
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
            let _ = socket.send(Message::Text(format!("failed to tail logs: {e}").into())).await;
            return;
        }
    };

    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(64);
    if let Some(mut stdout) = child.stdout.take() {
        let tx1 = tx.clone();
        tokio::spawn(async move {
            let mut buf = [0u8; 4096];
            while let Ok(n) = stdout.read(&mut buf).await {
                if n == 0 || tx1.send(String::from_utf8_lossy(&buf[..n]).to_string()).await.is_err() {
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
                if n == 0 || tx2.send(String::from_utf8_lossy(&buf[..n]).to_string()).await.is_err() {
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
    let _ = socket.send(Message::Text("live logs require Linux".into())).await;
}

pub async fn list_images() -> impl IntoResponse {
    match docker_http("GET", "/images/json").await {
        Ok((code, body)) => {
            let parsed: serde_json::Value = serde_json::from_str(&body).unwrap_or_else(|_| serde_json::json!({ "raw": body }));
            (StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), Json(parsed)).into_response()
        }
        Err(e) => (StatusCode::SERVICE_UNAVAILABLE, Json(serde_json::json!({ "error": e }))).into_response(),
    }
}

pub async fn pull_image(Json(body): Json<PullImageRequest>) -> impl IntoResponse {
    let image = body.image.trim().to_string();
    if image.is_empty() || image.contains(' ') || image.starts_with('-') {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "invalid image name" }))).into_response();
    }
    let res = tokio::task::spawn_blocking(move || Command::new("docker").args(["pull", &image]).output()).await;
    match res {
        Ok(Ok(o)) if o.status.success() => (StatusCode::OK, Json(serde_json::json!({ "status": "pulled", "output": String::from_utf8_lossy(&o.stdout).to_string() }))).into_response(),
        Ok(Ok(o)) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": String::from_utf8_lossy(&o.stderr).trim().to_string() }))).into_response(),
        _ => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": "docker pull failed" }))).into_response(),
    }
}

pub async fn delete_image(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    if !valid_id(&id) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "invalid image id" }))).into_response();
    }
    match docker_http("DELETE", &format!("/images/{id}?force=1")).await {
        Ok((code, body)) if (200..400).contains(&code) => (StatusCode::OK, Json(serde_json::json!({ "status": "deleted", "body": body }))).into_response(),
        Ok((code, body)) => (StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), Json(serde_json::json!({ "error": body }))).into_response(),
        Err(e) => (StatusCode::SERVICE_UNAVAILABLE, Json(serde_json::json!({ "error": e }))).into_response(),
    }
}

pub async fn prune_images() -> impl IntoResponse {
    match docker_http("POST", "/images/prune?filters=%7B%22dangling%22%3A%5B%22false%22%5D%7D").await {
        Ok((code, body)) => {
            let parsed: serde_json::Value = serde_json::from_str(&body).unwrap_or_else(|_| serde_json::json!({ "raw": body }));
            (StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), Json(parsed)).into_response()
        }
        Err(e) => (StatusCode::SERVICE_UNAVAILABLE, Json(serde_json::json!({ "error": e }))).into_response(),
    }
}

pub async fn list_volumes() -> impl IntoResponse {
    match docker_http("GET", "/volumes").await {
        Ok((code, body)) => {
            let parsed: serde_json::Value = serde_json::from_str(&body).unwrap_or_else(|_| serde_json::json!({ "raw": body }));
            (StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), Json(parsed)).into_response()
        }
        Err(e) => (StatusCode::SERVICE_UNAVAILABLE, Json(serde_json::json!({ "error": e }))).into_response(),
    }
}

pub async fn delete_volume(AxumPath(name): AxumPath<String>) -> impl IntoResponse {
    if !valid_id(&name) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "invalid volume name" }))).into_response();
    }
    match docker_http("DELETE", &format!("/volumes/{name}")).await {
        Ok((code, body)) if (200..400).contains(&code) => (StatusCode::OK, Json(serde_json::json!({ "status": "deleted", "body": body }))).into_response(),
        Ok((code, body)) => (StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), Json(serde_json::json!({ "error": body }))).into_response(),
        Err(e) => (StatusCode::SERVICE_UNAVAILABLE, Json(serde_json::json!({ "error": e }))).into_response(),
    }
}

pub async fn list_networks() -> impl IntoResponse {
    match docker_http("GET", "/networks").await {
        Ok((code, body)) => {
            let parsed: serde_json::Value = serde_json::from_str(&body).unwrap_or_else(|_| serde_json::json!({ "raw": body }));
            (StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), Json(parsed)).into_response()
        }
        Err(e) => (StatusCode::SERVICE_UNAVAILABLE, Json(serde_json::json!({ "error": e }))).into_response(),
    }
}

pub async fn delete_network(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    if !valid_id(&id) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "invalid network id" }))).into_response();
    }
    match docker_http("DELETE", &format!("/networks/{id}")).await {
        Ok((code, body)) if (200..400).contains(&code) => (StatusCode::OK, Json(serde_json::json!({ "status": "deleted", "body": body }))).into_response(),
        Ok((code, body)) => (StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), Json(serde_json::json!({ "error": body }))).into_response(),
        Err(e) => (StatusCode::SERVICE_UNAVAILABLE, Json(serde_json::json!({ "error": e }))).into_response(),
    }
}

pub async fn compose_deploy(Json(body): Json<ComposeDeployRequest>) -> impl IntoResponse {
    let name = body.name.trim().to_ascii_lowercase();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "invalid stack name" }))).into_response();
    }
    let dir = format!("/home/arduino/server-data/compose/{name}");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response();
    }
    let file = format!("{dir}/compose.yml");
    if let Err(e) = std::fs::write(&file, body.yaml.as_bytes()) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response();
    }
    let out = tokio::task::spawn_blocking(move || Command::new("docker").args(["compose", "-f", &file, "up", "-d"]).output()).await;
    match out {
        Ok(Ok(o)) if o.status.success() => {
            crate::activity::record("compose", &format!("deployed stack {name}"), "ok");
            (StatusCode::OK, Json(serde_json::json!({ "status": "deployed", "name": name, "output": String::from_utf8_lossy(&o.stdout).to_string() }))).into_response()
        }
        Ok(Ok(o)) => {
            crate::activity::record("compose", &format!("deploy failed for {name}"), "error");
            (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": String::from_utf8_lossy(&o.stderr).to_string() }))).into_response()
        }
        _ => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": "docker compose failed" }))).into_response(),
    }
}

pub async fn list_stacks() -> Json<Vec<serde_json::Value>> {
    let base = std::path::Path::new("/home/arduino/server-data/compose");
    let mut stacks = Vec::new();
    if let Ok(rd) = std::fs::read_dir(base) {
        for entry in rd.flatten() {
            let p = entry.path();
            if !p.is_dir() { continue; }
            let name = entry.file_name().to_string_lossy().to_string();
            if name == "deploys" { continue; }
            let yaml_path = if p.join("compose.yml").exists() {
                p.join("compose.yml")
            } else if p.join("docker-compose.yml").exists() {
                p.join("docker-compose.yml")
            } else {
                continue;
            };
            let yaml = std::fs::read_to_string(&yaml_path).unwrap_or_default();
            stacks.push(serde_json::json!({ "name": name, "path": yaml_path.to_string_lossy(), "yaml": yaml }));
        }
    }
    stacks.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Json(stacks)
}

pub async fn delete_stack(AxumPath(name): AxumPath<String>) -> impl IntoResponse {
    if name.is_empty() || name == "deploys" || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "invalid stack name" }))).into_response();
    }
    let dir = format!("/home/arduino/server-data/compose/{name}");
    let file = if std::path::Path::new(&format!("{dir}/compose.yml")).exists() {
        format!("{dir}/compose.yml")
    } else {
        format!("{dir}/docker-compose.yml")
    };
    let dir_c = dir.clone();
    let _ = tokio::task::spawn_blocking(move || {
        let _ = Command::new("docker").args(["compose", "-f", &file, "down"]).output();
        let _ = std::fs::remove_dir_all(&dir_c);
    }).await;
    crate::activity::record("compose", &format!("removed stack {name}"), "ok");
    (StatusCode::OK, Json(serde_json::json!({ "status": "deleted", "name": name }))).into_response()
}

pub async fn list_templates() -> Json<Vec<StackTemplate>> {
    Json(vec![
        StackTemplate { id: "uptime-kuma", name: "Uptime Kuma", category: "Monitoring", color: "#10b981", description: "Self-hosted uptime monitoring, alerts & public status pages.", port: "3001", yaml: "services:\n  uptime-kuma:\n    image: louislam/uptime-kuma:1\n    container_name: uptime-kuma\n    restart: unless-stopped\n    ports:\n      - \"3001:3001\"\n    volumes:\n      - uptime_kuma:/app/data\nvolumes:\n  uptime_kuma:\n" },
        StackTemplate { id: "vaultwarden", name: "Vaultwarden", category: "Security", color: "#0070f3", description: "Lightweight Bitwarden-compatible password & passkey vault.", port: "8085", yaml: "services:\n  vaultwarden:\n    image: vaultwarden/server:latest\n    container_name: vaultwarden\n    restart: unless-stopped\n    ports:\n      - \"8085:80\"\n    volumes:\n      - vw_data:/data\nvolumes:\n  vw_data:\n" },
        StackTemplate { id: "dozzle", name: "Dozzle", category: "Monitoring", color: "#f59e0b", description: "Real-time Docker log viewer with instant search & filtering.", port: "8086", yaml: "services:\n  dozzle:\n    image: amir20/dozzle:latest\n    container_name: dozzle\n    restart: unless-stopped\n    ports:\n      - \"8086:8080\"\n    volumes:\n      - /var/run/docker.sock:/var/run/docker.sock:ro\n" },
        StackTemplate { id: "homepage", name: "Homepage", category: "Productivity", color: "#0ea5e9", description: "Fast customizable application dashboard with service widgets.", port: "3000", yaml: "services:\n  homepage:\n    image: ghcr.io/gethomepage/homepage:latest\n    container_name: homepage\n    restart: unless-stopped\n    ports:\n      - \"3000:3000\"\n    volumes:\n      - homepage_config:/app/config\nvolumes:\n  homepage_config:\n" },
        StackTemplate { id: "nginx-proxy-manager", name: "Nginx Proxy Manager", category: "Proxy", color: "#e11d48", description: "Visual reverse proxy with automatic Let's Encrypt SSL.", port: "8081", yaml: "services:\n  npm:\n    image: jc21/nginx-proxy-manager:latest\n    container_name: nginx-proxy-manager\n    restart: unless-stopped\n    ports:\n      - \"8081:81\"\n      - \"8080:80\"\n    volumes:\n      - npm_data:/data\nvolumes:\n  npm_data:\n" },
        StackTemplate { id: "caddy", name: "Caddy", category: "Proxy", color: "#0d9488", description: "Minimal web server and reverse proxy with automatic HTTPS.", port: "8080", yaml: "services:\n  caddy:\n    image: caddy:alpine\n    container_name: caddy\n    restart: unless-stopped\n    ports:\n      - \"8080:80\"\n    volumes:\n      - caddy_data:/data\nvolumes:\n  caddy_data:\n" },
        StackTemplate { id: "n8n", name: "n8n", category: "Automation", color: "#ea580c", description: "Fair-code workflow automation with 400+ integrations & webhooks.", port: "5678", yaml: "services:\n  n8n:\n    image: docker.n8n.io/n8nio/n8n:latest\n    container_name: n8n\n    restart: unless-stopped\n    ports:\n      - \"5678:5678\"\n    volumes:\n      - n8n_data:/home/node/.n8n\nvolumes:\n  n8n_data:\n" },
        StackTemplate { id: "filebrowser", name: "FileBrowser", category: "Productivity", color: "#2563eb", description: "Web file sharing, upload links & clean browser manager.", port: "8082", yaml: "services:\n  filebrowser:\n    image: filebrowser/filebrowser:latest\n    container_name: filebrowser\n    restart: unless-stopped\n    ports:\n      - \"8082:80\"\n    volumes:\n      - /home/arduino/server-data:/srv\n" },
        StackTemplate { id: "postgres", name: "PostgreSQL 16", category: "Databases", color: "#336791", description: "Production-grade relational SQL database server.", port: "5432", yaml: "services:\n  postgres:\n    image: postgres:16-alpine\n    container_name: postgres\n    restart: unless-stopped\n    environment:\n      POSTGRES_PASSWORD: change-me-now\n    ports:\n      - \"127.0.0.1:5432:5432\"\n    volumes:\n      - pg_data:/var/lib/postgresql/data\nvolumes:\n  pg_data:\n" },
        StackTemplate { id: "mariadb", name: "MariaDB 11", category: "Databases", color: "#003545", description: "MySQL-compatible relational database with low overhead.", port: "3306", yaml: "services:\n  mariadb:\n    image: mariadb:11\n    container_name: mariadb\n    restart: unless-stopped\n    environment:\n      MARIADB_ROOT_PASSWORD: change-me-now\n    ports:\n      - \"127.0.0.1:3306:3306\"\n    volumes:\n      - maria_data:/var/lib/mysql\nvolumes:\n  maria_data:\n" },
        StackTemplate { id: "redis", name: "Redis 7", category: "Databases", color: "#dc2626", description: "Blazing-fast in-memory cache, pub/sub & job queue.", port: "6379", yaml: "services:\n  redis:\n    image: redis:7-alpine\n    container_name: redis\n    restart: unless-stopped\n    ports:\n      - \"127.0.0.1:6379:6379\"\n    volumes:\n      - redis_data:/data\nvolumes:\n  redis_data:\n" },
        StackTemplate { id: "sqlite-web", name: "SQLite Web", category: "Databases", color: "#0284c7", description: "Lightweight browser GUI for inspecting SQLite databases.", port: "8089", yaml: "services:\n  sqlite-web:\n    image: coleifer/sqlite-web:latest\n    container_name: sqlite-web\n    restart: unless-stopped\n    ports:\n      - \"8089:8080\"\n    volumes:\n      - /home/arduino/server-data:/data\n" },
        StackTemplate { id: "adguard-home", name: "AdGuard Home", category: "Security", color: "#16a34a", description: "Network-wide ad blocker, tracker shield & local DNS server.", port: "3002", yaml: "services:\n  adguard:\n    image: adguard/adguardhome:latest\n    container_name: adguard-home\n    restart: unless-stopped\n    ports:\n      - \"3002:3000\"\n      - \"53:53/tcp\"\n      - \"53:53/udp\"\n    volumes:\n      - ag_work:/opt/adguardhome/work\n      - ag_conf:/opt/adguardhome/conf\nvolumes:\n  ag_work:\n  ag_conf:\n" },
        StackTemplate { id: "stirling-pdf", name: "Stirling PDF", category: "Productivity", color: "#b91c1c", description: "Private local PDF toolkit: merge, split, OCR & compress.", port: "8090", yaml: "services:\n  stirling-pdf:\n    image: frooodle/s-pdf:latest\n    container_name: stirling-pdf\n    restart: unless-stopped\n    ports:\n      - \"8090:8080\"\n" },
        StackTemplate { id: "it-tools", name: "IT-Tools", category: "DevTools", color: "#0f766e", description: "80+ handy developer utilities: JWT, regex, hash, JSON & DNS.", port: "8091", yaml: "services:\n  it-tools:\n    image: corentinth/it-tools:latest\n    container_name: it-tools\n    restart: unless-stopped\n    ports:\n      - \"8091:80\"\n" },
        StackTemplate { id: "beszel", name: "Beszel", category: "Monitoring", color: "#4f46e5", description: "Ultra-light multi-server monitoring hub with clean charts.", port: "8092", yaml: "services:\n  beszel:\n    image: henrygd/beszel:latest\n    container_name: beszel\n    restart: unless-stopped\n    ports:\n      - \"8092:8090\"\n    volumes:\n      - beszel_data:/beszel_data\nvolumes:\n  beszel_data:\n" },
        StackTemplate { id: "gotify", name: "Gotify", category: "Monitoring", color: "#0369a1", description: "Self-hosted push notification server with simple REST API.", port: "8093", yaml: "services:\n  gotify:\n    image: gotify/server:latest\n    container_name: gotify\n    restart: unless-stopped\n    ports:\n      - \"8093:80\"\n    volumes:\n      - gotify_data:/app/data\nvolumes:\n  gotify_data:\n" },
        StackTemplate { id: "gitea", name: "Gitea", category: "DevTools", color: "#65a30d", description: "Lightweight self-hosted Git service with PRs & actions.", port: "3003", yaml: "services:\n  gitea:\n    image: gitea/gitea:latest\n    container_name: gitea\n    restart: unless-stopped\n    ports:\n      - \"3003:3000\"\n      - \"2222:22\"\n    volumes:\n      - gitea_data:/data\nvolumes:\n  gitea_data:\n" },
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_strip_docker_multiplexed_header() {
        let mut frame = vec![1, 0, 0, 0, 0, 0, 0, 5];
        frame.extend_from_slice(b"hello");
        assert_eq!(strip_docker_stream_headers(&frame), "hello");
        assert_eq!(strip_docker_stream_headers(b"plain log line"), "plain log line");
    }
}
