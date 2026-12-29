//! MCP tool surface for Carbon Panel.
//!
//! Every tool reuses the panel's existing domain handlers, so an agent reaches
//! exactly the same, already-hardened code paths the web UI uses (allowlists,
//! path sandboxing, protected-process guards, …). On top of that the MCP layer
//! adds a second, independent authorisation pass:
//!
//! * the bearer token is verified before a session is created (see
//!   [`super::require_mcp_auth`]);
//! * each tool call is checked against the *scope* required by that tool
//!   ([`required_scope`]) using the principal injected into the HTTP request;
//! * `tools/list` is filtered so an agent only ever sees the tools its token
//!   may actually invoke;
//! * mutating calls are written to the panel activity log.
//!
//! Tool handlers never trust the caller: inputs are deserialised and validated
//! by the domain handlers, and `run_command` is additionally bounded by
//! [`super::exec`] (timeout, output cap, process-group kill) and a global
//! concurrency semaphore.

use std::{collections::HashMap, sync::Arc, time::Duration};

use axum::{
    body::to_bytes,
    extract::{Path as AxumPath, Query as AxumQuery},
    response::IntoResponse,
    Json as AxumJson,
};
use rmcp::{
    handler::server::{
        common::reject_cursor,
        prompt::PromptContext,
        router::{prompt::PromptRouter, tool::ToolRouter},
        wrapper::Parameters,
    },
    model::{
        CallToolResult, ContentBlock, GetPromptRequestParams, GetPromptResponse, Implementation,
        ListPromptsResult, ListResourceTemplatesResult, ListResourcesResult, ListToolsResult,
        PaginatedRequestParams, PromptMessage, ReadResourceRequestParams, ReadResourceResponse,
        ReadResourceResult, Resource, ResourceContents, ResourceTemplate, Role, ServerCapabilities,
        ServerConfig,
    },
    prompt, prompt_router,
    service::RequestContext,
    tool, tool_handler, tool_router, ErrorData, RoleServer, ServerHandler,
};
use serde::Deserialize;

use super::{exec, McpAuth, McpState};

/// The MCP server handler. One instance is created per client session; the
/// shared [`McpState`] is reference-counted so every session sees the same
/// token store, exec limits and semaphore.
pub struct CarbonMcp {
    state: Arc<McpState>,
    tool_router: ToolRouter<Self>,
    prompt_router: PromptRouter<Self>,
}

impl CarbonMcp {
    pub fn new(state: Arc<McpState>) -> Self {
        Self {
            state,
            tool_router: Self::tool_router(),
            prompt_router: Self::prompt_router(),
        }
    }
}

// ---------------------------------------------------------------------------
// Authorisation + response helpers
// ---------------------------------------------------------------------------

/// Pull the authenticated principal off the request and assert it carries
/// `scope`. An empty `scope` means "any authenticated token".
///
/// Authorization failures are returned as *tool* errors (not protocol errors)
/// so the agent's client renders the message to the user instead of swallowing
/// it as an opaque `-32603`.
fn authorize(ctx: &RequestContext<RoleServer>, scope: &str) -> Result<McpAuth, CallToolResult> {
    let Some(auth) = McpAuth::from_context(ctx) else {
        return Err(tool_error(
            "unauthenticated MCP request (no bearer principal)",
        ));
    };
    if !scope.is_empty() && !auth.has_scope(scope) {
        return Err(tool_error(format!(
            "permission denied: token '{}' requires the '{scope}' scope (granted: {})",
            auth.token_name,
            if auth.scopes.is_empty() {
                "none".to_string()
            } else {
                auth.scopes.join(", ")
            }
        )));
    }
    Ok(auth)
}

/// `let auth = guard!(ctx, "deploy");` — early-returns a tool error when the
/// caller is not authorised for the scope.
macro_rules! guard {
    ($ctx:expr, $scope:expr) => {
        match authorize(&$ctx, $scope) {
            Ok(auth) => auth,
            Err(result) => return Ok(result),
        }
    };
}

/// `approval_gate!(auth, "run_command", &input.command);` — when the calling
/// token requires approval, records a pending request and returns an
/// `approval_required` tool error; retrying the identical call after the
/// operator approves consumes the one-time pass.
macro_rules! approval_gate {
    ($auth:expr, $tool:expr, $detail:expr) => {
        if let Some(approval_id) = crate::features::mcp::approvals::needs_approval(&$auth, $tool, $detail) {
            return Ok(tool_error(format!(
                "approval_required: this call needs operator approval before it runs. Approval ID: {approval_id}. Ask the operator to approve it in Carbon Panel (Admin -> AI Agents), then retry the identical call within 10 minutes."
            )));
        }
    };
}

fn tool_error(message: impl Into<String>) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message.into())])
}

/// Append an entry to the panel activity log for this tool invocation.
fn audit(auth: &McpAuth, tool: &str, detail: &str) {
    super::policy::record_tool(&auth.token_id, tool);
    let detail = if detail.is_empty() {
        tool.to_string()
    } else {
        format!("{tool}: {detail}")
    };
    crate::features::observability::activity::record(
        "mcp",
        &format!("[{}] {detail}", auth.token_name),
        "ok",
    );
}

/// Probe an installed binary and return its version string, or `null` when the
/// binary is absent or fails. Used by `host_capabilities` so an agent never has
/// to shell out just to learn what the host can run.
fn probe_version(cmd: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(cmd).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !stdout.is_empty() {
        return Some(stdout);
    }
    // Some tools (e.g. `java -version`) print the version to stderr.
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !stderr.is_empty() {
        Some(stderr)
    } else {
        None
    }
}

/// Build the aggregated host-overview value shared by the `host_overview` tool
/// and the `carbon://system/overview` resource.
async fn overview_json() -> serde_json::Value {
    let (telemetry, containers, stacks, deploys, crons, backups, routes, ports, services) = tokio::join!(
        json_body(crate::features::observability::telemetry::get_telemetry()),
        json_body(crate::features::containers::list_containers()),
        json_body(crate::features::containers::list_stacks()),
        json_body(crate::features::deploys::pipelines::list_deploys()),
        json_body(crate::features::host::cron::list_crons()),
        json_body(crate::features::backups::local::list_backups()),
        json_body(crate::features::edge::tunnel::list_routes()),
        json_body(crate::features::host::network::list_ports()),
        json_body(crate::features::host::services::list_services()),
    );

    fn arr_len(v: &Result<serde_json::Value, String>) -> usize {
        v.as_ref()
            .ok()
            .and_then(|j| j.as_array())
            .map(|a| a.len())
            .unwrap_or(0)
    }

    let running_containers = containers
        .as_ref()
        .ok()
        .and_then(|j| j.as_array())
        .map(|a| {
            a.iter()
                .filter(|c| c.get("state").and_then(|s| s.as_str()) == Some("running"))
                .count()
        })
        .unwrap_or(0);

    let services_active = services
        .as_ref()
        .ok()
        .and_then(|j| j.as_array())
        .map(|a| {
            a.iter()
                .filter(|s| s.get("active").and_then(|v| v.as_bool()).unwrap_or(false))
                .count()
        })
        .unwrap_or(0);

    let tunnel_routes = routes
        .as_ref()
        .ok()
        .and_then(|j| j.get("routes"))
        .and_then(|r| r.as_array())
        .map(|a| a.len())
        .unwrap_or_else(|| arr_len(&routes));

    serde_json::json!({
        "host": telemetry.unwrap_or(serde_json::Value::Null),
        "counts": {
            "containers": arr_len(&containers),
            "running_containers": running_containers,
            "stacks": arr_len(&stacks),
            "deploy_pipelines": arr_len(&deploys),
            "cron_jobs": arr_len(&crons),
            "backups": arr_len(&backups),
            "tunnel_routes": tunnel_routes,
            "listening_ports": arr_len(&ports),
            "services_total": arr_len(&services),
            "services_active": services_active,
        },
    })
}

/// Build the host-capabilities value shared by the `host_capabilities` tool and
/// the `carbon://system/capabilities` resource.
async fn capabilities_json() -> serde_json::Value {
    let probes: [(&str, Vec<&str>); 11] = [
        ("docker", vec!["--version"]),
        ("docker_compose", vec!["compose", "version"]),
        ("python3", vec!["--version"]),
        ("node", vec!["--version"]),
        ("go", vec!["version"]),
        ("rustc", vec!["--version"]),
        ("java", vec!["-version"]),
        ("arduino_cli", vec!["version"]),
        ("systemctl", vec!["--version"]),
        ("cloudflared", vec!["--version"]),
        ("apt_get", vec!["--version"]),
    ];
    let mut runtimes = serde_json::Map::new();
    for (name, args) in probes {
        let binary = name.replace('_', "-");
        runtimes.insert(name.to_string(), probe_version(&binary, &args).into());
    }

    let telemetry = json_body(crate::features::observability::telemetry::get_telemetry())
        .await
        .unwrap_or(serde_json::Value::Null);
    serde_json::json!({
        "os_name": telemetry.get("os_name"),
        "kernel": telemetry.get("kernel"),
        "arch": telemetry.get("arch"),
        "runtimes": runtimes,
        "memory_total_kb": telemetry.get("memory").and_then(|m| m.get("total_kb")),
        "memory_available_kb": telemetry.get("memory").and_then(|m| m.get("available_kb")),
        "swap_total_kb": telemetry.get("memory").and_then(|m| m.get("swap_total_kb")),
        "disks": telemetry.get("disks"),
    })
}

