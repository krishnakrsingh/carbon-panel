//! Guarded shell execution backing the MCP `run_command` tool.
//!
//! Every invocation is bounded by a wall-clock timeout, a stdout/stderr byte
//! cap, a validated working directory and a process-group kill on timeout so a
//! runaway child (or its grandchildren) cannot outlive the request.
use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    process::Stdio,
    time::{Duration, Instant},
};

use serde::Serialize;
use tokio::{io::AsyncReadExt, process::Command};

use crate::features::host::files::is_safe_path;

const MAX_COMMAND_LEN: usize = 32 * 1024;

/// Resource ceilings applied to every executed command.
#[derive(Clone, Copy)]
pub struct ExecLimits {
    /// Default timeout when the caller does not specify one.
    pub timeout: Duration,
    /// Hard upper bound on a caller-supplied timeout.
    pub max_timeout: Duration,
    /// Maximum bytes captured from each of stdout and stderr.
    pub max_output_bytes: usize,
}

#[derive(Debug, Serialize)]
pub struct ExecOutcome {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    /// True when stdout and/or stderr exceeded the capture cap.
    pub truncated: bool,
    pub duration_ms: u64,
    pub cwd: String,
}

pub struct ExecRequest<'a> {
    pub command: &'a str,
    pub cwd: &'a str,
    pub timeout: Option<Duration>,
    pub env: Option<&'a HashMap<String, String>>,
}

/// Run `command` through `/bin/sh -lc` in `cwd`, returning the captured result.
///
/// Returns `Err` only for setup problems (bad cwd, spawn failure). A non-zero
/// exit status is reported through [`ExecOutcome::exit_code`].
pub async fn run(limits: ExecLimits, req: ExecRequest<'_>) -> Result<ExecOutcome, String> {
    let command = req.command.trim();
    if command.is_empty() {
        return Err("command is required".into());
    }
    if command.len() > MAX_COMMAND_LEN {
        return Err("command is too long".into());
    }

    let cwd = Path::new(req.cwd);
    if !cwd.is_absolute() || !is_safe_path(cwd) {
        return Err(format!("unsafe working directory: {}", req.cwd));
    }
    if !cwd.is_dir() {
        return Err(format!("working directory does not exist: {}", req.cwd));
    }

    let timeout = req
        .timeout
        .unwrap_or(limits.timeout)
        .clamp(Duration::from_secs(1), limits.max_timeout);

    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-lc")
        .arg(command)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(env) = req.env {
        for (key, value) in env {
            if key.is_empty() || key.contains('=') || key.contains('\0') {
                continue;
            }
            cmd.env(key, value);
        }
    }
    // Detach into its own process group so a timeout kills the whole tree.
    #[cfg(unix)]
    cmd.process_group(0);

    let started = Instant::now();
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to spawn command: {e}"))?;
    let pid = child.id();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let cap = limits.max_output_bytes;

    let stdout_task = tokio::spawn(read_capped(stdout, cap));
    let stderr_task = tokio::spawn(read_capped(stderr, cap));

    let (exit_code, timed_out) = match tokio::time::timeout(timeout, child.wait()).await {
        Ok(Ok(status)) => (status.code(), false),
        Ok(Err(e)) => return Err(format!("failed to wait for command: {e}")),
        Err(_) => {
            kill_group(pid);
            let _ = child.start_kill();
            let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
            (None, true)
        }
    };

    let (stdout_text, stdout_trunc) = join_capped(stdout_task).await;
    let (stderr_text, stderr_trunc) = join_capped(stderr_task).await;

    Ok(ExecOutcome {
        exit_code,
        stdout: stdout_text,
        stderr: stderr_text,
        timed_out,
        truncated: stdout_trunc || stderr_trunc,
        duration_ms: started.elapsed().as_millis() as u64,
        cwd: req.cwd.to_string(),
    })
}

