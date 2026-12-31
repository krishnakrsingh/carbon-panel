//! Docker Engine socket client: bounded Unix-socket HTTP transport over
//! `/var/run/docker.sock`, multiplexed-stream decoding, chunked-transfer
//! decoding, and env redaction for inspect payloads. Extracted from the
//! containers feature in Phase 3 (E3.1); non-Unix targets get errors.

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
pub(crate) async fn docker_http_bytes(method: &str, path: &str) -> Result<(u16, Vec<u8>), String> {
    match tokio::time::timeout(DOCKER_HTTP_TIMEOUT, docker_http_bytes_inner(method, path)).await {
        Ok(r) => r,
        Err(_) => Err(format!(
            "docker.sock request timed out after {}s",
            DOCKER_HTTP_TIMEOUT.as_secs()
        )),
    }
}

/// Shared user-defined Docker network that agent-launched apps and their
/// provisioned databases join so containers can resolve each other by name
/// (containers cannot reach the host's `127.0.0.1` loopback).
pub const APP_NETWORK: &str = "carbon-apps";

/// Create the shared app network if it does not already exist.
pub async fn ensure_app_network() -> Result<(), String> {
    let inspect = crate::core::exec::run_bounded(
        "docker",
        &[
            "network".to_string(),
            "inspect".to_string(),
            APP_NETWORK.to_string(),
        ],
        30,
    )
    .await?;
    if inspect.0 {
        return Ok(());
    }
    let created = crate::core::exec::run_bounded(
        "docker",
        &[
            "network".to_string(),
            "create".to_string(),
            APP_NETWORK.to_string(),
        ],
        30,
    )
    .await?;
    if created.0 {
        Ok(())
    } else {
        Err(created.2.trim().to_string())
    }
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
        "KEY",
        "DSN",
        "CONNECTION",
        "WEBHOOK",
        "PASS",
        "DATABASE_URL",
        "REDIS_URL",
        "MONGO_URL",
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
pub(crate) async fn docker_http(method: &str, path: &str) -> Result<(u16, String), String> {
    let (status, bytes) = docker_http_bytes(method, path).await?;
    Ok((status, String::from_utf8_lossy(&bytes).to_string()))
}

#[cfg(not(unix))]
pub(crate) async fn docker_http(_method: &str, _path: &str) -> Result<(u16, String), String> {
    Err("docker.sock is only available on Linux".to_string())
}

#[cfg(not(unix))]
pub(crate) async fn docker_http_bytes(
    _method: &str,
    _path: &str,
) -> Result<(u16, Vec<u8>), String> {
    Err("docker.sock is only available on Linux".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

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