/// Await a domain handler and flatten its JSON (or any) response into a tool
/// result. Non-2xx statuses become tool-level errors so the caller still sees
/// the handler's message.
async fn respond<R, F>(handler: F) -> CallToolResult
where
    F: std::future::Future<Output = R>,
    R: IntoResponse,
{
    let response = handler.await.into_response();
    let status = response.status();
    let bytes = match to_bytes(response.into_body(), 24 * 1024 * 1024).await {
        Ok(bytes) => bytes,
        Err(e) => return tool_error(format!("failed to read handler response: {e}")),
    };
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_else(|_| {
        serde_json::Value::String(String::from_utf8_lossy(&bytes).into_owned())
    });
    if status.is_success() {
        CallToolResult::structured(value)
    } else {
        CallToolResult::structured_error(value)
    }
}

/// The scope required to *see* and *call* each tool. `None` means any
/// authenticated token. Read-only tools fall through to `read`.
fn required_scope(tool: &str) -> Option<&'static str> {
    Some(match tool {
        // File-system surface.
        "list_directory" | "read_file" | "search_files" | "write_file" | "patch_file"
        | "make_directory" | "move_path" | "delete_path" | "bulk_delete" | "chmod_path"
        | "compress_paths" | "extract_archive" => "files",
        // Mutating infrastructure: containers, services, deploys, cron, backups, tunnels.
        "compose_up"
        | "pull_image"
        | "create_container"
        | "container_action"
        | "service_action"
        | "create_deploy_pipeline"
        | "trigger_deploy"
        | "delete_deploy_pipeline"
        | "create_cron_job"
        | "run_cron_job"
        | "delete_cron_job"
        | "create_backup"
        | "delete_backup"
        | "refresh_package_index"
        | "publish_tunnel_route"
        | "delete_tunnel_route"
        | "delete_stack"
        | "prune_images"
        | "delete_image"
        | "delete_volume"
        | "delete_network"
        | "save_tunnel_config"
        | "test_tunnel"
        | "create_database"
        | "drop_database"
        | "create_db_user"
        | "drop_db_user"
        | "kill_db_query"
        | "export_migration_bundle"
        | "append_runbook_note"
        | "undo_change"
        | "set_stack_env"
        | "publish_stack_site" => "deploy",
        // Guarded shell & async jobs.
        "run_command" | "start_job" | "kill_job" | "batch_exec" => "exec",
        // Host-level hazards.
        "system_power" | "signal_process" | "apply_firewall_rule" | "ban_ip" | "unban_ip" => {
            "admin"
        }
        // Identity probe: any authenticated token.
        "whoami" => return None,
        // Everything else is a read.
        _ => "read",
    })
}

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

// ---------------------------------------------------------------------------
// Tool implementations
// ---------------------------------------------------------------------------

#[tool_router]
impl CarbonMcp {
    // ----- identity --------------------------------------------------------