/// Read a stream to EOF, keeping at most the *last* `cap` bytes but always
/// draining so the child never blocks on a full pipe. The tail is what matters
/// for debugging (error messages, final status lines).
async fn read_capped<R: AsyncReadExt + Unpin>(stream: Option<R>, cap: usize) -> (String, bool) {
    let Some(mut stream) = stream else {
        return (String::new(), false);
    };
    let mut kept: VecDeque<u8> = VecDeque::with_capacity(cap.min(64 * 1024));
    let mut truncated = false;
    let mut total: usize = 0;
    let mut chunk = [0u8; 8192];
    loop {
        match stream.read(&mut chunk).await {
            Ok(0) => break,
            Ok(n) => {
                total += n;
                for &b in &chunk[..n] {
                    if kept.len() >= cap {
                        kept.pop_front();
                        truncated = true;
                    }
                    kept.push_back(b);
                }
            }
            Err(_) => break,
        }
    }
    let bytes: Vec<u8> = kept.into_iter().collect();
    (
        String::from_utf8_lossy(&bytes).into_owned(),
        truncated || total > cap,
    )
}

async fn join_capped(task: tokio::task::JoinHandle<(String, bool)>) -> (String, bool) {
    match tokio::time::timeout(Duration::from_secs(5), task).await {
        Ok(Ok(value)) => value,
        _ => (String::new(), true),
    }
}

#[cfg(unix)]
fn kill_group(pid: Option<u32>) {
    if let Some(pid) = pid {
        // Negative pid targets the process group created via `process_group(0)`.
        unsafe {
            libc::kill(-(pid as i32), libc::SIGKILL);
        }
    }
}

#[cfg(not(unix))]
fn kill_group(_pid: Option<u32>) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> ExecLimits {
        ExecLimits {
            timeout: Duration::from_secs(5),
            max_timeout: Duration::from_secs(30),
            max_output_bytes: 4096,
        }
    }

    #[tokio::test]
    async fn rejects_empty_command() {
        let res = run(
            limits(),
            ExecRequest {
                command: "   ",
                cwd: "/",
                timeout: None,
                env: None,
            },
        )
        .await;
        assert!(res.is_err());
    }

    #[tokio::test]
    async fn rejects_oversized_command() {
        let big = "x".repeat(MAX_COMMAND_LEN + 1);
        let res = run(
            limits(),
            ExecRequest {
                command: &big,
                cwd: "/",
                timeout: None,
                env: None,
            },
        )
        .await;
        assert!(res.is_err());
    }

    #[tokio::test]
    async fn rejects_relative_cwd() {
        let res = run(
            limits(),
            ExecRequest {
                command: "echo hi",
                cwd: "relative/path",
                timeout: None,
                env: None,
            },
        )
        .await;
        assert!(res.is_err());
    }

    #[tokio::test]
    async fn rejects_traversal_cwd() {
        let res = run(
            limits(),
            ExecRequest {
                command: "echo hi",
                cwd: "/etc/../etc",
                timeout: None,
                env: None,
            },
        )
        .await;
        assert!(res.is_err());
    }

    #[tokio::test]
    async fn rejects_nonexistent_cwd() {
        let res = run(
            limits(),
            ExecRequest {
                command: "echo hi",
                cwd: "/this/path/should/not/exist/12345",
                timeout: None,
                env: None,
            },
        )
        .await;
        assert!(res.is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn runs_command_and_captures_output() {
        let out = run(
            limits(),
            ExecRequest {
                command: "echo hello-carbon",
                cwd: "/",
                timeout: None,
                env: None,
            },
        )
        .await
        .expect("run should succeed");
        assert_eq!(out.exit_code, Some(0));
        assert!(out.stdout.contains("hello-carbon"));
        assert!(!out.timed_out);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn kills_command_on_timeout() {
        let out = run(
            limits(),
            ExecRequest {
                command: "sleep 30",
                cwd: "/",
                timeout: Some(Duration::from_millis(300)),
                env: None,
            },
        )
        .await
        .expect("run should return outcome even on timeout");
        assert!(out.timed_out);
        assert_eq!(out.exit_code, None);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn keeps_tail_of_long_output() {
        let cap = 64usize;
        let lim = ExecLimits {
            timeout: Duration::from_secs(10),
            max_timeout: Duration::from_secs(30),
            max_output_bytes: cap,
        };
        let out = run(
            lim,
            ExecRequest {
                command: "seq 1 500",
                cwd: "/",
                timeout: None,
                env: None,
            },
        )
        .await
        .expect("run should succeed");
        assert!(out.truncated);
        // The tail must contain the last numbers, not the first.
        assert!(out.stdout.contains("500"));
        assert!(!out.stdout.contains("1\n2\n"));
        assert!(out.stdout.len() <= cap);
    }
}
