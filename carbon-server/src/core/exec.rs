//! Bounded host-command runner: captured output, hard timeout,
//! kill-on-drop, output cap. The single subprocess entry point moving
//! replaces scattered `Command::output()` calls (Phase 4 migration).

/// Truncate `s` to at most `max_bytes` bytes on a valid UTF-8 character
/// boundary so multi-byte output can never panic.
pub fn truncate_utf8(s: &mut String, max_bytes: usize) {
    if s.len() <= max_bytes {
        return;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s.truncate(end);
}

/// Run a host command with captured output, optional stdin/env/cwd, a hard
/// timeout, kill-on-drop, and UTF-8-safe output capping.
#[allow(dead_code)]
pub async fn run_bounded_opts(
    program: &str,
    args: &[String],
    cwd: Option<&std::path::Path>,
    envs: &[(&str, &str)],
    stdin_bytes: Option<&[u8]>,
    timeout_secs: u64,
    max_output_bytes: usize,
) -> Result<(bool, String, String), String> {
    use tokio::io::AsyncWriteExt;

    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    for (k, v) in envs {
        cmd.env(k, v);
    }
    if stdin_bytes.is_some() {
        cmd.stdin(std::process::Stdio::piped());
    } else {
        cmd.stdin(std::process::Stdio::null());
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to run {program}: {e}"))?;
    if let Some(bytes) = stdin_bytes {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(bytes).await;
            let _ = stdin.shutdown().await;
        }
    }
    let out = match tokio::time::timeout(
        std::time::Duration::from_secs(timeout_secs),
        child.wait_with_output(),
    )
    .await
    {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => return Err(format!("failed to run {program}: {e}")),
        Err(_) => return Err(format!("{program} timed out after {timeout_secs}s")),
    };
    let mut stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let mut stderr = String::from_utf8_lossy(&out.stderr).to_string();
    truncate_utf8(&mut stdout, max_output_bytes);
    truncate_utf8(&mut stderr, max_output_bytes);
    Ok((out.status.success(), stdout, stderr))
}

/// Run a host command with captured output, a hard timeout and
/// kill-on-drop, instead of unbounded blocking `Command::output()` calls
/// that a stuck pull/apply could hang forever. Output is capped.
pub async fn run_bounded(
    program: &str,
    args: &[String],
    timeout_secs: u64,
) -> Result<(bool, String, String), String> {
    run_bounded_opts(program, args, None, &[], None, timeout_secs, 64 * 1024).await
}

/// Replace every occurrence of `secret` (when non-empty) with `[REDACTED]`
/// so tokens never leak into error messages or build logs.
pub fn redact_secret(text: &str, secret: &str) -> String {
    if secret.is_empty() {
        text.to_string()
    } else {
        text.replace(secret, "[REDACTED]")
    }
}

/// Format headers for `curl --config -` stdin, stripping control characters
/// so untrusted values cannot inject extra curl directives.
pub fn format_curl_config(headers: &[(&str, &str)]) -> String {
    let mut cfg = String::new();
    for (k, v) in headers {
        let safe_k: String = k
            .chars()
            .filter(|c| !matches!(c, '\r' | '\n' | '"'))
            .collect();
        let safe_v: String = v
            .chars()
            .filter(|c| !matches!(c, '\r' | '\n' | '"'))
            .collect();
        cfg.push_str(&format!("header = \"{safe_k}: {safe_v}\"\n"));
    }
    cfg
}

/// Perform a bounded outbound HTTP JSON request via `curl --config -` over
/// stdin so authorization headers never appear in `ps` or command args.
/// Returns `(status_code, parsed_json_value)`.
pub async fn http_json_request(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&serde_json::Value>,
    timeout_secs: u64,
) -> Result<(u16, serde_json::Value), String> {
    let mut all_headers: Vec<(&str, &str)> = headers.to_vec();
    let mut args = vec![
        "-sS".to_string(),
        "--max-time".to_string(),
        timeout_secs.max(1).to_string(),
        "-X".to_string(),
        method.to_string(),
        "--config".to_string(),
        "-".to_string(),
        "-w".to_string(),
        "\n%{http_code}".to_string(),
        url.to_string(),
    ];
    let body_str;
    if let Some(v) = body {
        body_str = serde_json::to_string(v).map_err(|e| e.to_string())?;
        all_headers.push(("Content-Type", "application/json"));
        args.push("--data-binary".to_string());
        args.push(body_str);
    }
    let stdin_cfg = format_curl_config(&all_headers);
    let (ok, stdout, stderr) = run_bounded_opts(
        "curl",
        &args,
        None,
        &[],
        Some(stdin_cfg.as_bytes()),
        timeout_secs.saturating_add(5),
        4 * 1024 * 1024,
    )
    .await?;
    if !ok {
        return Err(format!("HTTP request failed: {}", stderr.trim()));
    }
    let (body_txt, code_txt) = stdout.rsplit_once('\n').unwrap_or((&stdout, "500"));
    let code: u16 = code_txt.trim().parse().unwrap_or(500);
    let val = if body_txt.trim().is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_str(body_txt)
            .unwrap_or_else(|_| serde_json::Value::String(body_txt.trim().to_string()))
    };
    Ok((code, val))
}

#[cfg(test)]
mod tests {
    use super::{format_curl_config, redact_secret, truncate_utf8};

    #[test]
    fn http_json_config_and_secret_redaction() {
        let cfg = format_curl_config(&[
            ("Authorization", "Bearer tok_123\n--evil"),
            ("Accept", "application/json"),
        ]);
        assert!(cfg.contains("header = \"Authorization: Bearer tok_123--evil\"\n"));
        assert!(!cfg.contains("\n--evil"));
        assert!(cfg.contains("header = \"Accept: application/json\"\n"));

        assert_eq!(
            redact_secret("failed with ghp_secret999 here", "ghp_secret999"),
            "failed with [REDACTED] here"
        );
        assert_eq!(redact_secret("unchanged", ""), "unchanged");
    }

    #[test]
    fn truncate_utf8_respects_char_boundaries() {
        let mut s = "abcédef".to_string(); // 'é' is 2 bytes at offset 3..5
        truncate_utf8(&mut s, 4);
        assert_eq!(s, "abc");

        let mut s2 = "🦀🦀".to_string(); // each crab is 4 bytes
        truncate_utf8(&mut s2, 6);
        assert_eq!(s2, "🦀");

        let mut s3 = "short".to_string();
        truncate_utf8(&mut s3, 100);
        assert_eq!(s3, "short");
    }
}