    #[tool(description = "Return the scopes and identity of the bearer token making this call.")]
    async fn whoami(&self, ctx: RequestContext<RoleServer>) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "");
        Ok(CallToolResult::structured(serde_json::json!({
            "token_id": auth.token_id,
            "token_name": auth.token_name,
            "scopes": auth.scopes,
            "workspace": self.state.workspace,
            "exec_timeout_secs": self.state.exec.timeout.as_secs(),
            "exec_max_timeout_secs": self.state.exec.max_timeout.as_secs(),
            "exec_max_output_bytes": self.state.exec.max_output_bytes,
        })))
    }

    // ----- read: situational awareness -----------------------------------

    #[tool(
        description = "Aggregated host snapshot: live telemetry plus counts of containers, running containers, compose stacks, deploy pipelines, cron jobs, backups, published tunnel routes, listening ports and managed services. One call gives an agent full situational awareness of the VPS.",
        annotations(read_only_hint = true)
    )]
    async fn host_overview(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(CallToolResult::structured(overview_json().await))
    }

    #[tool(
        description = "What this host can run: OS/kernel/arch, Docker and Compose versions, installed language runtimes (python, node, go, rust, java), plus systemd, cloudflared, arduino-cli and apt availability, and memory/swap/disk headroom.",
        annotations(read_only_hint = true)
    )]
    async fn host_capabilities(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(CallToolResult::structured(capabilities_json().await))
    }

    // ----- read: telemetry & system ---------------------------------------

    #[tool(
        description = "Live host telemetry: CPU, memory, load, disks, network and temperature.",
        annotations(read_only_hint = true)
    )]
    async fn get_system_info(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(respond(crate::features::observability::telemetry::get_telemetry()).await)
    }

    #[tool(
        description = "List managed systemd services with active and enabled state.",
        annotations(read_only_hint = true)
    )]
    async fn list_services(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(respond(crate::features::host::services::list_services()).await)
    }

    #[tool(
        description = "List listening TCP/UDP ports with owning processes.",
        annotations(read_only_hint = true)
    )]
    async fn list_ports(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(respond(crate::features::host::network::list_ports()).await)
    }

    #[tool(
        description = "Firewall status: service state and current iptables rules.",
        annotations(read_only_hint = true)
    )]
    async fn get_firewall(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(respond(crate::features::host::network::get_firewall()).await)
    }

    #[tool(
        description = "Add or remove a single inbound/outbound ACCEPT firewall rule (iptables). dry_run=true previews the exact command without applying it. Deleting the unrestricted inbound SSH rule is refused.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn apply_firewall_rule(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<FirewallRuleInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "admin");
        approval_gate!(
            auth,
            "apply_firewall_rule",
            &format!(
                "{} {}/{} src={:?} dir={:?} dry={:?}",
                input.action,
                input.protocol,
                input.port,
                input.source,
                input.direction,
                input.dry_run
            )
        );
        audit(
            &auth,
            "apply_firewall_rule",
            &format!(
                "{} {}/{} dry_run={}",
                input.action,
                input.protocol,
                input.port,
                input.dry_run.unwrap_or(false)
            ),
        );
        Ok(respond(crate::features::host::network::apply_firewall_rule(
            AxumJson(crate::features::host::network::FirewallRuleBody {
                action: input.action,
                protocol: input.protocol,
                port: input.port,
                source: input.source,
                direction: input.direction,
                target: None,
                allow_lockout: false,
                dry_run: input.dry_run.unwrap_or(false),
            }),
        ))
        .await)
    }

    #[tool(
        description = "Network status: interfaces, Wi-Fi networks, arduino-cli version and USB devices.",
        annotations(read_only_hint = true)
    )]
    async fn get_network_status(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(respond(crate::features::host::network::get_wifi()).await)
    }

    #[tool(
        description = "Recent panel activity log entries (newest first, max 100).",
        annotations(read_only_hint = true)
    )]
    async fn list_activity(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(respond(crate::features::observability::activity::list_activity()).await)
    }

    // ----- read: processes & logs -----------------------------------------

    #[tool(
        description = "List running processes with optional filter, sort and limit.",
        annotations(read_only_hint = true)
    )]
    async fn list_processes(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<ProcessQueryInput>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(
            respond(crate::features::host::processes::list_processes(AxumQuery(
                crate::features::host::processes::ProcessQuery {
                    q: input.q,
                    sort: input.sort,
                    limit: input.limit,
                },
            )))
            .await,
        )
    }

    #[tool(
        description = "List systemd service units available for log inspection.",
        annotations(read_only_hint = true)
    )]
    async fn list_units(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(respond(crate::features::observability::journal::list_units()).await)
    }

    #[tool(
        description = "Read systemd journal entries, optionally filtered by unit, priority or text.",
        annotations(read_only_hint = true)
    )]
    async fn get_journal(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<JournalQueryInput>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(
            respond(crate::features::observability::journal::get_journal(
                AxumQuery(crate::features::observability::journal::JournalQuery {
                    unit: input.unit,
                    priority: input.priority,
                    lines: input.lines,
                    q: input.q,
                }),
            ))
            .await,
        )
    }

    // ----- read: packages --------------------------------------------------

    #[tool(
        description = "List pending apt package upgrades.",
        annotations(read_only_hint = true)
    )]
    async fn list_package_updates(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(respond(crate::features::host::packages::list_updates()).await)
    }

    #[tool(
        description = "List installed dpkg packages with optional name filter.",
        annotations(read_only_hint = true)
    )]
    async fn list_installed_packages(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<PkgQueryInput>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(
            respond(crate::features::host::packages::list_installed(AxumQuery(
                crate::features::host::packages::PkgQuery {
                    q: input.q,
                    limit: input.limit,
                },
            )))
            .await,
        )
    }

    // ----- read: docker ----------------------------------------------------

    #[tool(
        description = "List all Docker containers.",
        annotations(read_only_hint = true)
    )]
    async fn list_containers(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(respond(crate::features::containers::list_containers()).await)
    }

    #[tool(
        description = "Inspect a container: image, state, ports, mounts and env.",
        annotations(read_only_hint = true)
    )]
    async fn inspect_container(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(
            respond(crate::features::containers::inspect_container(AxumPath(
                input.id,
            )))
            .await,
        )
    }

    #[tool(
        description = "One-shot CPU/memory/network stats for a container.",
        annotations(read_only_hint = true)
    )]
    async fn container_stats(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(
            respond(crate::features::containers::container_stats(AxumPath(
                input.id,
            )))
            .await,
        )
    }

    #[tool(
        description = "Tail a container's stdout/stderr logs.",
        annotations(read_only_hint = true)
    )]
    async fn container_logs(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<ContainerLogsInput>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(respond(crate::features::containers::container_logs(
            AxumPath(input.id),
            AxumQuery(crate::features::containers::LogsQuery { tail: input.tail }),
        ))
        .await)
    }

    #[tool(
        description = "List local Docker images.",
        annotations(read_only_hint = true)
    )]
    async fn list_images(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(respond(crate::features::containers::list_images()).await)
    }

    #[tool(
        description = "List Docker volumes.",
        annotations(read_only_hint = true)
    )]
    async fn list_volumes(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(respond(crate::features::containers::list_volumes()).await)
    }

    #[tool(
        description = "List Docker networks.",
        annotations(read_only_hint = true)
    )]
    async fn list_networks(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(respond(crate::features::containers::list_networks()).await)
    }

    #[tool(
        description = "List deployed compose stacks and their YAML.",
        annotations(read_only_hint = true)
    )]
    async fn list_stacks(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(respond(crate::features::containers::list_stacks()).await)
    }

    #[tool(
        description = "List the built-in one-click compose templates (id, name, category, yaml).",
        annotations(read_only_hint = true)
    )]
    async fn list_stack_templates(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(respond(crate::features::containers::list_templates()).await)
    }

    #[tool(
        description = "List database containers (Postgres, MariaDB, MySQL, Redis, Mongo …) with connection templates.",
        annotations(read_only_hint = true)
    )]
    async fn list_databases(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(respond(crate::features::databases::engines::list_databases()).await)
    }

    #[tool(
        description = "List SQL databases inside a PostgreSQL/MariaDB/MySQL container (runs the container's own CLI).",
        annotations(read_only_hint = true)
    )]
    async fn list_database_names(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(
            respond(crate::features::databases::engines::list_database_names(
                AxumPath(input.id),
            ))
            .await,
        )
    }

    #[tool(
        description = "Create a SQL database inside a PostgreSQL/MariaDB/MySQL container.",
        annotations(destructive_hint = true)
    )]
    async fn create_database(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<DatabaseNameInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        approval_gate!(
            auth,
            "create_database",
            &format!("{}:{}", input.id, input.name)
        );
        audit(
            &auth,
            "create_database",
            &format!("{} {}", input.id, input.name),
        );
        Ok(
            respond(crate::features::databases::engines::create_database(
                AxumPath(input.id),
                AxumJson(crate::features::databases::engines::DatabaseNameBody {
                    name: input.name,
                }),
            ))
            .await,
        )
    }

    #[tool(
        description = "Drop a SQL database inside a PostgreSQL/MariaDB/MySQL container. Reserved system databases are refused.",
        annotations(destructive_hint = true)
    )]
    async fn drop_database(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<DatabaseNameInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        approval_gate!(
            auth,
            "drop_database",
            &format!("{}:{}", input.id, input.name)
        );
        audit(
            &auth,
            "drop_database",
            &format!("{} {}", input.id, input.name),
        );
        Ok(respond(crate::features::databases::engines::drop_database(
            AxumPath((input.id, input.name)),
        ))
        .await)
    }

    #[tool(
        description = "Write a stack's .env file (KEY=value lines). Values are write-only and never returned. Injected via --env-file on the next compose up.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn set_stack_env(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<StackEnvInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        approval_gate!(auth, "set_stack_env", &input.id);
        audit(&auth, "set_stack_env", &input.id);
        Ok(respond(crate::features::containers::set_stack_env(
            AxumPath(input.id),
            AxumJson(crate::features::containers::StackEnvBody { env: input.env }),
        ))
        .await)
    }

    #[tool(
        description = "Publish a stack container on a public domain via a reverse-proxy site (127.0.0.1:port). TLS is issued afterwards from Sites or via Cloudflare Tunnel.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn publish_stack_site(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<PublishStackInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        approval_gate!(
            auth,
            "publish_stack_site",
            &format!("{} {}:{}", input.id, input.domain, input.port)
        );
        audit(
            &auth,
            "publish_stack_site",
            &format!("{} {}", input.id, input.domain),
        );
        Ok(respond(crate::features::containers::publish_stack_site(
            AxumPath(input.id),
            AxumJson(crate::features::containers::PublishStackBody {
                domain: input.domain,
                port: input.port,
            }),
        ))
        .await)
    }

    // ----- read: deploys, cron, backups, tunnels ---------------------------

    #[tool(
        description = "List git-backed deploy pipelines and their last status.",
        annotations(read_only_hint = true)
    )]
    async fn list_deploy_pipelines(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(respond(crate::features::deploys::pipelines::list_deploys()).await)
    }

    #[tool(
        description = "List scheduled cron jobs and their last result.",
        annotations(read_only_hint = true)
    )]
    async fn list_cron_jobs(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(respond(crate::features::host::cron::list_crons()).await)
    }

    #[tool(
        description = "List host backup archives.",
        annotations(read_only_hint = true)
    )]
    async fn list_backups(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(respond(crate::features::backups::local::list_backups()).await)
    }

    #[tool(
        description = "Cloudflare Tunnel configuration and health status.",
        annotations(read_only_hint = true)
    )]
    async fn tunnel_status(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(respond(crate::features::edge::tunnel::get_config_status()).await)
    }

    #[tool(
        description = "List published Cloudflare Tunnel routes.",
        annotations(read_only_hint = true)
    )]
    async fn list_tunnel_routes(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(respond(crate::features::edge::tunnel::list_routes()).await)
    }

    // ----- files -----------------------------------------------------------

    #[tool(
        description = "List a directory's entries.",
        annotations(read_only_hint = true)
    )]
    async fn list_directory(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<PathQueryInput>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "files");
        Ok(respond(crate::features::host::files::list_files(AxumQuery(
            crate::features::host::files::PathQuery { path: input.path },
        )))
        .await)
    }

    #[tool(
        description = "Read a UTF-8 text file (max 2 MiB).",
        annotations(read_only_hint = true)
    )]
    async fn read_file(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<ReadFileInput>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "files");
        Ok(respond(crate::features::host::files::read_file(AxumQuery(
            crate::features::host::files::PathQuery {
                path: Some(input.path),
            },
        )))
        .await)
    }

    #[tool(
        description = "Recursively search for files by name.",
        annotations(read_only_hint = true)
    )]
    async fn search_files(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<SearchFilesInput>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "files");
        Ok(
            respond(crate::features::host::files::search_files(AxumQuery(
                crate::features::host::files::SearchQuery {
                    path: input.path,
                    q: input.q,
                },
            )))
            .await,
        )
    }

    #[tool(
        description = "Create or overwrite a file with UTF-8 content (parent directories are created).",
        annotations(destructive_hint = true)
    )]
    async fn write_file(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<WriteFileInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "files");
        audit(&auth, "write_file", &input.path);
        Ok(respond(crate::features::host::files::write_file(AxumJson(
            crate::features::host::files::WriteFileBody {
                path: input.path,
                content: input.content,
            },
        )))
        .await)
    }

    #[tool(
        description = "Create a directory and any missing parents.",
        annotations(destructive_hint = true)
    )]
    async fn make_directory(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<MkdirInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "files");
        audit(&auth, "make_directory", &input.path);
        Ok(respond(crate::features::host::files::mkdir(AxumJson(
            crate::features::host::files::MkdirBody { path: input.path },
        )))
        .await)
    }

    #[tool(
        description = "Move or rename a path.",
        annotations(destructive_hint = true)
    )]
    async fn move_path(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<RenameInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "files");
        audit(
            &auth,
            "move_path",
            &format!("{} -> {}", input.from, input.to),
        );
        Ok(respond(crate::features::host::files::rename_path(AxumJson(
            crate::features::host::files::RenameBody {
                from: input.from,
                to: input.to,
            },
        )))
        .await)
    }

    #[tool(
        description = "Delete a file or directory (protected system paths are refused).",
        annotations(destructive_hint = true)
    )]
    async fn delete_path(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<DeleteInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "files");
        audit(&auth, "delete_path", &input.path);
        Ok(respond(crate::features::host::files::delete_path(AxumQuery(
            crate::features::host::files::PathQuery {
                path: Some(input.path),
            },
        )))
        .await)
    }

    #[tool(
        description = "Delete multiple files or directories in one call.",
        annotations(destructive_hint = true)
    )]
    async fn bulk_delete(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<BulkDeleteInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "files");
        audit(
            &auth,
            "bulk_delete",
            &format!("{} path(s)", input.paths.len()),
        );
        Ok(respond(crate::features::host::files::bulk_delete(AxumJson(
            crate::features::host::files::BulkDeleteBody { paths: input.paths },
        )))
        .await)
    }

    #[tool(
        description = "Change POSIX permissions of a path.",
        annotations(destructive_hint = true)
    )]
    async fn chmod_path(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<ChmodInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "files");
        audit(
            &auth,
            "chmod_path",
            &format!("{} {}", input.mode, input.path),
        );
        Ok(respond(crate::features::host::files::chmod_path(AxumJson(
            crate::features::host::files::ChmodBody {
                path: input.path,
                mode: input.mode,
            },
        )))
        .await)
    }

    #[tool(
        description = "Create a .tar.gz or .zip archive from one or more paths.",
        annotations(destructive_hint = true)
    )]
    async fn compress_paths(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<CompressInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "files");
        audit(&auth, "compress_paths", &input.output);
        Ok(
            respond(crate::features::host::files::compress_files(AxumJson(
                crate::features::host::files::CompressBody {
                    paths: input.paths,
                    output: input.output,
                },
            )))
            .await,
        )
    }

    #[tool(
        description = "Extract a .tar.gz or .zip archive into a destination directory.",
        annotations(destructive_hint = true)
    )]
    async fn extract_archive(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<ExtractInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "files");
        audit(&auth, "extract_archive", &input.dest);
        Ok(
            respond(crate::features::host::files::extract_archive(AxumJson(
                crate::features::host::files::ExtractBody {
                    path: input.path,
                    dest: input.dest,
                },
            )))
            .await,
        )
    }

    // ----- deploy ----------------------------------------------------------

    #[tool(
        description = "Deploy a docker-compose stack from an inline YAML definition.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn compose_up(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<ComposeDeployInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        approval_gate!(
            auth,
            "compose_up",
            &format!("stack {} yaml_len={}", input.name, input.yaml.len())
        );
        audit(&auth, "compose_up", &input.name);
        Ok(
            respond(crate::features::containers::compose_deploy(AxumJson(
                crate::features::containers::ComposeDeployRequest {
                    name: input.name,
                    yaml: input.yaml,
                },
            )))
            .await,
        )
    }

    #[tool(
        description = "Pull a Docker image from a registry.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn pull_image(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<PullImageInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        approval_gate!(auth, "pull_image", &input.image);
        audit(&auth, "pull_image", &input.image);
        Ok(respond(crate::features::containers::pull_image(AxumJson(
            crate::features::containers::PullImageRequest { image: input.image },
        )))
        .await)
    }

    #[tool(
        description = "Create and start a detached container.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn create_container(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<ContainerCreateInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        approval_gate!(
            auth,
            "create_container",
            &format!("{} {}", input.name, input.image)
        );
        audit(&auth, "create_container", &input.name);
        Ok(
            respond(crate::features::containers::create_container(AxumJson(
                crate::features::containers::CreateContainerRequest {
                    name: input.name,
                    image: input.image,
                    ports: input.ports,
                    env: input.env,
                    volumes: input.volumes,
                    restart: input.restart,
                },
            )))
            .await,
        )
    }

    #[tool(
        description = "Start, stop, restart or remove a container.",
        annotations(destructive_hint = true)
    )]
    async fn container_action(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<ContainerActionInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        approval_gate!(
            auth,
            "container_action",
            &format!("{} {}", input.id, input.action)
        );
        audit(
            &auth,
            "container_action",
            &format!("{} {}", input.action, input.id),
        );
        Ok(
            respond(crate::features::containers::container_action(AxumPath((
                input.id,
                input.action,
            ))))
            .await,
        )
    }

    #[tool(
        description = "Start, stop or restart an allowlisted systemd service.",
        annotations(destructive_hint = true)
    )]
    async fn service_action(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<ServiceActionInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        audit(
            &auth,
            "service_action",
            &format!("{} {}", input.action, input.name),
        );
        Ok(
            respond(crate::features::host::services::service_action(AxumPath((
                input.name,
                input.action,
            ))))
            .await,
        )
    }

    #[tool(
        description = "Register a git-backed deploy pipeline.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn create_deploy_pipeline(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<DeployCreateInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        approval_gate!(
            auth,
            "create_deploy_pipeline",
            &format!("{} {}", input.name, input.repo_url)
        );
        audit(&auth, "create_deploy_pipeline", &input.name);
        Ok(respond(crate::features::deploys::pipelines::create_deploy(
            AxumJson(crate::features::deploys::pipelines::CreateDeployRequest {
                name: input.name,
                repo_url: input.repo_url,
                branch: input.branch,
                compose_file: input.compose_file,
                target_type: input.target_type,
                env_vars: input.env_vars,
                app_port: input.app_port,
                build_command: input.build_command,
                domain: input.domain,
                dockerfile: input.dockerfile,
                health_path: None,
                auto_publish: None,
                blue_green: None,
                preview_enabled: None,
                preview_base_domain: None,
                generated_dockerfile: None,
            }),
        ))
        .await)
    }

    #[tool(
        description = "Run a deploy pipeline now (git pull + docker compose up -d --build).",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn trigger_deploy(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        approval_gate!(auth, "trigger_deploy", &input.id);
        audit(&auth, "trigger_deploy", &input.id);
        Ok(respond(crate::features::deploys::pipelines::trigger_deploy(
            AxumPath(input.id),
        ))
        .await)
    }

    #[tool(
        description = "Delete a deploy pipeline.",
        annotations(destructive_hint = true)
    )]
    async fn delete_deploy_pipeline(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        audit(&auth, "delete_deploy_pipeline", &input.id);
        Ok(respond(crate::features::deploys::pipelines::delete_deploy(
            AxumPath(input.id),
        ))
        .await)
    }

    #[tool(
        description = "Create a recurring cron job.",
        annotations(destructive_hint = true)
    )]
    async fn create_cron_job(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<CronCreateInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        audit(&auth, "create_cron_job", &input.name);
        Ok(respond(crate::features::host::cron::create_cron(AxumJson(
            crate::features::host::cron::CreateCronRequest {
                name: input.name,
                command: input.command,
                interval_mins: input.interval_mins,
                kind: None,
                schedule_label: None,
            },
        )))
        .await)
    }

    #[tool(
        description = "Run a cron job immediately.",
        annotations(destructive_hint = true)
    )]
    async fn run_cron_job(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        audit(&auth, "run_cron_job", &input.id);
        Ok(respond(crate::features::host::cron::run_cron_now(AxumPath(
            input.id,
        )))
        .await)
    }

    #[tool(
        description = "Delete a cron job.",
        annotations(destructive_hint = true)
    )]
    async fn delete_cron_job(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        audit(&auth, "delete_cron_job", &input.id);
        Ok(respond(crate::features::host::cron::delete_cron(AxumPath(input.id))).await)
    }

    #[tool(
        description = "Create a host backup archive.",
        annotations(destructive_hint = true)
    )]
    async fn create_backup(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<BackupCreateInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        audit(
            &auth,
            "create_backup",
            input.target.as_deref().unwrap_or("config"),
        );
        Ok(
            respond(crate::features::backups::local::create_backup(AxumJson(
                crate::features::backups::local::CreateBackupBody {
                    target: input.target,
                    label: input.label,
                },
            )))
            .await,
        )
    }

    #[tool(
        description = "Delete a backup archive.",
        annotations(destructive_hint = true)
    )]
    async fn delete_backup(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<PathQueryInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        let name = input.path.unwrap_or_default();
        audit(&auth, "delete_backup", &name);
        Ok(
            respond(crate::features::backups::local::delete_backup(AxumPath(
                name,
            )))
            .await,
        )
    }

    #[tool(
        description = "Refresh the apt package index (apt-get update).",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn refresh_package_index(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        audit(&auth, "refresh_package_index", "");
        Ok(respond(crate::features::host::packages::refresh_updates()).await)
    }

    #[tool(
        description = "Publish a Cloudflare Tunnel route (DNS + ingress) for a local service.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn publish_tunnel_route(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<PublishRouteInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        audit(&auth, "publish_tunnel_route", &input.subdomain);
        Ok(
            respond(crate::features::edge::tunnel::publish_route(AxumJson(
                crate::features::edge::tunnel::PublishRequest {
                    subdomain: input.subdomain,
                    service: input.service,
                    protect_access: input.protect_access,
                    allow_email: input.allow_email,
                },
            )))
            .await,
        )
    }

    #[tool(
        description = "Remove a published Cloudflare Tunnel route and its DNS record.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn delete_tunnel_route(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<DeleteRouteInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        audit(&auth, "delete_tunnel_route", &input.hostname);
        Ok(
            respond(crate::features::edge::tunnel::delete_route(AxumQuery(
                crate::features::edge::tunnel::DeleteRouteQuery {
                    hostname: input.hostname,
                },
            )))
            .await,
        )
    }

    #[tool(
        description = "Remove a docker-compose stack (stops and deletes its containers, network and volumes).",
        annotations(destructive_hint = true)
    )]
    async fn delete_stack(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        approval_gate!(auth, "delete_stack", &input.id);
        audit(&auth, "delete_stack", &input.id);
        Ok(respond(crate::features::containers::delete_stack(AxumPath(
            input.id,
        )))
        .await)
    }

    #[tool(
        description = "Remove all unused Docker images (prune, including dangling).",
        annotations(destructive_hint = true)
    )]
    async fn prune_images(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        audit(&auth, "prune_images", "");
        Ok(respond(crate::features::containers::prune_images()).await)
    }

    #[tool(
        description = "Force-remove a Docker image by id.",
        annotations(destructive_hint = true)
    )]
    async fn delete_image(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        audit(&auth, "delete_image", &input.id);
        Ok(respond(crate::features::containers::delete_image(AxumPath(
            input.id,
        )))
        .await)
    }

    #[tool(
        description = "Remove a Docker volume by name.",
        annotations(destructive_hint = true)
    )]
    async fn delete_volume(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        audit(&auth, "delete_volume", &input.id);
        Ok(respond(crate::features::containers::delete_volume(AxumPath(
            input.id,
        )))
        .await)
    }

    #[tool(
        description = "Remove a Docker network by id.",
        annotations(destructive_hint = true)
    )]
    async fn delete_network(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        audit(&auth, "delete_network", &input.id);
        Ok(
            respond(crate::features::containers::delete_network(AxumPath(
                input.id,
            )))
            .await,
        )
    }

    #[tool(
        description = "Save the Cloudflare Tunnel account/zone/tunnel credentials.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn save_tunnel_config(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<TunnelConfigInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        audit(&auth, "save_tunnel_config", &input.zone_name);
        Ok(respond(crate::features::edge::tunnel::save_config(AxumJson(
            crate::features::edge::tunnel::CloudflareConfig {
                account_id: input.account_id,
                zone_id: input.zone_id,
                zone_name: input.zone_name,
                tunnel_id: input.tunnel_id,
                api_token: input.api_token,
            },
        )))
        .await)
    }

    #[tool(
        description = "Probe the configured Cloudflare Tunnel: name, status and active connection count.",
        annotations(read_only_hint = true)
    )]
    async fn test_tunnel(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "deploy");
        Ok(respond(crate::features::edge::tunnel::test_connection()).await)
    }

    // ----- exec ------------------------------------------------------------

    #[tool(
        description = "Run a shell command on the managed host. Bounded by a timeout, output cap and a global concurrency limit; the working directory must be an absolute, traversal-free path.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn run_command(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<RunCommandInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "exec");
        approval_gate!(auth, "run_command", &input.command);

        let cwd = input.cwd.unwrap_or_else(|| self.state.workspace.clone());
        let timeout = input.timeout_secs.map(Duration::from_secs);

        // Bound concurrent executions so an agent cannot exhaust the board.
        let _permit = match self.state.gate.acquire().await {
            Ok(permit) => permit,
            Err(_) => return Ok(tool_error("exec queue unavailable (semaphore closed)")),
        };

        let outcome = exec::run(
            self.state.exec,
            exec::ExecRequest {
                command: &input.command,
                cwd: &cwd,
                timeout,
                env: input.env.as_ref(),
            },
        )
        .await;

        match outcome {
            Ok(outcome) => {
                audit(&auth, "run_command", &truncate(&input.command, 160));
                let failed = outcome.timed_out || outcome.exit_code != Some(0);
                let value = serde_json::to_value(&outcome).unwrap_or(serde_json::Value::Null);
                let mut result = CallToolResult::structured(value);
                if failed {
                    result.is_error = Some(true);
                }
                Ok(result)
            }
            Err(e) => Ok(tool_error(e)),
        }
    }

    // ----- admin -----------------------------------------------------------

    #[tool(
        description = "Send a signal to a process (protected system processes are refused).",
        annotations(destructive_hint = true)
    )]
    async fn signal_process(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<PidSignalInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "admin");
        approval_gate!(
            auth,
            "signal_process",
            &format!("pid {} sig={:?}", input.pid, input.signal)
        );
        audit(&auth, "signal_process", &format!("pid {}", input.pid));
        Ok(respond(crate::features::host::processes::signal_process(
            AxumPath(input.pid),
            AxumJson(crate::features::host::processes::SignalBody {
                signal: input.signal,
            }),
        ))
        .await)
    }

    #[tool(
        description = "Reboot or power off the host.",
        annotations(destructive_hint = true)
    )]
    async fn system_power(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<PowerInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "admin");
        approval_gate!(auth, "system_power", &input.action);
        audit(&auth, "system_power", &input.action);
        Ok(
            respond(crate::features::host::packages::system_power(AxumJson(
                crate::features::host::packages::PowerBody {
                    action: input.action,
                },
            )))
            .await,
        )
    }

    // ----- v3 dual-mode: profile, edge, detect, rollback -------------------

    #[tool(
        description = "Return the server exposure profile (direct vs tunnel), cloudflare_enabled toggle, public URL/IP, and host capabilities."
    )]
    async fn get_server_profile(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let _auth = guard!(ctx, "read");
        let auth_state = self.state.auth.clone();
        Ok(respond(crate::features::edge::profile::get_profile(
            axum::extract::State(auth_state),
        ))
        .await)
    }

    #[tool(
        description = "Switch the default exposure_mode (direct or tunnel) and/or toggle cloudflare_enabled.",
        annotations(destructive_hint = false)
    )]
    async fn set_exposure_mode(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<SetExposureModeInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "admin");
        let mode = match input.exposure_mode.trim().to_ascii_lowercase().as_str() {
            "direct" => crate::features::identity::auth::ExposureMode::Direct,
            "tunnel" => crate::features::identity::auth::ExposureMode::Tunnel,
            _ => {
                return Ok(CallToolResult::error(vec![ContentBlock::text(
                    "exposure_mode must be 'direct' or 'tunnel'",
                )]));
            }
        };
        let detail = format!("mode={:?} cf={:?}", mode, input.cloudflare_enabled);
        approval_gate!(auth, "set_exposure_mode", &detail);
        audit(&auth, "set_exposure_mode", &detail);
        let auth_state = self.state.auth.clone();
        Ok(respond(crate::features::edge::profile::update_profile(
            axum::extract::State(auth_state),
            AxumJson(crate::features::edge::profile::UpdateProfileRequest {
                exposure_mode: Some(mode),
                cloudflare_enabled: input.cloudflare_enabled,
                public_url: input.public_url,
                onboarding_done: None,
            }),
        ))
        .await)
    }

    #[tool(
        description = "Check DNS A/AAAA propagation for a domain against this VPS public IPv4 address."
    )]
    async fn check_dns_propagation(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<DnsCheckInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let _auth = guard!(ctx, "read");
        match crate::features::edge::dns_check::check_host(&input.host).await {
            Ok(res) => Ok(CallToolResult::success(vec![ContentBlock::text(
                serde_json::to_string_pretty(&res).unwrap_or_default(),
            )])),
            Err(e) => Ok(CallToolResult::error(vec![ContentBlock::text(e)])),
        }
    }

    #[tool(
        description = "Unified publish across Direct VPS (Nginx) and Cloudflare Tunnel using the server's active exposure profile.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn publish_app(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<PublishAppInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        let mode = match input.mode.as_deref().map(|s| s.trim().to_ascii_lowercase()) {
            Some(ref m) if m == "direct" => {
                Some(crate::features::identity::auth::ExposureMode::Direct)
            }
            Some(ref m) if m == "tunnel" => {
                Some(crate::features::identity::auth::ExposureMode::Tunnel)
            }
            Some(_) => {
                return Ok(CallToolResult::error(vec![ContentBlock::text(
                    "mode must be 'direct' or 'tunnel'",
                )]));
            }
            None => None,
        };
        let detail = format!("{} -> {}", input.name, input.upstream_url);
        approval_gate!(auth, "publish_app", &detail);
        audit(&auth, "publish_app", &detail);
        let auth_state = self.state.auth.clone();
        Ok(respond(crate::features::edge::publish::publish_app(
            axum::extract::State(auth_state),
            AxumJson(crate::features::edge::publish::UnifiedPublishRequest {
                name: input.name,
                host: input.host,
                upstream_url: input.upstream_url,
                mode,
                protect_access: input.protect_access,
                allow_email: input.allow_email,
            }),
        ))
        .await)
    }

    #[tool(
        description = "Shallow-clone a Git repository and auto-detect its stack, port, and suggested Dockerfile.carbon."
    )]
    async fn detect_repo_stack(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<DetectRepoInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let _auth = guard!(ctx, "read");
        match crate::features::deploys::pipelines::detect_repo_url(
            &input.repo_url,
            input.branch.as_deref(),
        )
        .await
        {
            Ok(det) => Ok(CallToolResult::success(vec![ContentBlock::text(
                serde_json::to_string_pretty(&det).unwrap_or_default(),
            )])),
            Err(e) => Ok(CallToolResult::error(vec![ContentBlock::text(e)])),
        }
    }

    #[tool(
        description = "Roll back a deploy pipeline to its previous retained Docker image (:prev).",
        annotations(destructive_hint = true)
    )]
    async fn rollback_deploy(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<RollbackDeployInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        approval_gate!(auth, "rollback_deploy", &input.id);
        audit(&auth, "rollback_deploy", &input.id);
        match crate::features::deploys::pipelines::rollback_by_id(&input.id).await {
            Ok(p) => Ok(CallToolResult::success(vec![ContentBlock::text(
                serde_json::to_string_pretty(&p).unwrap_or_default(),
            )])),
            Err(e) => Ok(CallToolResult::error(vec![ContentBlock::text(e)])),
        }
    }

    #[tool(
        description = "Install cloudflared (if missing), create or reuse a named Cloudflare Tunnel, write a 0600 systemd unit, and enable Cloudflare Tunnel mode.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn tunnel_bootstrap(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<TunnelBootstrapInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "admin");
        let detail = format!("zone={} account={}", input.zone_name, input.account_id);
        approval_gate!(auth, "tunnel_bootstrap", &detail);
        audit(&auth, "tunnel_bootstrap", &detail);
        let auth_state = self.state.auth.clone();
        Ok(respond(crate::features::edge::tunnel::bootstrap(
            axum::extract::State(auth_state),
            AxumJson(crate::features::edge::tunnel::BootstrapRequest {
                api_token: input.api_token,
                account_id: input.account_id,
                zone_id: input.zone_id,
                zone_name: input.zone_name,
                tunnel_id: input.tunnel_id,
                tunnel_name: input.tunnel_name,
                expose_panel: input.expose_panel,
                allow_email: input.allow_email,
            }),
        ))
        .await)
    }

    // ---- Carbon v4: Database Suite + Pro Security + Monitoring + Migration ----

    #[tool(description = "List users/roles/ACLs on a managed database container.")]
    async fn list_db_users(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "read");
        audit(&auth, "list_db_users", &input.id);
        Ok(
            respond(crate::features::databases::db_ops::list_users(AxumPath(
                input.id,
            )))
            .await,
        )
    }

    #[tool(
        description = "Create a database user/role with read, readwrite, or admin privilege preset.",
        annotations(destructive_hint = false)
    )]
    async fn create_db_user(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<DbUserCreateInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        let detail = format!(
            "{} user={} priv={:?}",
            input.id, input.username, input.privilege
        );
        approval_gate!(auth, "create_db_user", &detail);
        audit(&auth, "create_db_user", &detail);
        Ok(respond(crate::features::databases::db_ops::create_user(
            AxumPath(input.id),
            AxumJson(crate::features::databases::db_ops::CreateUserBody {
                username: input.username,
                password: input.password,
                database: input.database,
                privilege: input.privilege,
                host: input.host,
            }),
        ))
        .await)
    }

    #[tool(
        description = "Drop a non-reserved database user/role from a managed database container.",
        annotations(destructive_hint = true)
    )]
    async fn drop_db_user(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<DbUserDropInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        let detail = format!("{} user={}", input.id, input.username);
        approval_gate!(auth, "drop_db_user", &detail);
        audit(&auth, "drop_db_user", &detail);
        let mut q = std::collections::HashMap::new();
        if let Some(h) = input.host {
            q.insert("host".to_string(), h);
        }
        Ok(respond(crate::features::databases::db_ops::drop_user(
            AxumPath((input.id, input.username)),
            AxumQuery(q),
        ))
        .await)
    }

    #[tool(
        description = "Inspect table/collection sizes and health stats for a database container."
    )]
    async fn get_db_stats(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "read");
        audit(&auth, "get_db_stats", &input.id);
        Ok(respond(crate::features::databases::db_ops::get_stats(
            AxumPath(input.id),
            AxumQuery(std::collections::HashMap::new()),
        ))
        .await)
    }

    #[tool(description = "List active queries/connections inside a database container.")]
    async fn list_db_processes(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "read");
        audit(&auth, "list_db_processes", &input.id);
        Ok(respond(crate::features::databases::db_ops::list_processes(
            AxumPath(input.id),
        ))
        .await)
    }

    #[tool(
        description = "Terminate an active database query/connection by PID.",
        annotations(destructive_hint = true)
    )]
    async fn kill_db_query(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<DbKillInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        let detail = format!("{} pid={}", input.id, input.pid);
        approval_gate!(auth, "kill_db_query", &detail);
        audit(&auth, "kill_db_query", &detail);
        Ok(
            respond(crate::features::databases::db_ops::kill_process(AxumPath(
                (input.id, input.pid),
            )))
            .await,
        )
    }

    #[tool(
        description = "Run the Carbon security risk audit and return a 0-100 posture score with findings."
    )]
    async fn get_security_audit(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "read");
        audit(&auth, "get_security_audit", "host");
        let auth_state = self.state.auth.clone();
        Ok(
            respond(crate::features::security::security_audit::run_audit(
                axum::extract::State(auth_state),
            ))
            .await,
        )
    }

    #[tool(description = "Inspect recent WAF blocked requests (403/429/444) and top attacker IPs.")]
    async fn get_waf_hits(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "read");
        audit(&auth, "get_waf_hits", "nginx");
        Ok(
            respond(crate::features::security::waf::get_waf_hits(AxumQuery(
                std::collections::HashMap::new(),
            )))
            .await,
        )
    }

    #[tool(
        description = "Ban an IP address in Carbon's persistent ban list (and optional fail2ban jail).",
        annotations(destructive_hint = true)
    )]
    async fn ban_ip(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<BanIpInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "admin");
        let detail = format!("ip={} jail={:?}", input.ip, input.jail);
        approval_gate!(auth, "ban_ip", &detail);
        audit(&auth, "ban_ip", &detail);
        Ok(
            respond(crate::features::security::fail2ban::ban_ip(AxumJson(
                crate::features::security::fail2ban::BanBody {
                    ip: input.ip,
                    jail: input.jail,
                    reason: input.reason,
                    ttl_hours: input.ttl_hours,
                },
            )))
            .await,
        )
    }

    #[tool(
        description = "Remove an IP address from Carbon's persistent ban list and fail2ban jails.",
        annotations(destructive_hint = false)
    )]
    async fn unban_ip(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "admin");
        approval_gate!(auth, "unban_ip", &input.id);
        audit(&auth, "unban_ip", &input.id);
        Ok(
            respond(crate::features::security::fail2ban::unban_ip(AxumPath(
                input.id,
            )))
            .await,
        )
    }

    #[tool(description = "List file-integrity tamper watches and last detected changes.")]
    async fn list_tamper_watches(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "read");
        audit(&auth, "list_tamper_watches", "all");
        Ok(respond(crate::features::security::tamper::list_watches()).await)
    }

    #[tool(description = "List uptime monitors, latency, and uptime percentages.")]
    async fn list_monitors(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "read");
        audit(&auth, "list_monitors", "all");
        Ok(respond(crate::features::observability::monitors::list_monitors()).await)
    }

    #[tool(
        description = "Get traffic analytics (status buckets, top paths, top IPs, bots) for a managed Nginx site."
    )]
    async fn get_site_analytics(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "read");
        audit(&auth, "get_site_analytics", &input.id);
        Ok(
            respond(crate::features::sites::site_analytics::get_site_analytics(
                AxumPath(input.id),
            ))
            .await,
        )
    }

    #[tool(
        description = "Export a checksummed whole-host Carbon configuration migration bundle.",
        annotations(destructive_hint = false)
    )]
    async fn export_migration_bundle(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        approval_gate!(auth, "export_migration_bundle", "host");
        audit(&auth, "export_migration_bundle", "host");
        Ok(respond(crate::features::backups::migration::export_migration_bundle()).await)
    }

    // ---- MCP Power-Up: SRE Triage, Surgical Patch, Async Jobs, Undo, Runbook ----

    #[tool(
        description = "One-call parallel host triage: telemetry, doctor checks, security posture score, listening ports, monitors, and runbook summary."
    )]
    async fn host_triage(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "read");
        audit(&auth, "host_triage", "host");
        let (telemetry, ports, monitors) = tokio::join!(
            json_body(crate::features::observability::telemetry::get_telemetry()),
            json_body(crate::features::host::network::list_ports()),
            json_body(crate::features::observability::monitors::list_monitors()),
        );
        let audit_score = json_body(crate::features::security::security_audit::run_audit(
            axum::extract::State(self.state.auth.clone()),
        ))
        .await
        .ok();
        Ok(CallToolResult::structured(serde_json::json!({
            "telemetry": telemetry.ok(),
            "security_audit": audit_score,
            "ports": ports.ok(),
            "monitors": monitors.ok(),
            "live_sessions": super::policy::list_sessions(),
            "runbook_excerpt": super::runbook::read_runbook().chars().take(1200).collect::<String>(),
        })))
    }

    #[tool(
        description = "Surgical exact search-and-replace inside a file (auto-records an undo snapshot; supports dry_run preview)."
    )]
    async fn patch_file(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<PatchFileInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "files");
        audit(&auth, "patch_file", &input.path);
        let path = std::path::PathBuf::from(input.path.trim());
        if !crate::features::host::files::is_safe_path(&path) {
            return Ok(tool_error("unsafe file path"));
        }
        let Ok(content) = std::fs::read_to_string(&path) else {
            return Ok(tool_error(format!("cannot read {}", input.path)));
        };
        let matches = content.matches(&input.target).count();
        if matches == 0 {
            return Ok(tool_error("target string not found in file"));
        }
        if matches > 1 && !input.replace_all.unwrap_or(false) {
            return Ok(tool_error(format!(
                "target string matched {matches} times; pass more context or set replace_all: true"
            )));
        }
        let updated = if input.replace_all.unwrap_or(false) {
            content.replace(&input.target, &input.replacement)
        } else {
            content.replacen(&input.target, &input.replacement, 1)
        };
        if input.dry_run.unwrap_or(false) {
            return Ok(CallToolResult::structured(serde_json::json!({
                "dry_run": true,
                "path": input.path,
                "matches": matches,
                "bytes_before": content.len(),
                "bytes_after": updated.len(),
            })));
        }
        let undo_id = super::undo::record_snapshot("patch_file", &path);
        if let Err(e) = crate::platform::paths::atomic_write(&path, updated) {
            return Ok(tool_error(format!("failed to write file: {e}")));
        }
        Ok(CallToolResult::structured(serde_json::json!({
            "status": "patched",
            "path": input.path,
            "matches": matches,
            "undo_id": undo_id,
        })))
    }

    #[tool(
        description = "Start a non-blocking async background shell job (prevents 60s MCP client timeouts on docker build / apt upgrade)."
    )]
    async fn start_job(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<StartJobInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "exec");
        let detail = input.command.chars().take(160).collect::<String>();
        approval_gate!(auth, "start_job", &detail);
        audit(&auth, "start_job", &detail);
        let cwd = input.cwd.unwrap_or_else(|| self.state.workspace.clone());
        match super::jobs::start_job(input.command, cwd) {
            Ok(snap) => Ok(CallToolResult::structured(serde_json::json!(snap))),
            Err(e) => Ok(tool_error(e)),
        }
    }

    #[tool(description = "List running and recent async background jobs.")]
    async fn list_jobs(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "read");
        audit(&auth, "list_jobs", "all");
        Ok(CallToolResult::structured(serde_json::json!(
            super::jobs::list_jobs()
        )))
    }

    #[tool(description = "Fetch status, exit code, and trailing logs of an async background job.")]
    async fn tail_job_logs(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "read");
        audit(&auth, "tail_job_logs", &input.id);
        match super::jobs::get_job(&input.id) {
            Some(snap) => Ok(CallToolResult::structured(serde_json::json!(snap))),
            None => Ok(tool_error("job not found")),
        }
    }

    #[tool(
        description = "Kill a running async background job process group.",
        annotations(destructive_hint = true)
    )]
    async fn kill_job(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "exec");
        approval_gate!(auth, "kill_job", &input.id);
        audit(&auth, "kill_job", &input.id);
        Ok(CallToolResult::structured(serde_json::json!({
            "killed": super::jobs::kill_job(&input.id),
            "id": input.id,
        })))
    }

    #[tool(
        description = "Run an ordered list of shell commands sequentially with per-step timing and optional stop_on_error."
    )]
    async fn batch_exec(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<BatchExecInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "exec");
        let summary = format!("{} step(s)", input.commands.len());
        approval_gate!(auth, "batch_exec", &summary);
        audit(&auth, "batch_exec", &summary);
        let cwd = input.cwd.unwrap_or_else(|| self.state.workspace.clone());
        let stop_on_error = input.stop_on_error.unwrap_or(true);
        let mut results = Vec::new();
        for cmd in input.commands.into_iter().take(15) {
            let req = exec::ExecRequest {
                command: &cmd,
                cwd: &cwd,
                timeout: Some(Duration::from_secs(60)),
                env: None,
            };
            match exec::run(self.state.exec, req).await {
                Ok(out) => {
                    let failed = out.exit_code != Some(0) || out.timed_out;
                    results.push(serde_json::json!({ "command": cmd, "outcome": out }));
                    if failed && stop_on_error {
                        break;
                    }
                }
                Err(e) => {
                    results.push(serde_json::json!({ "command": cmd, "error": e }));
                    if stop_on_error {
                        break;
                    }
                }
            }
        }
        Ok(CallToolResult::structured(
            serde_json::json!({ "results": results }),
        ))
    }

    #[tool(
        description = "Read the persistent server runbook (host notes, ports, backups, conventions)."
    )]
    async fn get_runbook(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "read");
        audit(&auth, "get_runbook", "read");
        Ok(CallToolResult::structured(serde_json::json!({
            "content": super::runbook::read_runbook(),
        })))
    }

    #[tool(
        description = "Append a durable operational note to the server runbook for future agents."
    )]
    async fn append_runbook_note(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<RunbookNoteInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        approval_gate!(auth, "append_runbook_note", &input.note);
        audit(&auth, "append_runbook_note", &input.note);
        match super::runbook::append_note(&input.note) {
            Ok(_) => Ok(CallToolResult::structured(
                serde_json::json!({ "status": "appended" }),
            )),
            Err(e) => Ok(tool_error(e)),
        }
    }

    #[tool(description = "List recent reversible undo snapshots captured before agent file edits.")]
    async fn list_undo_snapshots(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "read");
        audit(&auth, "list_undo_snapshots", "all");
        let items: Vec<serde_json::Value> = super::undo::list_undo()
            .into_iter()
            .rev()
            .map(|u| {
                serde_json::json!({
                    "id": u.id,
                    "tool": u.tool,
                    "target_path": u.target_path,
                    "created_epoch": u.created_epoch,
                    "prev_bytes_len": u.prev_bytes_len,
                })
            })
            .collect();
        Ok(CallToolResult::structured(serde_json::json!(items)))
    }

    #[tool(
        description = "Restore a file to its previous state from an undo snapshot ID.",
        annotations(destructive_hint = true)
    )]
    async fn undo_change(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        approval_gate!(auth, "undo_change", &input.id);
        audit(&auth, "undo_change", &input.id);
        match super::undo::restore_snapshot(&input.id) {
            Ok(path) => Ok(CallToolResult::structured(
                serde_json::json!({ "status": "restored", "path": path }),
            )),
            Err(e) => Ok(tool_error(e)),
        }
    }
}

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

