//! Guarded shell execution backing the MCP `run_command` tool.
//!
//! By default every invocation executes inside a locked-down ephemeral Docker
//! container (`exec_sandbox.rs`). The static deny-list (`blocked_reason`) is
//! secondary defense-in-depth, NOT the primary security boundary.
//! Every invocation is bounded by a wall-clock timeout, a stdout/stderr byte
//! cap, a validated working directory and a process-group kill on timeout so a
//! runaway child (or its grandchildren) cannot outlive the request.
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant},
};

use serde::Serialize;
use tokio::{io::AsyncReadExt, process::Command};

use super::exec_sandbox::{
    build_run_args, new_container_name, sandbox_image, sandbox_memory_bytes, sandbox_pids_limit,
    SandboxMode, DOCKER_LAUNCHER_PATH,
};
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
    /// Optional per-token workspace root; when set, `cwd` (canonicalized) must
    /// resolve inside it.
    pub workspace_root: Option<&'a str>,
}

/// Reject a working directory outside the token's workspace root, resolving
/// symlinks before comparing so a link cannot escape the sandbox.
pub fn cwd_within_workspace(root: &str, cwd: &str) -> Result<(), String> {
    let root_path = Path::new(root);
    if !root_path.is_absolute() || !root_path.is_dir() {
        return Err(format!(
            "token workspace root is not an existing absolute directory: {root}"
        ));
    }
    let root_canon = root_path
        .canonicalize()
        .map_err(|e| format!("cannot resolve workspace root '{root}': {e}"))?;
    let cwd_path = Path::new(cwd);
    if !cwd_path.is_absolute() {
        return Err(format!("working directory must be absolute: {cwd}"));
    }
    let cwd_canon = cwd_path
        .canonicalize()
        .map_err(|_| format!("working directory does not exist: {cwd}"))?;
    if !cwd_canon.starts_with(&root_canon) {
        return Err(format!(
            "working directory '{cwd}' is outside this token's workspace root '{root}'"
        ));
    }
    Ok(())
}

/// True when `path` resolves inside `root` (which must be an existing absolute
/// directory). Existing path components are canonicalized so symlinks cannot
/// escape; not-yet-existing tail components are appended to the canonical
/// deepest existing ancestor. `..` is rejected outright.
pub fn path_within_workspace(root: &str, path: &str) -> Result<(), String> {
    let root_path = Path::new(root);
    if !root_path.is_absolute() || !root_path.is_dir() {
        return Err(format!(
            "token workspace root is not an existing absolute directory: {root}"
        ));
    }
    let target = Path::new(path);
    if path.contains('\0') || !target.is_absolute() {
        return Err(format!("path must be absolute: {path}"));
    }
    if target
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(format!("path must not contain '..': {path}"));
    }
    let root_canon = root_path
        .canonicalize()
        .map_err(|e| format!("cannot resolve workspace root '{root}': {e}"))?;
    let mut probe = target.to_path_buf();
    let mut missing: Vec<std::ffi::OsString> = Vec::new();
    // Use symlink_metadata (not exists()) so a dangling symlink stops the walk
    // and then fails canonicalization instead of being treated as a missing
    // in-workspace filename that a write could follow outside the root.
    while probe.symlink_metadata().is_err() {
        let Some(name) = probe.file_name().map(|n| n.to_os_string()) else {
            return Err(format!(
                "path is outside this token's workspace root: {path}"
            ));
        };
        missing.push(name);
        if !probe.pop() {
            return Err(format!(
                "path is outside this token's workspace root: {path}"
            ));
        }
    }
    let mut resolved = probe
        .canonicalize()
        .map_err(|e| format!("cannot resolve path '{path}': {e}"))?;
    while let Some(part) = missing.pop() {
        resolved.push(part);
    }
    if !resolved.starts_with(&root_canon) {
        return Err(format!(
            "path '{path}' is outside this token's workspace root '{root}'"
        ));
    }
    Ok(())
}

/// Run `command` through `/bin/sh -lc` in `cwd`, returning the captured result.
///
/// Returns `Err` only for setup problems (bad cwd, spawn failure). A non-zero
/// exit status is reported through [`ExecOutcome::exit_code`].
pub async fn run(limits: ExecLimits, req: ExecRequest<'_>) -> Result<ExecOutcome, String> {
    run_with_mode(limits, req, SandboxMode::from_env()).await
}

