//! MCP tool input parameter structs and JSON Schema definitions.
//! Extracted from `mcp/tools.rs`.

use serde::Deserialize;
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// Tool input schemas
// ---------------------------------------------------------------------------

macro_rules! input {
    ($(#[$m:meta])* $name:ident { $($body:tt)* }) => {
        #[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
        #[schemars(crate = "rmcp::schemars")]
        $(#[$m])*
        pub struct $name { $($body)* }
    };
}

input!(
    /// Identifier of a container, image, volume, network, deploy pipeline or cron job.
    IdInput {
        pub id: String,
    }
);

input!(
    /// Database container id plus the database name to act on.
    DatabaseNameInput {
        pub id: String,
        pub name: String,
    }
);

input!(
    /// Stack name plus dotenv content (KEY=value lines). Values are write-only.
    StackEnvInput {
        pub id: String,
        pub env: String,
    }
);

input!(
    /// Stack name plus the public domain and host port to publish it on.
    PublishStackInput {
        pub id: String,
        pub domain: String,
        pub port: u16,
    }
);

input!(
    /// Single iptables ACCEPT rule: add/delete, tcp/udp, port, optional source CIDR, direction, dry-run preview.
    FirewallRuleInput {
        pub action: String,
        pub protocol: String,
        pub port: u16,
        pub source: Option<String>,
        pub direction: Option<String>,
        pub dry_run: Option<bool>,
    }
);

input!(
    /// Container id / name together with the action to apply.
    ContainerActionInput {
        pub id: String,
        /// One of `start`, `stop`, `restart`, `remove`.
        pub action: String,
    }
);

input!(
    /// Container log request.
    ContainerLogsInput {
        pub id: String,
        /// Number of trailing lines (default 150, max 1000).
        #[serde(default)]
        pub tail: Option<u32>,
    }
);

input!(
    /// Create a detached container.
    ContainerCreateInput {
        pub name: String,
        pub image: String,
        #[serde(default)]
        pub ports: Option<Vec<String>>,
        #[serde(default)]
        pub env: Option<Vec<String>>,
        #[serde(default)]
        pub volumes: Option<Vec<String>>,
        #[serde(default)]
        pub restart: Option<String>,
    }
);

input!(
    /// Deploy a docker-compose stack from an inline YAML definition.
    ComposeDeployInput {
        pub name: String,
        /// Full compose file contents.
        pub yaml: String,
    }
);

input!(
    /// Pull an image from a registry.
    PullImageInput {
        pub image: String,
    }
);

input!(
    /// Managed service (systemd unit) action.
    ServiceActionInput {
        /// Must be one of the allowlisted units (`docker`, `nginx`, `caddy`, …).
        pub name: String,
        /// One of `start`, `stop`, `restart`.
        pub action: String,
    }
);

input!(
    /// Process listing filters.
    ProcessQueryInput {
        #[serde(default)]
        pub q: Option<String>,
        /// `cpu` (default), `mem`, `pid` or `name`.
        #[serde(default)]
        pub sort: Option<String>,
        #[serde(default)]
        pub limit: Option<usize>,
    }
);

input!(
    /// Send a signal to a process (protected system processes are refused).
    PidSignalInput {
        pub pid: u32,
        /// `TERM` (default), `KILL`, `HUP`, `STOP` or `CONT`.
        #[serde(default)]
        pub signal: Option<String>,
    }
);

input!(
    /// systemd journal query.
    JournalQueryInput {
        #[serde(default)]
        pub unit: Option<String>,
        #[serde(default)]
        pub priority: Option<String>,
        #[serde(default)]
        pub lines: Option<u32>,
        /// Case-insensitive substring filter.
        #[serde(default)]
        pub q: Option<String>,
    }
);

input!(
    /// Installed package query.
    PkgQueryInput {
        #[serde(default)]
        pub q: Option<String>,
        #[serde(default)]
        pub limit: Option<usize>,
    }
);

input!(
    /// A single absolute path.
    PathQueryInput {
        #[serde(default)]
        pub path: Option<String>,
    }
);

input!(
    /// Absolute path of a file to read (max 2 MiB, UTF-8).
    ReadFileInput {
        pub path: String,
    }
);

input!(
    /// Write (create or overwrite) a UTF-8 file.
    WriteFileInput {
        pub path: String,
        pub content: String,
    }
);

input!(
    /// Create a directory (parents included).
    MkdirInput {
        pub path: String,
    }
);

input!(
    /// Move or rename a path.
    RenameInput {
        pub from: String,
        pub to: String,
    }
);

input!(
    /// Delete a single file or directory (protected system paths are refused).
    DeleteInput {
        pub path: String,
    }
);

input!(
    /// Delete several paths in one call.
    BulkDeleteInput {
        pub paths: Vec<String>,
    }
);

input!(
    /// Change POSIX permissions.
    ChmodInput {
        pub path: String,
        /// Octal mode, e.g. `0644` or `755`.
        pub mode: String,
    }
);

input!(
    /// Create a `.tar.gz` or `.zip` archive.
    CompressInput {
        pub paths: Vec<String>,
        pub output: String,
    }
);

input!(
    /// Extract a `.tar.gz` or `.zip` archive.
    ExtractInput {
        pub path: String,
        pub dest: String,
    }
);

input!(
    /// Register a git-backed deploy pipeline.
    DeployCreateInput {
        pub name: String,
        /// `https://…` or `git@…`.
        pub repo_url: String,
        #[serde(default)]
        pub branch: Option<String>,
        #[serde(default)]
        pub compose_file: Option<String>,
        /// compose | dockerfile | static (default compose).
        #[serde(default)]
        pub target_type: Option<String>,
        /// Dotenv content injected at deploy time (write-only in listings).
        #[serde(default)]
        pub env_vars: Option<String>,
        #[serde(default)]
        pub app_port: Option<u16>,
        #[serde(default)]
        pub build_command: Option<String>,
        /// Required for static target.
        #[serde(default)]
        pub domain: Option<String>,
        #[serde(default)]
        pub dockerfile: Option<String>,
    }
);

input!(
    /// Register a recurring command.
    CronCreateInput {
        pub name: String,
        pub command: String,
        /// Interval in minutes (>= 1).
        pub interval_mins: u64,
    }
);

input!(
    /// Create a host backup archive.
    BackupCreateInput {
        /// `config`, `compose` or an absolute path.
        #[serde(default)]
        pub target: Option<String>,
        #[serde(default)]
        pub label: Option<String>,
    }
);

input!(
    /// Restore a `.sql.gz` database backup archive into a SQL database.
    RestoreDbBackupInput {
        /// Backup archive file name (e.g. `carbon-myapp-db-1700000000.sql.gz`).
        pub backup_name: String,
        /// Database container id or name (e.g. `carbon-db-myapp`).
        pub container_id: String,
        /// Target database name inside the container.
        pub database: String,
    }
);

input!(
    /// Publish a Cloudflare Tunnel route for a local service.
    PublishRouteInput {
        pub subdomain: String,
        /// Local origin, e.g. `http://127.0.0.1:3000`.
        pub service: String,
        #[serde(default)]
        pub protect_access: Option<bool>,
        #[serde(default)]
        pub allow_email: Option<String>,
    }
);

input!(
    /// Remove a published Tunnel route.
    DeleteRouteInput {
        pub hostname: String,
    }
);

input!(
    /// Cloudflare Tunnel account credentials.
    TunnelConfigInput {
        pub account_id: String,
        pub zone_id: String,
        pub zone_name: String,
        pub tunnel_id: String,
        pub api_token: String,
    }
);

input!(
    /// Recursive file-name search (depth <= 4, max 100 hits).
    SearchFilesInput {
        #[serde(default)]
        pub path: Option<String>,
        pub q: String,
    }
);

input!(
    /// Execute a shell command on the managed host.
    RunCommandInput {
        /// Command line, executed via `/bin/sh -lc`.
        pub command: String,
        /// Absolute working directory; defaults to the panel workspace.
        #[serde(default)]
        pub cwd: Option<String>,
        /// Wall-clock timeout in seconds (clamped to the panel maximum).
        #[serde(default)]
        pub timeout_secs: Option<u64>,
        /// Extra environment variables.
        #[serde(default)]
        pub env: Option<HashMap<String, String>>,
    }
);

input!(
    /// Host power action.
    PowerInput {
        /// `reboot` or `poweroff`.
        pub action: String,
    }
);

input!(
    /// Switch default exposure mode and optional Cloudflare Tunnel toggle.
    SetExposureModeInput {
        /// `direct` or `tunnel`.
        pub exposure_mode: String,
        #[serde(default)]
        pub cloudflare_enabled: Option<bool>,
        #[serde(default)]
        pub public_url: Option<String>,
    }
);

input!(
    /// Check DNS propagation for a domain against this VPS public IP.
    DnsCheckInput {
        pub host: String,
    }
);

input!(
    /// Unified publish across Direct VPS (Nginx) and Cloudflare Tunnel.
    PublishAppInput {
        pub name: String,
        #[serde(default)]
        pub host: Option<String>,
        pub upstream_url: String,
        #[serde(default)]
        pub mode: Option<String>,
        #[serde(default)]
        pub protect_access: Option<bool>,
        #[serde(default)]
        pub allow_email: Option<String>,
    }
);

input!(
    /// Shallow-clone a Git repository and auto-detect stack/Dockerfile.
    DetectRepoInput {
        pub repo_url: String,
        #[serde(default)]
        pub branch: Option<String>,
    }
);

input!(
    /// Roll back a deploy pipeline to its previous retained image tag.
    RollbackDeployInput {
        pub id: String,
    }
);

input!(
    /// One-click install `cloudflared` and bootstrap a named Cloudflare Tunnel.
    TunnelBootstrapInput {
        pub api_token: String,
        pub account_id: String,
        pub zone_id: String,
        pub zone_name: String,
        #[serde(default)]
        pub tunnel_id: Option<String>,
        #[serde(default)]
        pub tunnel_name: Option<String>,
        #[serde(default)]
        pub expose_panel: Option<bool>,
        #[serde(default)]
        pub allow_email: Option<String>,
    }
);

input!(
    /// Exact search-and-replace patch for a file.
    PatchFileInput {
        pub path: String,
        pub target: String,
        pub replacement: String,
        pub replace_all: Option<bool>,
        pub dry_run: Option<bool>,
    }
);

input!(
    /// Start an async background shell job.
    StartJobInput {
        pub command: String,
        pub cwd: Option<String>,
    }
);

input!(
    /// Ordered multi-step shell script.
    BatchExecInput {
        pub commands: Vec<String>,
        pub cwd: Option<String>,
        pub stop_on_error: Option<bool>,
    }
);

input!(
    /// Durable note appended to the server runbook.
    RunbookNoteInput {
        pub note: String,
    }
);

input!(
    /// Create a DB user with optional password, database, privilege preset, and host pattern.
    DbUserCreateInput {
        pub id: String,
        pub username: String,
        pub password: Option<String>,
        pub database: Option<String>,
        pub privilege: Option<String>,
        pub host: Option<String>,
    }
);

input!(
    /// Drop a DB user by container id and username.
    DbUserDropInput {
        pub id: String,
        pub username: String,
        pub host: Option<String>,
    }
);

input!(
    /// Terminate a DB query/connection PID.
    DbKillInput {
        pub id: String,
        pub pid: u64,
    }
);

input!(
    /// Ban an IP address with optional fail2ban jail, reason, and TTL hours.
    BanIpInput {
        pub ip: String,
        pub jail: Option<String>,
        pub reason: Option<String>,
        pub ttl_hours: Option<u64>,
    }
);

input!(
    /// Arguments for the `deploy_project` prompt.
    DeployProjectArgs {
        /// Local directory, archive path or git URL of the project to deploy.
        pub path: String,
        /// Preferred runtime: `auto` (default), `docker`, `compose`, `node`, `python` or `systemd`.
        #[serde(default)]
        pub runtime: Option<String>,
        /// TCP port the service should listen on (auto-detected when omitted).
        #[serde(default)]
        pub port: Option<u16>,
        /// Extra constraints or notes the agent must respect (domains, secrets, …).
        #[serde(default)]
        pub notes: Option<String>,
    }
);

input!(
    /// Scheduled backup policy (`daily` or `weekly`) with retention pruning.
    BackupPolicyCreateInput {
        /// Human-readable policy name (e.g. `myapp-daily`).
        pub name: String,
        /// Target: `config`, `compose`, absolute path, or `db:<container_id>:<db_name>`.
        pub target: String,
        /// Optional archive filename label.
        #[serde(default)]
        pub label: Option<String>,
        /// `"daily"` (default) or `"weekly"`.
        #[serde(default)]
        pub interval: Option<String>,
        /// Number of snapshots to retain (default 7, range 1..=50).
        #[serde(default)]
        pub retention: Option<usize>,
        /// Optional cloud destination name or `user@host:/path`.
        #[serde(default)]
        pub destination: Option<String>,
        #[serde(default)]
        pub enabled: Option<bool>,
    }
);

input!(
    /// Arguments for the `diagnose_host` prompt.
    DiagnoseHostArgs {
        /// Service, unit, port, container or path to focus the investigation on.
        #[serde(default)]
        pub target: Option<String>,
        /// Free-form description of the symptom the agent should investigate.
        #[serde(default)]
        pub symptom: Option<String>,
    }
);

input!(
    /// Arguments for the `golden_path` prompt.
    GoldenPathArgs {
        /// Git repository URL to deploy. Omit to use the operator's chosen app.
        #[serde(default)]
        pub repo_url: Option<String>,
        /// Domain to publish. Omit to let Carbon derive one from the host IP.
        #[serde(default)]
        pub domain: Option<String>,
    }
);