// ---------------------------------------------------------------------------
// Prompt surface
// ---------------------------------------------------------------------------
//
// Prompts are reusable, agent-facing instructions. They execute nothing on the
// host themselves: they hand the *agent* a precise, tool-aware plan. Like the
// tool surface they are gated behind the `read` scope, and they are only listed
// to a token that holds it.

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

#[prompt_router]
impl CarbonMcp {
    #[prompt(
        name = "deploy_project",
        description = "Plan and carry out a deployment of a local project or git repository onto this Carbon Panel host, using only the tools the calling token is entitled to."
    )]
    async fn deploy_project(
        &self,
        Parameters(args): Parameters<DeployProjectArgs>,
    ) -> Vec<PromptMessage> {
        let runtime = args.runtime.unwrap_or_else(|| "auto".to_string());
        let port = args
            .port
            .map(|p| p.to_string())
            .unwrap_or_else(|| "auto-detect".to_string());
        let notes = match args.notes {
            Some(n) if !n.trim().is_empty() => {
                format!("\nAdditional constraints to respect:\n{n}")
            }
            _ => String::new(),
        };
        let text = format!(
            "You are deploying an application onto a self-hosted Linux server through the Carbon Panel MCP server.\n\
             \n\
             Project: `{path}`\n\
             Preferred runtime: {runtime}\n\
             Target port: {port}{notes}\n\
             \n\
             Work through the following steps, calling tools as you go and adapting the plan to what you find:\n\
             1. Inspect the project. Use `list_directory`, `read_file` and `search_files` to read manifests \
             (`package.json`, `requirements.txt`, `pyproject.toml`, `go.mod`, `Cargo.toml`, `Dockerfile`, \
             `docker-compose.yml`) and determine the stack, build command and required environment variables.\n\
             2. Choose a runtime:\n\
                - `docker`/`compose`: build or select an image and start it with `compose_up` (inline YAML) or \
             `create_container`. Prefer named volumes and an explicit restart policy.\n\
                - `node`/`python`/other: stage files with `write_file`, install dependencies with `run_command`, and \
             supervise the process (a systemd unit via `run_command`, or a managed service).\n\
                - git repositories: prefer `create_deploy_pipeline` + `trigger_deploy` so later updates are reproducible.\n\
             3. Verify: `list_containers` / `container_stats` / `container_logs`, `list_ports` to confirm the port is bound, \
             and a smoke test with `run_command` (e.g. `curl -fsS http://127.0.0.1:{port}/`).\n\
             4. Expose it if requested: `publish_tunnel_route` and confirm with `list_tunnel_routes`.\n\
             5. Report back with what you deployed, the exact files/commands you changed, the URL/port, and follow-ups.\n\
             \n\
             Guidelines: never commit secrets; prefer immutable image tags; keep every change reversible; if a required \
             scope is missing you must stop and ask the operator to mint a token that has it.",
            path = args.path,
            runtime = runtime,
            port = port,
            notes = notes,
        );
        vec![PromptMessage::new_text(Role::User, text)]
    }

    #[prompt(
        name = "diagnose_host",
        description = "Investigate a service, container, port or performance problem on this host and return ranked hypotheses with the evidence gathered."
    )]
    async fn diagnose_host(
        &self,
        Parameters(args): Parameters<DiagnoseHostArgs>,
    ) -> Vec<PromptMessage> {
        let target = args
            .target
            .unwrap_or_else(|| "the host overall".to_string());
        let symptom = args
            .symptom
            .unwrap_or_else(|| "no specific symptom was provided".to_string());
        let text = format!(
            "Diagnose a problem on this Carbon Panel host. Focus: {target}. Reported symptom: {symptom}.\n\
             \n\
             Gather evidence first, then reason:\n\
             1. Baseline: `get_system_info` (CPU, memory, load, disk, temperature), `get_network_status`, `get_firewall`.\n\
             2. Services and processes: `list_services`, `list_units`, `list_processes`, then `get_journal` for the \
             relevant unit (filter by priority `err`/`warning`).\n\
             3. Containers: `list_containers`, `inspect_container`, `container_stats`, `container_logs`.\n\
             4. Networking: `list_ports` to confirm what is (not) listening, and `get_firewall` for blocked rules.\n\
             5. Only if permitted, run read-only probes with `run_command` (e.g. `df -h`, `ss -ltnp`, `dmesg | tail`).\n\
             \n\
             Then return: (a) the most likely root causes ranked by confidence, (b) the specific evidence for each, \
             (c) the minimal, reversible remediation steps with the exact tools to call, and (d) what to monitor to \
             confirm the fix. Do not apply destructive changes without first stating the blast radius.",
            target = target,
            symptom = symptom,
        );
        vec![PromptMessage::new_text(Role::User, text)]
    }
}

