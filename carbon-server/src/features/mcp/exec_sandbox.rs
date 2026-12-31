//! Container sandbox for agent shell commands (`run_command`, `start_job`).
//!
//! Container isolation is the **default** execution mode: every agent shell
//! command runs inside an ephemeral, locked-down Docker container with:
//! - `--cap-drop ALL`
//! - `--security-opt no-new-privileges`
//! - `--read-only` rootfs + `--tmpfs /tmp:nosuid,nodev,size=64m`
//! - `--network none` (overridable via `CARBON_MCP_EXEC_SANDBOX_NETWORK`)
//! - `--user 65534:65534` (overridable via `CARBON_MCP_EXEC_SANDBOX_USER`)
//! - `--pids-limit` and `--memory` caps
//! - only the token's `workspace_root` bind-mounted
//!
//! Static deny-lists in `exec.rs` are secondary defense-in-depth — the OS
//! container boundary is what stops obfuscated shell/interpreter bypasses.
//! Operators may explicitly opt out with `CARBON_MCP_EXEC_SANDBOX=host` (which
//! logs a loud warning).
//!
//! The argv construction is a pure function so security-relevant flags are
//! unit-tested without a Docker daemon.

/// Sandbox backend selected by the environment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SandboxMode {
    /// Run directly on the host (explicit opt-out only).
    Host,
    /// Run inside an ephemeral locked-down container (default).
    Container,
}

impl SandboxMode {
    pub fn from_env() -> Self {
        let raw = std::env::var("CARBON_MCP_EXEC_SANDBOX").ok();
        parse_mode(raw.as_deref())
    }

    pub fn is_container(self) -> bool {
        self == SandboxMode::Container
    }
}

/// Pure mode parser: defaults to [`SandboxMode::Container`] unless explicitly
/// opted out via `host`, `unsafe-host`, `none`, `0`, or `false`.
pub fn parse_mode(raw: Option<&str>) -> SandboxMode {
    match raw
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("host" | "unsafe-host" | "none" | "0" | "false") => SandboxMode::Host,
        _ => SandboxMode::Container,
    }
}

/// Container image used for sandboxed commands.
pub fn sandbox_image() -> String {
    std::env::var("CARBON_MCP_EXEC_SANDBOX_IMAGE")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "ubuntu:24.04".to_string())
}

/// Container network mode (`none` by default to prevent exfiltration/SSRF).
pub fn sandbox_network() -> String {
    std::env::var("CARBON_MCP_EXEC_SANDBOX_NETWORK")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "none".to_string())
}

/// Container user (`65534:65534` nobody:nogroup by default).
pub fn sandbox_user() -> String {
    std::env::var("CARBON_MCP_EXEC_SANDBOX_USER")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "65534:65534".to_string())
}

/// Resource caps for sandbox containers (kept conservative; overridable via env
/// for hosts that need more headroom).
pub fn sandbox_memory_bytes() -> u64 {
    std::env::var("CARBON_MCP_EXEC_SANDBOX_MEMORY")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|n| *n >= 64 * 1024 * 1024)
        .unwrap_or(1_073_741_824) // 1 GiB
}

pub fn sandbox_pids_limit() -> u32 {
    std::env::var("CARBON_MCP_EXEC_SANDBOX_PIDS")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|n| *n >= 16)
        .unwrap_or(256)
}

/// Generate a unique, Docker-safe container name.
pub fn new_container_name() -> String {
    format!(
        "carbon-exec-{}",
        crate::features::identity::auth::random_hex(6)
    )
}

/// Minimal PATH given to the docker client launcher after `env_clear`.
pub const DOCKER_LAUNCHER_PATH: &str =
    "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/// Validate a simple Docker option token (no leading `-`, no whitespace/NUL).
fn valid_token(s: &str, label: &str) -> Result<(), String> {
    if s.is_empty()
        || s.starts_with('-')
        || s.contains('\0')
        || s.contains('\n')
        || s.chars()
            .any(|c| !(c.is_ascii_alphanumeric() || matches!(c, ':' | '-' | '_' | '.')))
    {
        return Err(format!("invalid sandbox {label}"));
    }
    Ok(())
}

/// Build the `docker run ...` argument vector (everything after `docker`).
///
/// `mount_root` is the single allow-listed workspace root bind-mounted into the
/// container (at the same absolute path); `workdir` is the validated working
/// directory *inside* that root. Mounting the root — not the agent-controlled
/// cwd — stops `cwd: "/"` from bind-mounting the host filesystem.
/// Only the named environment keys are forwarded (their values are inherited
/// by the docker client process via `-e KEY`, never placed in argv).
#[allow(clippy::too_many_arguments)]
pub fn build_run_args(
    image: &str,
    name: &str,
    mount_root: &str,
    workdir: &str,
    command: &str,
    env_keys: &[String],
    memory_bytes: u64,
    pids_limit: u32,
) -> Result<Vec<String>, String> {
    build_run_args_with_options(
        image,
        name,
        mount_root,
        workdir,
        command,
        env_keys,
        memory_bytes,
        pids_limit,
        &sandbox_network(),
        &sandbox_user(),
    )
}

