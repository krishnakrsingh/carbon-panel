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
    truncate_utf8(&mut stdout, cap);
    truncate_utf8(&mut stderr, cap);
    Ok((out.status.success(), stdout, stderr))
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