// ---------------------------------------------------------------------------
// Resource surface
// ---------------------------------------------------------------------------
//
// Resources give a connected agent read-only context it can fetch by URI. They
// reuse the same read-only domain handlers as the tools, require the `read`
// scope, and are serialised as pretty-printed JSON.

const RESOURCE_TELEMETRY: &str = "carbon://system/telemetry";
const RESOURCE_ACTIVITY: &str = "carbon://system/activity";
const RESOURCE_SERVICES: &str = "carbon://system/services";
const RESOURCE_PORTS: &str = "carbon://system/ports";
const RESOURCE_OVERVIEW: &str = "carbon://system/overview";
const RESOURCE_CAPABILITIES: &str = "carbon://system/capabilities";
const RESOURCE_MCP_INFO: &str = "carbon://mcp/info";
const RESOURCE_RUNBOOK: &str = "carbon://agent/runbook";
const RESOURCE_SECURITY_AUDIT: &str = "carbon://security/audit";
const RESOURCE_DATABASES: &str = "carbon://databases/list";
const RESOURCE_MONITORS: &str = "carbon://monitors/status";
const RESOURCE_APPROVALS: &str = "carbon://mcp/approvals/pending";
const TEMPLATE_JOURNAL: &str = "carbon://journal/{unit}";

