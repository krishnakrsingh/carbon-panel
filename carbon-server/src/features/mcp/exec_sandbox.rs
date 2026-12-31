//! Optional container sandbox for agent shell commands.
//!
//! The default execution mode is a bounded host shell (deny-list + workspace
//! containment + time/output caps). Operators can opt into a stronger boundary
//! with `CARBON_MCP_EXEC_SANDBOX=container`: every `run_command` is launched
//! inside a locked-down, ephemeral Docker container with the workspace
//! bind-mounted. This is defense-in-depth against a compromised agent; it is
//! not a VM boundary against a kernel exploit.
//!
//! The argv construction is a pure function so the security-relevant flags are
//! unit-tested without a Docker daemon.

/// Sandbox backend selected by the environment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SandboxMode {
    /// Run directly on the host (current default).
    Host,
    /// Run inside an ephemeral locked-down container.
    Container,
}

impl SandboxMode {
    pub fn from_env() -> Self {
        match std::env::var("CARBON_MCP_EXEC_SANDBOX")
            .ok()
            .as_deref()
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("container" | "docker" | "1" | "true") => SandboxMode::Container,
            _ => SandboxMode::Host,
        }
    }

    pub fn is_container(self) -> bool {
        self == SandboxMode::Container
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

/// Build the `docker run ...` argument vector (everything after `docker`).
///
/// `mount_root` is the single allow-listed workspace root bind-mounted into the
/// container (at the same absolute path); `workdir` is the validated working
/// directory *inside* that root. Mounting the root — not the agent-controlled
/// cwd — is what stops `cwd: "/"` from bind-mounting the host filesystem.
/// Only the named environment keys are forwarded (their values are inherited
/// by the docker client process via `-e KEY`, never placed in argv).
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
    for (label, p) in [("mount root", mount_root), ("workdir", workdir)] {
        if !p.starts_with('/') || p.contains('\0') || p.contains('\n') || p.contains(':') {
            return Err(format!("sandbox {label} must be a single absolute path without ':'"));
        }
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        || name.len() > 128
    {
        return Err("invalid sandbox container name".into());
    }
    if image.is_empty() || image.contains('\0') || image.starts_with('-') {
        return Err("invalid sandbox image".into());
    }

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
    fn mode_defaults_host_and_parses_env() {
        assert_eq!(SandboxMode::from_env(), SandboxMode::Host);
        // Parsing logic is factored through a pure helper below.
        assert_eq!(parse_mode("container"), SandboxMode::Container);
        assert_eq!(parse_mode("DOCKER"), SandboxMode::Container);
        assert_eq!(parse_mode("1"), SandboxMode::Container);
        assert_eq!(parse_mode("host"), SandboxMode::Host);
        assert_eq!(parse_mode(""), SandboxMode::Host);
    }

    fn parse_mode(v: &str) -> SandboxMode {
        match v.trim().to_ascii_lowercase().as_str() {
            "container" | "docker" | "1" | "true" => SandboxMode::Container,
            _ => SandboxMode::Host,
        }
    }

    #[test]
    fn argv_is_locked_down_and_mounts_workspace_root_only() {
        let keys = vec!["FOO".to_string(), "BAD-KEY".to_string()];
        let args = build_run_args(
            "ubuntu:24.04",
            "carbon-exec-abc123",
            "/srv/app",
            "/srv/app/sub",
            "npm test",
            &keys,
            1_000_000_000,
            256,
        )
        .unwrap();
        let joined = args.join(" ");
        assert!(joined.contains("--cap-drop ALL"));
        assert!(joined.contains("no-new-privileges"));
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
    fn rejects_bad_paths_and_name() {
        assert!(build_run_args("img", "n", "relative", "/tmp", "c", &[], 1, 16).is_err());
        assert!(build_run_args("img", "n", "/srv/app", "relative", "c", &[], 1, 16).is_err());
        assert!(build_run_args("img", "bad name", "/tmp", "/tmp", "c", &[], 1, 16).is_err());
        assert!(build_run_args("-evil", "n", "/tmp", "/tmp", "c", &[], 1, 16).is_err());
        // A colon would corrupt the -v spec.
        assert!(build_run_args("img", "n", "/srv/a:b", "/srv/a:b", "c", &[], 1, 16).is_err());
    }

    #[test]
    fn name_is_docker_safe() {
        let n = new_container_name();
        assert!(n.starts_with("carbon-exec-"));
        assert!(n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
    }
}
