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

#[cfg(test)]
mod tests {
    use super::truncate_utf8;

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