/// The concrete, always-available resources.
fn resource_catalog() -> Vec<Resource> {
    vec![
        Resource::new(RESOURCE_OVERVIEW, "Host overview")
            .with_description("Aggregated snapshot: telemetry plus counts of containers, stacks, deploys, cron jobs, backups, tunnel routes, ports and services.")
            .with_mime_type("application/json"),
        Resource::new(RESOURCE_CAPABILITIES, "Host capabilities")
            .with_description("OS/kernel/arch, installed runtimes and tooling, memory/swap/disk headroom.")
            .with_mime_type("application/json"),
        Resource::new(RESOURCE_TELEMETRY, "Host telemetry")
            .with_description("Live CPU, memory, load, disk, network and temperature snapshot.")
            .with_mime_type("application/json"),
        Resource::new(RESOURCE_SERVICES, "Systemd services")
            .with_description("Managed systemd units with active and enabled state.")
            .with_mime_type("application/json"),
        Resource::new(RESOURCE_PORTS, "Listening ports")
            .with_description("Listening TCP/UDP ports with the owning processes.")
            .with_mime_type("application/json"),
        Resource::new(RESOURCE_ACTIVITY, "Panel activity log")
            .with_description("Recent panel activity entries, newest first.")
            .with_mime_type("application/json"),
        Resource::new(RESOURCE_MCP_INFO, "MCP session info")
            .with_description("Identity, granted scopes and exec limits for the calling token.")
            .with_mime_type("application/json"),
        Resource::new(RESOURCE_RUNBOOK, "Agent server runbook")
            .with_description("Persistent markdown notes describing ports, backups, conventions, and do-not-touch rules.")
            .with_mime_type("text/markdown"),
        Resource::new(RESOURCE_SECURITY_AUDIT, "Security posture audit")
            .with_description("Live 0-100 host security score and remediation findings.")
            .with_mime_type("application/json"),
        Resource::new(RESOURCE_DATABASES, "Database instances")
            .with_description("Detected database engines, exposure status, and capabilities.")
            .with_mime_type("application/json"),
        Resource::new(RESOURCE_MONITORS, "Uptime monitors")
            .with_description("Active HTTP/TCP monitors with uptime % and latency.")
            .with_mime_type("application/json"),
        Resource::new(RESOURCE_APPROVALS, "Pending MCP approvals")
            .with_description("Approval requests currently awaiting operator confirmation.")
            .with_mime_type("application/json"),
    ]
}