async fn run_with_mode(
    limits: ExecLimits,
    req: ExecRequest<'_>,
    sandbox: SandboxMode,
) -> Result<ExecOutcome, String> {
    let command = req.command.trim();
    if command.is_empty() {
        return Err("command is required".into());
    }
    if command.len() > MAX_COMMAND_LEN {
        return Err("command is too long".into());
    }
    if let Some(reason) = blocked_reason(command) {
        return Err(format!("command refused by safety deny-list: {reason}"));
    }

    let cwd = Path::new(req.cwd);
    if !cwd.is_absolute() {
        return Err(format!("unsafe working directory: {}", req.cwd));
    }
    // In container mode the bind mount MUST be confined to an allow-listed
    // root. Otherwise an agent-controlled `cwd: "/"` would bind-mount the
    // whole host filesystem read-write, defeating the sandbox.
    let sandbox_root: Option<PathBuf> = if sandbox.is_container() {
        let root_str = req
            .workspace_root
            .map(str::to_string)
            .or_else(|| std::env::var("CARBON_MCP_EXEC_SANDBOX_ROOT").ok())
            .or_else(|| std::env::var("CARBON_MCP_WORKSPACE").ok())
            .ok_or_else(|| {
                "container sandbox requires a token workspace_root or CARBON_MCP_EXEC_SANDBOX_ROOT"
                    .to_string()
            })?;
        cwd_within_workspace(&root_str, req.cwd)?;
        let root_canon = Path::new(&root_str)
            .canonicalize()
            .map_err(|e| format!("sandbox root unavailable '{root_str}': {e}"))?;
        Some(root_canon)
    } else {
        if let Some(root) = req.workspace_root {
            cwd_within_workspace(root, req.cwd)?;
        } else if !is_safe_path(cwd) {
            return Err(format!("unsafe working directory: {}", req.cwd));
        }
        None
    };
    if !cwd.is_dir() {
        return Err(format!("working directory does not exist: {}", req.cwd));
    }

    let timeout = req
        .timeout
        .unwrap_or(limits.timeout)
        .clamp(Duration::from_secs(1), limits.max_timeout);

    // Validate and collect caller-supplied env overrides before choosing how
    // the command is launched.
    let mut env_pairs: Vec<(String, String)> = Vec::new();
    if let Some(env) = req.env {
        for (key, value) in env {
            if key.is_empty() || key.contains('=') || key.contains('\0') {
                continue;
            }
            // Never let a caller inject dynamic-loader, PATH, or Docker-client
            // control variables (the latter could redirect the privileged
            // launcher to another daemon/config).
            let upper = key.to_ascii_uppercase();
            if matches!(upper.as_str(), "LD_PRELOAD" | "LD_LIBRARY_PATH" | "PATH")
                || upper.starts_with("DYLD_")
                || upper.starts_with("DOCKER_")
            {
                return Err(format!("environment override '{key}' is not permitted"));
            }
            env_pairs.push((key.clone(), value.clone()));
        }
    }

    // Container sandbox is the default (exec_sandbox.rs). Explicit opt-out
    // (`CARBON_MCP_EXEC_SANDBOX=host`) logs a warning on every execution.
    let mut sandbox_name: Option<String> = None;
    let mut cmd = if sandbox.is_container() {
        let name = new_container_name();
        let env_keys: Vec<String> = env_pairs.iter().map(|(k, _)| k.clone()).collect();
        let root = sandbox_root
            .as_ref()
            .expect("container sandbox root must be resolved");
        let workdir = cwd
            .canonicalize()
            .unwrap_or_else(|_| PathBuf::from(req.cwd));
        let args = build_run_args(
            &sandbox_image(),
            &name,
            &root.to_string_lossy(),
            &workdir.to_string_lossy(),
            command,
            &env_keys,
            sandbox_memory_bytes(),
            sandbox_pids_limit(),
        )?;
        sandbox_name = Some(name);
        let mut c = Command::new("docker");
        c.args(&args);
        // Scrub the docker launcher environment so caller-supplied
        // DOCKER_HOST/DOCKER_CONFIG cannot redirect the privileged client.
        // The forwarded command vars are re-applied below.
        c.env_clear();
        c.env("PATH", DOCKER_LAUNCHER_PATH);
        if let Ok(home) = std::env::var("HOME") {
            c.env("HOME", home);
        }
        c
    } else {
        eprintln!(
            "WARNING: EXEC_SANDBOX_DISABLED — running MCP command directly on host (CARBON_MCP_EXEC_SANDBOX=host)"
        );
        let mut c = Command::new("/bin/sh");
        c.arg("-lc").arg(command);
        c
    };
    cmd.current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for (key, value) in &env_pairs {
        cmd.env(key, value);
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
            // The docker CLI process group may not include the container's
            // init; ask Docker to kill the named sandbox container too.
            if let Some(name) = sandbox_name.as_deref() {
                let _ = Command::new("docker")
                    .args(["kill", name])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
            }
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

/// Hard deny-list for unrecoverable shell commands. Checked before spawn and
/// independent of operator approval: some mistakes must never be executable
/// by an automated agent, no matter what token it holds.
///
/// This is defense-in-depth, not a sandbox. It deliberately targets only
/// clearly catastrophic operations and avoids broad patterns that would block
/// ordinary development work.
pub fn blocked_reason(command: &str) -> Option<&'static str> {
    let lower = command.to_ascii_lowercase();
    // Collapse runs of whitespace so trivial spacing changes cannot slip past.
    let norm: String = lower.split_whitespace().collect::<Vec<_>>().join(" ");

    // Fork bomb variants: strip spaces entirely and look for the classic shape.
    let compact: String = norm.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.contains(":(){:|:&};:") || compact.contains("(){:|:&};:") {
        return Some("fork bomb pattern");
    }

    for segment in split_shell_segments(&norm) {
        let seg = segment.strip_prefix("sudo ").unwrap_or(segment).trim();
        if seg.is_empty() {
            continue;
        }
        let first = seg.split_whitespace().next().unwrap_or("");
        let args: Vec<&str> = seg.split_whitespace().collect();

        // Filesystem formatting / partition table destruction.
        if first.starts_with("mkfs")
            || first == "wipefs"
            || first == "blkdiscard"
            || ((first == "fdisk" || first == "parted" || first == "sgdisk" || first == "sfdisk")
                && args.iter().any(|a| a.starts_with("/dev/")))
        {
            return Some("formatting or repartitioning a block device");
        }
        if first == "shred" && args.iter().any(|a| a.starts_with("/dev/")) {
            return Some("shredding a device");
        }

        // Raw writes to block devices via dd.
        if first == "dd" {
            if let Some(target) = args.iter().find_map(|a| a.strip_prefix("of=")) {
                if is_block_device(target) {
                    return Some("raw write to a block device");
                }
            }
        }

        // Shell redirect into a block device (e.g. `cat x > /dev/sda`).
        if contains_block_device_redirect(seg) {
            return Some("shell redirect to a block device");
        }

        // Destructive recursive rm against root or system directories.
        if first == "rm" {
            let long_recursive = args.contains(&"--recursive");
            let long_force = args.contains(&"--force");
            let mut short_recursive = false;
            let mut short_force = false;
            for a in args.iter().skip(1) {
                if a.starts_with("--") {
                    continue;
                }
                if let Some(flags) = a.strip_prefix('-') {
                    if flags.contains('r') {
                        short_recursive = true;
                    }
                    if flags.contains('f') {
                        short_force = true;
                    }
                }
            }
            let recursive = long_recursive || short_recursive;
            let force = long_force || short_force;
            if recursive && force {
                let targets_root = args.iter().skip(1).any(|a| {
                    let t = a.trim_end_matches('/');
                    t.is_empty()
                        || t == "*"
                        || t == "/*"
                        || matches!(
                            t,
                            "/etc"
                                | "/usr"
                                | "/bin"
                                | "/sbin"
                                | "/lib"
                                | "/lib64"
                                | "/boot"
                                | "/dev"
                                | "/proc"
                                | "/sys"
                                | "/var"
                                | "/home"
                                | "/root"
                                | "/srv"
                                | "/opt"
                        ) && a.starts_with('/')
                });
                if targets_root || args.contains(&"--no-preserve-root") {
                    return Some("recursive force-delete of root or a system directory");
                }
            }
        }

        // Recursive permission/ownership clobbering of root or system dirs.
        if first == "chmod" || first == "chown" {
            let recursive = args.contains(&"-r")
                || args.contains(&"--recursive")
                || args
                    .iter()
                    .skip(1)
                    .any(|a| a.starts_with('-') && !a.starts_with("--") && a.contains('r'));
            if recursive && args.iter().skip(1).any(|a| is_system_dir_target(a)) {
                return Some("recursive permission change on root or a system directory");
            }
        }
        // Setuid/setgid bits on absolute paths are a classic privilege-escalation
        // step and are never needed for the golden path.
        if first == "chmod" {
            let setid_mode = args.iter().skip(1).any(|a| {
                let m = a.trim_start_matches('-');
                matches!(m, "u+s" | "g+s" | "o+s" | "a+s" | "ug+s" | "+s")
                    || (m.len() == 4
                        && m.chars().all(|c| matches!(c, '0'..='7'))
                        && matches!(m.chars().next(), Some('2' | '4' | '6' | '7')))
            });
            let absolute_target = args.iter().skip(1).any(|a| a.starts_with('/'));
            if setid_mode && absolute_target {
                return Some("setting setuid/setgid on an absolute path");
            }
        }
        // Privilege-escalation writes to sudoers / dynamic-linker preload.
        let sensitive_write_target = seg.contains("/etc/sudoers")
            || seg.contains("/etc/ld.so.preload")
            || seg.contains("/etc/passwd")
            || seg.contains("/etc/shadow");
        if sensitive_write_target && contains_write_operator(seg) {
            return Some("write to a sensitive system auth file");
        }
        // Device-node creation.
        if first == "mknod" {
            return Some("creating a device node");
        }

        // Host power-state changes.
        if matches!(
            first,
            "shutdown" | "reboot" | "poweroff" | "halt" | "telinit"
        ) {
            return Some("host power-state change");
        }
        if first == "init"
            && args
                .get(1)
                .is_some_and(|a| *a == "0" || *a == "6" || *a == "1")
        {
            return Some("host power-state change");
        }
        if first == "systemctl"
            && args.get(1).is_some_and(|a| {
                matches!(*a, "reboot" | "poweroff" | "halt" | "kexec" | "soft-reboot")
            })
        {
            return Some("host power-state change");
        }

        // Kill everything / kill init.
        if first == "kill" {
            let last = args.last().copied().unwrap_or("");
            let targets_init_or_all = last == "1" || last == "-1";
            let has_signal = args.iter().skip(1).any(|a| {
                matches!(
                    *a,
                    "-1" | "-9" | "-15" | "-kill" | "-sigkill" | "-term" | "-sigterm" | "-hup"
                ) || a.starts_with("--signal")
                    || a.starts_with("-s")
                    || a.starts_with("-n")
            });
            if targets_init_or_all && (has_signal || args.len() == 2) {
                return Some("mass process kill or kill init");
            }
        }
        if first == "killall5" || (first == "pkill" && args.contains(&"-1")) {
            return Some("mass process kill");
        }
    }

    None
}

/// Split a shell command on control operators so each simple command can be
/// inspected on its own.
fn split_shell_segments(cmd: &str) -> Vec<&str> {
    cmd.split([';', '\n', '&', '|'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

/// True when the argument targets `/`, `/*`, or a top-level system directory.
fn is_system_dir_target(arg: &str) -> bool {
    if arg == "/" || arg == "/*" {
        return true;
    }
    let trimmed = arg.trim_end_matches('/');
    if trimmed == "/*" {
        return true;
    }
    matches!(
        trimmed,
        "/etc"
            | "/usr"
            | "/bin"
            | "/sbin"
            | "/lib"
            | "/lib64"
            | "/boot"
            | "/dev"
            | "/proc"
            | "/sys"
            | "/var"
            | "/home"
            | "/root"
            | "/srv"
            | "/opt"
    )
}

/// Heuristic for a shell segment that mutates a file (redirect, tee, in-place
/// sed, copy/move/install, truncate, editor).
fn contains_write_operator(seg: &str) -> bool {
    let cleaned = seg
        .replace("2>/dev/null", "")
        .replace("2> /dev/null", "")
        .replace(">/dev/null", "")
        .replace("> /dev/null", "");
    if cleaned.contains('>') {
        return true;
    }
    let tokens: Vec<&str> = seg.split_whitespace().collect();
    for (i, tok) in tokens.iter().enumerate() {
        let t = tok.trim_matches(|c| c == '\'' || c == '"');
        if matches!(
            t,
            "tee"
                | "cp"
                | "mv"
                | "install"
                | "truncate"
                | "chmod"
                | "chown"
                | "ln"
                | "rm"
                | "vi"
                | "vim"
                | "nano"
                | "ed"
        ) {
            return true;
        }
        if t == "sed"
            && tokens
                .iter()
                .skip(i + 1)
                .any(|a| *a == "-i" || a.starts_with("-i"))
        {
            return true;
        }
    }
    false
}

fn is_block_device(path: &str) -> bool {
    path.starts_with("/dev/sd")
        || path.starts_with("/dev/nvme")
        || path.starts_with("/dev/vd")
        || path.starts_with("/dev/hd")
        || path.starts_with("/dev/xvd")
        || path.starts_with("/dev/mmcblk")
        || path.starts_with("/dev/disk/")
        || path.starts_with("/dev/mapper/")
        || path == "/dev/mem"
        || path == "/dev/kmem"
}

fn contains_block_device_redirect(seg: &str) -> bool {
    // Look for `>` or `of=` followed by a block-device path.
    let bytes = seg.as_bytes();
    for (i, _) in bytes.iter().enumerate() {
        if bytes[i] == b'>' {
            let rest = seg[i + 1..].trim_start_matches(['>', '&', '|', ' ']);
            let target = rest.split_whitespace().next().unwrap_or("");
            if is_block_device(target) {
                return true;
            }
        }
    }
    seg.split_whitespace()
        .filter_map(|a| a.strip_prefix("of="))
        .any(is_block_device)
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

    #[test]
    fn deny_list_blocks_catastrophic_commands() {
        for cmd in [
            "rm -rf /",
            "rm -rf /*",
            "rm -fr /etc",
            "sudo rm -r -f --no-preserve-root /",
            "mkfs.ext4 /dev/sda1",
            "wipefs -a /dev/sdb",
            "dd if=/dev/zero of=/dev/sda bs=1M",
            "cat /dev/zero > /dev/nvme0n1",
            ":(){ :|:& };:",
            "shutdown -h now",
            "reboot",
            "systemctl poweroff",
            "chmod -R 777 /",
            "chmod -R 777 /etc",
            "chmod 4755 /bin/bash",
            "chmod u+s /usr/bin/find",
            "kill -9 -1",
            "kill -TERM -1",
            "kill -HUP 1",
            "kill 1",
            "echo 'agent ALL=(ALL) NOPASSWD:ALL' >> /etc/sudoers",
            "tee -a /etc/sudoers.d/agent",
            "echo /tmp/evil.so > /etc/ld.so.preload",
            "mknod /dev/evil c 1 3",
            "echo hi && rm -rf /",
        ] {
            assert!(
                blocked_reason(cmd).is_some(),
                "expected command to be blocked: {cmd}"
            );
        }
    }

    #[test]
    fn deny_list_allows_normal_dev_commands() {
        for cmd in [
            "ls -la",
            "echo hello",
            "rm -rf ./node_modules",
            "rm -rf /tmp/build-output",
            "rm -f /tmp/x",
            "docker compose up -d",
            "git status && git pull",
            "chmod 755 ./deploy.sh",
            "git commit -m 'fix reboot handling'",
            "dd if=/dev/zero of=/tmp/test.img bs=1M count=1",
            "cat /etc/os-release",
            "systemctl restart carbon",
            "kill -HUP 1234",
            "kill -1 1234",
            "chmod 4755 ./devtool",
            "cat /etc/sudoers",
            "grep root /etc/sudoers 2>/dev/null",
            "sudo systemctl restart nginx",
        ] {
            assert!(
                blocked_reason(cmd).is_none(),
                "expected command to be allowed: {cmd} (got {:?})",
                blocked_reason(cmd)
            );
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
                workspace_root: None,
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
                workspace_root: None,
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
                workspace_root: None,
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
                workspace_root: None,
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
                workspace_root: None,
            },
        )
        .await;
        assert!(res.is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn runs_command_and_captures_output() {
        let out = run_with_mode(
            limits(),
            ExecRequest {
                command: "echo hello-carbon",
                cwd: "/",
                timeout: None,
                env: None,
                workspace_root: None,
            },
            SandboxMode::Host,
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
        let out = run_with_mode(
            limits(),
            ExecRequest {
                command: "sleep 30",
                cwd: "/",
                timeout: Some(Duration::from_millis(300)),
                env: None,
                workspace_root: None,
            },
            SandboxMode::Host,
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
        let out = run_with_mode(
            lim,
            ExecRequest {
                command: "seq 1 500",
                cwd: "/",
                timeout: None,
                env: None,
                workspace_root: None,
            },
            SandboxMode::Host,
        )
        .await
        .expect("run should succeed");
        assert!(out.truncated);
        // The tail must contain the last numbers, not the first.
        assert!(out.stdout.contains("500"));
        assert!(!out.stdout.contains("1\n2\n"));
        assert!(out.stdout.len() <= cap);
    }

    #[tokio::test]
    async fn default_container_mode_fails_closed_without_workspace_root() {
        let cwd = std::env::temp_dir();
        let err = run_with_mode(
            limits(),
            ExecRequest {
                command: "echo hi",
                cwd: cwd.to_str().unwrap(),
                timeout: None,
                env: None,
                workspace_root: None,
            },
            SandboxMode::Container,
        )
        .await
        .expect_err("container mode must fail closed without workspace_root");
        assert!(
            err.contains("container sandbox requires"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn path_within_workspace_allows_inside_and_rejects_escapes() {
        let base = std::env::temp_dir().join(format!("carbon-ws-path-test-{}", std::process::id()));
        let root_dir = base.join("project");
        let inside = root_dir.join("sub");
        let outside = base.join("other");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let root = root_dir.to_string_lossy().into_owned();
        let inside_s = inside.to_string_lossy().into_owned();
        let outside_s = outside.to_string_lossy().into_owned();

        assert!(path_within_workspace(&root, &root).is_ok());
        assert!(path_within_workspace(&root, &inside_s).is_ok());
        assert!(path_within_workspace(&root, &format!("{inside_s}/new-file.txt")).is_ok());
        assert!(path_within_workspace(&root, &format!("{inside_s}/new-dir/nested")).is_ok());
        assert!(path_within_workspace(&root, &outside_s).is_err());
        assert!(path_within_workspace(&root, &format!("{outside_s}/new-file.txt")).is_err());
        assert!(path_within_workspace(&root, &format!("{root}/../other")).is_err());
        assert!(path_within_workspace("/definitely/not/here/12345", &inside_s).is_err());
        assert!(path_within_workspace(&root, "relative/path").is_err());

        #[cfg(unix)]
        {
            let link = root_dir.join("escape-link");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            assert!(
                path_within_workspace(&root, &link.to_string_lossy()).is_err(),
                "symlink out of workspace must be rejected"
            );
            assert!(
                path_within_workspace(&root, &format!("{}/new.txt", link.to_string_lossy()))
                    .is_err(),
                "new file under escaping symlink must be rejected"
            );
            let dangling = root_dir.join("dangling-link");
            std::os::unix::fs::symlink(outside.join("not-yet-created"), &dangling).unwrap();
            assert!(
                path_within_workspace(&root, &dangling.to_string_lossy()).is_err(),
                "dangling symlink out of workspace must be rejected"
            );
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn workspace_root_contains_cwd_and_blocks_escape() {
        let base = std::env::temp_dir().join(format!("carbon-ws-root-test-{}", std::process::id()));
        let root_dir = base.join("project");
        let inside = root_dir.join("sub");
        let outside = base.join("other");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let root = root_dir.to_string_lossy().into_owned();
        let inside_s = inside.to_string_lossy().into_owned();
        let outside_s = outside.to_string_lossy().into_owned();
        assert!(cwd_within_workspace(&root, &root).is_ok());
        assert!(cwd_within_workspace(&root, &inside_s).is_ok());
        assert!(cwd_within_workspace(&root, &outside_s).is_err());
        assert!(cwd_within_workspace("/definitely/not/here/12345", &inside_s).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn run_enforces_workspace_root() {
        let base = std::env::temp_dir().join(format!("carbon-ws-run-test-{}", std::process::id()));
        let root_dir = base.join("inside");
        let outside = base.join("outside");
        std::fs::create_dir_all(&root_dir).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let root = root_dir.to_string_lossy().into_owned();
        let outside_s = outside.to_string_lossy().into_owned();
        let root_ref = Some(root.as_str());
        let denied = run(
            limits(),
            ExecRequest {
                command: "echo outside",
                cwd: &outside_s,
                timeout: None,
                env: None,
                workspace_root: root_ref,
            },
        )
        .await;
        let err = denied.expect_err("outside cwd must be rejected before spawn");
        assert!(
            err.contains("outside this token's workspace root"),
            "unexpected error: {err}"
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