/// Full builder exposing network and user flags explicitly for deterministic
/// unit tests.
#[allow(clippy::too_many_arguments)]
pub fn build_run_args_with_options(
    image: &str,
    name: &str,
    mount_root: &str,
    workdir: &str,
    command: &str,
    env_keys: &[String],
    memory_bytes: u64,
    pids_limit: u32,
    network: &str,
    user: &str,
) -> Result<Vec<String>, String> {
    for (label, p) in [("mount root", mount_root), ("workdir", workdir)] {
        if !p.starts_with('/') || p.contains('\0') || p.contains('\n') || p.contains(':') {
            return Err(format!(
                "sandbox {label} must be a single absolute path without ':'"
            ));
        }
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        || name.is_empty()
        || name.len() > 128
    {
        return Err("invalid sandbox container name".into());
    }
    if image.is_empty() || image.contains('\0') || image.starts_with('-') {
        return Err("invalid sandbox image".into());
    }
    valid_token(network, "network")?;
    valid_token(user, "user")?;

    let mut args: Vec<String> = vec![
        "run".into(),
        "--rm".into(),
        "--init".into(),
        "--name".into(),
        name.into(),
        // Lock the container down.
        "--cap-drop".into(),
        "ALL".into(),
        "--security-opt".into(),
        "no-new-privileges".into(),
        "--read-only".into(),
        "--tmpfs".into(),
        "/tmp:nosuid,nodev,size=64m".into(),
        "--network".into(),
        network.into(),
        "--user".into(),
        user.into(),
        "--pids-limit".into(),
        pids_limit.to_string(),
        "--memory".into(),
        memory_bytes.to_string(),
        // Only the allow-listed workspace root is mounted.
        "-v".into(),
        format!("{mount_root}:{mount_root}"),
        "-w".into(),
        workdir.into(),
    ];
    for key in env_keys {
        // Forward by name only; docker reads the value from the client env.
        if key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !key.is_empty() {
            args.push("-e".into());
            args.push(key.clone());
        }
    }
    args.push(image.to_string());
    args.push("/bin/sh".into());
    args.push("-lc".into());
    args.push(command.to_string());
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_defaults_container_and_requires_explicit_host_opt_out() {
        assert_eq!(parse_mode(None), SandboxMode::Container);
        assert_eq!(parse_mode(Some("")), SandboxMode::Container);
        assert_eq!(parse_mode(Some("container")), SandboxMode::Container);
        assert_eq!(parse_mode(Some("DOCKER")), SandboxMode::Container);
        assert_eq!(parse_mode(Some("1")), SandboxMode::Container);
        assert_eq!(parse_mode(Some("host")), SandboxMode::Host);
        assert_eq!(parse_mode(Some("unsafe-host")), SandboxMode::Host);
        assert_eq!(parse_mode(Some("0")), SandboxMode::Host);
        assert_eq!(parse_mode(Some("false")), SandboxMode::Host);
    }

    #[test]
    fn argv_is_locked_down_and_mounts_workspace_root_only() {
        let keys = vec!["FOO".to_string(), "BAD-KEY".to_string()];
        let args = build_run_args_with_options(
            "ubuntu:24.04",
            "carbon-exec-abc123",
            "/srv/app",
            "/srv/app/sub",
            "npm test",
            &keys,
            1_000_000_000,
            256,
            "none",
            "65534:65534",
        )
        .unwrap();
        let joined = args.join(" ");
        assert!(joined.contains("--cap-drop ALL"));
        assert!(joined.contains("no-new-privileges"));
        assert!(joined.contains("--read-only"));
        assert!(joined.contains("--tmpfs /tmp:nosuid,nodev,size=64m"));
        assert!(joined.contains("--network none"));
        assert!(joined.contains("--user 65534:65534"));
        assert!(joined.contains("--pids-limit 256"));
        // The root is mounted, not the agent-controlled subdir/cwd.
        assert!(joined.contains("-v /srv/app:/srv/app"));
        assert!(!joined.contains("-v /srv/app/sub"));
        assert!(joined.contains("-w /srv/app/sub"));
        assert!(joined.contains("--memory 1000000000"));
        // Valid key forwarded by name; invalid key skipped.
        assert!(args.windows(2).any(|w| w[0] == "-e" && w[1] == "FOO"));
        assert!(!joined.contains("BAD-KEY"));
        // Command is the trailing shell invocation.
        assert_eq!(args[args.len() - 1], "npm test");
        assert_eq!(args[args.len() - 2], "-lc");
        assert_eq!(args[args.len() - 3], "/bin/sh");
        assert_eq!(args[args.len() - 4], "ubuntu:24.04");
    }

    #[test]
    fn rejects_bad_paths_name_network_and_user() {
        assert!(build_run_args_with_options(
            "img",
            "n",
            "relative",
            "/tmp",
            "c",
            &[],
            1,
            16,
            "none",
            "65534:65534"
        )
        .is_err());
        assert!(build_run_args_with_options(
            "img",
            "n",
            "/srv/app",
            "relative",
            "c",
            &[],
            1,
            16,
            "none",
            "65534:65534"
        )
        .is_err());
        assert!(build_run_args_with_options(
            "img",
            "bad name",
            "/tmp",
            "/tmp",
            "c",
            &[],
            1,
            16,
            "none",
            "65534:65534"
        )
        .is_err());
        assert!(build_run_args_with_options(
            "-evil",
            "n",
            "/tmp",
            "/tmp",
            "c",
            &[],
            1,
            16,
            "none",
            "65534:65534"
        )
        .is_err());
        assert!(build_run_args_with_options(
            "img",
            "n",
            "/srv/a:b",
            "/srv/a:b",
            "c",
            &[],
            1,
            16,
            "none",
            "65534:65534"
        )
        .is_err());
        assert!(build_run_args_with_options(
            "img",
            "n",
            "/tmp",
            "/tmp",
            "c",
            &[],
            1,
            16,
            "--privileged",
            "65534:65534"
        )
        .is_err());
        assert!(build_run_args_with_options(
            "img",
            "n",
            "/tmp",
            "/tmp",
            "c",
            &[],
            1,
            16,
            "none",
            "0 0"
        )
        .is_err());
    }

    #[test]
    fn name_is_docker_safe() {
        let n = new_container_name();
        assert!(n.starts_with("carbon-exec-"));
        assert!(n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
    }
}