/// RFC 6570 templates for parameterised resources.
fn resource_templates() -> Vec<ResourceTemplate> {
    vec![ResourceTemplate::new(TEMPLATE_JOURNAL, "Systemd journal")
        .with_description(
            "Journal entries for a systemd unit, e.g. carbon://journal/docker (last 200 lines).",
        )
        .with_mime_type("application/json")]
}

/// Await a domain handler and return its JSON body (used by MCP resources).
async fn json_body<R, F>(handler: F) -> Result<serde_json::Value, String>
where
    F: std::future::Future<Output = R>,
    R: IntoResponse,
{
    let response = handler.await.into_response();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 24 * 1024 * 1024)
        .await
        .map_err(|e| format!("failed to read handler response: {e}"))?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_else(|_| {
        serde_json::Value::String(String::from_utf8_lossy(&bytes).into_owned())
    });
    if status.is_success() {
        Ok(value)
    } else {
        Err(format!("handler returned {status}"))
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_string()
    } else {
        let mut end = max;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}…", &s[..end])
    }
}

// ---------------------------------------------------------------------------
// ServerHandler: capabilities, scope-filtered listing, prompts and resources
// ---------------------------------------------------------------------------

const SERVER_INSTRUCTIONS: &str = "Carbon Panel controls a self-hosted Linux server. Tools are grouped by the scope of the calling bearer token: 'read' (telemetry, containers, logs, packages), 'files' (filesystem), 'deploy' (containers, services, deploy pipelines, cron, backups, tunnels), 'exec' (run_command) and 'admin' (power, signals). Only the tools, prompts and resources your token is entitled to are listed; prompts and resources require the 'read' scope. Mutating calls are audited.";

#[tool_handler(router = Self::tool_router())]
impl ServerHandler for CarbonMcp {
    /// Advertise tools, prompts *and* resources. The macro-generated `get_info`
    /// only enables tools and prompts, so resources need this explicit override.
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_prompts()
                .enable_resources()
                .build(),
        )
        .with_server_info(Implementation::new(
            "carbon-panel",
            env!("CARGO_PKG_VERSION"),
        ))
        .with_instructions(SERVER_INSTRUCTIONS.to_string())
    }

    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        reject_cursor(request.as_ref())?;
        let auth = McpAuth::from_context(&context);
        let tools = self
            .tool_router
            .list_all()
            .into_iter()
            .filter(|tool| match required_scope(tool.name.as_ref()) {
                None => true,
                Some(scope) => auth.as_ref().is_some_and(|a| a.has_scope(scope)),
            })
            .collect();
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn list_prompts(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, ErrorData> {
        reject_cursor(request.as_ref())?;
        let allowed = McpAuth::from_context(&context).is_some_and(|a| a.has_scope("read"));
        let prompts = if allowed {
            self.prompt_router.list_all()
        } else {
            Vec::new()
        };
        Ok(ListPromptsResult::with_all_items(prompts))
    }

    async fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, ErrorData> {
        if !McpAuth::from_context(&context).is_some_and(|a| a.has_scope("read")) {
            return Err(ErrorData::invalid_request(
                "permission denied: prompts require the 'read' scope",
                None,
            ));
        }
        let prompt_context = PromptContext::new(self, request.name, request.arguments, context);
        self.prompt_router.get_prompt(prompt_context).await
    }

    async fn list_resources(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        reject_cursor(request.as_ref())?;
        let allowed = McpAuth::from_context(&context).is_some_and(|a| a.has_scope("read"));
        let resources = if allowed {
            resource_catalog()
        } else {
            Vec::new()
        };
        Ok(ListResourcesResult::with_all_items(resources))
    }

    async fn list_resource_templates(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, ErrorData> {
        reject_cursor(request.as_ref())?;
        let allowed = McpAuth::from_context(&context).is_some_and(|a| a.has_scope("read"));
        let templates = if allowed {
            resource_templates()
        } else {
            Vec::new()
        };
        Ok(ListResourceTemplatesResult::with_all_items(templates))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        if !McpAuth::from_context(&context).is_some_and(|a| a.has_scope("read")) {
            return Err(ErrorData::invalid_request(
                "permission denied: reading resources requires the 'read' scope",
                None,
            ));
        }
        let uri = request.uri;
        let value = match uri.as_str() {
            RESOURCE_OVERVIEW => Ok(overview_json().await),
            RESOURCE_CAPABILITIES => Ok(capabilities_json().await),
            RESOURCE_TELEMETRY => {
                json_body(crate::features::observability::telemetry::get_telemetry()).await
            }
            RESOURCE_ACTIVITY => {
                json_body(crate::features::observability::activity::list_activity()).await
            }
            RESOURCE_SERVICES => json_body(crate::features::host::services::list_services()).await,
            RESOURCE_PORTS => json_body(crate::features::host::network::list_ports()).await,
            RESOURCE_RUNBOOK => Ok(serde_json::Value::String(super::runbook::read_runbook())),
            RESOURCE_SECURITY_AUDIT => {
                json_body(crate::features::security::security_audit::run_audit(
                    axum::extract::State(self.state.auth.clone()),
                ))
                .await
            }
            RESOURCE_DATABASES => {
                json_body(crate::features::databases::engines::list_databases()).await
            }
            RESOURCE_MONITORS => {
                json_body(crate::features::observability::monitors::list_monitors()).await
            }
            RESOURCE_APPROVALS => Ok(serde_json::json!(super::approvals::list_approvals()
                .into_iter()
                .filter(|a| a.status == "pending")
                .collect::<Vec<_>>())),
            RESOURCE_MCP_INFO => Ok(serde_json::json!({
                "server": "carbon-panel",
                "version": env!("CARGO_PKG_VERSION"),
                "workspace": self.state.workspace,
                "exec_timeout_secs": self.state.exec.timeout.as_secs(),
                "exec_max_timeout_secs": self.state.exec.max_timeout.as_secs(),
                "exec_max_output_bytes": self.state.exec.max_output_bytes,
                "scopes": McpAuth::from_context(&context)
                    .map(|a| a.scopes)
                    .unwrap_or_default(),
            })),
            other if other.starts_with("carbon://journal/") => {
                let unit = other.trim_start_matches("carbon://journal/").to_string();
                json_body(crate::features::observability::journal::get_journal(
                    AxumQuery(crate::features::observability::journal::JournalQuery {
                        unit: Some(unit),
                        priority: None,
                        lines: Some(200),
                        q: None,
                    }),
                ))
                .await
            }
            _ => Err(format!("unknown resource: {uri}")),
        };
        let value = value.map_err(|e| {
            ErrorData::resource_not_found(format!("cannot read '{uri}': {e}"), None)
        })?;
        let text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| "null".to_string());
        let contents = vec![ResourceContents::text(text, uri).with_mime_type("application/json")];
        Ok(ReadResourceResult::new(contents).into())
    }
}

#[cfg(test)]
mod tests {
    use super::required_scope;

    #[test]
    fn required_scope_enforces_least_privilege() {
        assert_eq!(required_scope("whoami"), None);
        assert_eq!(required_scope("list_containers"), Some("read"));
        assert_eq!(required_scope("read_file"), Some("files"));
        assert_eq!(required_scope("write_file"), Some("files"));
        assert_eq!(required_scope("delete_path"), Some("files"));
        assert_eq!(required_scope("trigger_deploy"), Some("deploy"));
        assert_eq!(required_scope("create_database"), Some("deploy"));
        assert_eq!(required_scope("delete_backup"), Some("deploy"));
        assert_eq!(required_scope("run_command"), Some("exec"));
        assert_eq!(required_scope("start_job"), Some("exec"));
        assert_eq!(required_scope("system_power"), Some("admin"));
        assert_eq!(required_scope("signal_process"), Some("admin"));
        assert_eq!(required_scope("apply_firewall_rule"), Some("admin"));
    }
}
