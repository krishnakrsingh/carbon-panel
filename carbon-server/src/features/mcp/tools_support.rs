//! MCP authorization, scope matrix, error formatting, and response helpers.
//! Extracted from `mcp/tools.rs`.

use axum::{body::to_bytes, response::IntoResponse};
use rmcp::{
    model::{CallToolResult, ContentBlock},
    service::RequestContext,
    RoleServer,
};

use super::tools::json_body;
use super::McpAuth;

// ---------------------------------------------------------------------------
// Authorisation + response helpers
// ---------------------------------------------------------------------------

/// Pull the authenticated principal off the request and assert it carries
/// `scope` (and optional toolset membership when calling `tool`). An empty
/// `scope` means "any authenticated token".
pub(super) fn authorize(
    ctx: &RequestContext<RoleServer>,
    scope: &str,
) -> Result<McpAuth, CallToolResult> {
    authorize_tool(ctx, scope, None)
}

/// Like [`authorize`], additionally enforcing the token's toolset/preset profile.
pub(super) fn authorize_tool(
    ctx: &RequestContext<RoleServer>,
    scope: &str,
    tool: Option<&str>,
) -> Result<McpAuth, CallToolResult> {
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
    if let Some(t) = tool {
        if !super::toolsets::tool_allowed_for_auth(t, &auth) {
            return Err(tool_error(format!(
                "tool '{t}' is not enabled in this token's active toolset/preset profile (call list_toolsets to inspect)"
            )));
        }
    }
    Ok(auth)
}

/// `let auth = guard!(ctx, "deploy");` — early-returns a tool error when the
/// caller is not authorised for the scope.
macro_rules! guard {
    ($ctx:expr, $scope:expr) => {
        match crate::features::mcp::tools_support::authorize(&$ctx, $scope) {
            Ok(auth) => auth,
            Err(result) => return Ok(result),
        }
    };
}

/// `let auth = guard_tool!(ctx, "deploy", "launch_app");` — enforces both
/// scope and active toolset/preset membership.
macro_rules! guard_tool {
    ($ctx:expr, $scope:expr, $tool:expr) => {
        match crate::features::mcp::tools_support::authorize_tool(&$ctx, $scope, Some($tool)) {
            Ok(auth) => auth,
            Err(result) => return Ok(result),
        }
    };
}

/// Enforce a token's optional `workspace_root` on a filesystem path, returning
/// a tool error result when the path escapes (or is relative). No-op when the
/// token has no workspace root.
pub(super) fn enforce_workspace(auth: &McpAuth, path: &str) -> Result<(), CallToolResult> {
    if let Some(root) = auth.workspace_root.as_deref() {
        if let Err(e) = super::exec::path_within_workspace(root, path) {
            return Err(tool_error(e));
        }
    }
    Ok(())
}

/// `workspace_guard!(auth, &input.path);` - early-returns a tool error if the
/// path is outside this token's workspace root.
macro_rules! workspace_guard {
    ($auth:expr, $path:expr) => {
        if let Err(result) = crate::features::mcp::tools_support::enforce_workspace(&$auth, $path) {
            return Ok(result);
        }
    };
}

/// `approval_gate!(self.state, auth, "run_command", &input.command);` - when
/// the calling token requires approval, records a pending request and waits
/// up to `wait_for_approval_secs` (default 60s) so the operator can approve
/// in Carbon UI and the agent continues *in the same turn*. Falls back cleanly
/// to an `approval_required` tool error with the approval ID on timeout/deny.
macro_rules! approval_gate {
    ($state:expr, $auth:expr, $tool:expr, $detail:expr) => {
        if let Err(msg) = $state
            .approvals
            .wait_or_return(&$auth, $tool, $detail)
            .await
        {
            crate::features::observability::activity::record(
                "mcp.denied",
                &format!(
                    "[{}] {} blocked: {}",
                    $auth.token_name,
                    $tool,
                    crate::features::mcp::tools::truncate(&msg, 160)
                ),
                "err",
            );
            return Ok(crate::features::mcp::tools_support::tool_error(msg));
        }
    };
}

pub(super) fn tool_error(message: impl Into<String>) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message.into())])
}

/// Append an entry to the panel activity log for this tool invocation.
pub(super) fn audit(state: &super::McpState, auth: &McpAuth, tool: &str, detail: &str) {
    state.sessions.record_tool(&auth.token_id, tool);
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
pub(super) async fn overview_json() -> serde_json::Value {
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

    pub(super) fn arr_len(v: &Result<serde_json::Value, String>) -> usize {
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
pub(super) async fn capabilities_json() -> serde_json::Value {
    let probes: [(&str, Vec<&str>); 12] = [
        ("docker", vec!["--version"]),
        ("docker_compose", vec!["compose", "version"]),
        ("nginx", vec!["-v"]),
        ("git", vec!["--version"]),
        ("rclone", vec!["version"]),
        ("python3", vec!["--version"]),
        ("node", vec!["--version"]),
        ("go", vec!["version"]),
        ("rustc", vec!["--version"]),
        ("systemctl", vec!["--version"]),
        ("cloudflared", vec!["--version"]),
        ("apt_get", vec!["--version"]),
    ];
    let mut runtimes = serde_json::Map::new();
    for (name, args) in probes {
        let binary = name.replace('_', "-");
        runtimes.insert(name.to_string(), probe_version(&binary, &args).into());
    }

    let os_support = crate::platform::distro::detect_os_support();
    let telemetry = json_body(crate::features::observability::telemetry::get_telemetry())
        .await
        .unwrap_or(serde_json::Value::Null);
    serde_json::json!({
        "os_name": telemetry.get("os_name"),
        "ubuntu_supported": os_support.ubuntu_supported,
        "ubuntu_version": if os_support.ubuntu_supported { Some(os_support.version) } else { None },
        "support_tier": os_support.support_tier,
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
pub(super) async fn respond<R, F>(handler: F) -> CallToolResult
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

/// Short content fingerprint for approval details. The full approval digest
/// still binds every byte of the request; this lets the operator see *which*
/// payload is being approved without printing secrets.
pub(super) fn short_hash(input: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(input.as_bytes());
    hex::encode(&h.finalize()[..8])
}

/// Success payload of an MCP tool handler (None when the handler returned an
/// error). Used by tools that record undo snapshots from handler results
/// (e.g. trash ids or pre-restore database snapshot names).
pub(super) fn result_json(result: &CallToolResult) -> Option<&serde_json::Value> {
    if result.is_error == Some(true) {
        None
    } else {
        result.structured_content.as_ref()
    }
}

/// Add an `undo_id` field to a successful structured tool result.
pub(super) fn attach_undo(mut result: CallToolResult, undo_id: Option<String>) -> CallToolResult {
    if let (Some(id), Some(serde_json::Value::Object(map))) =
        (undo_id, result.structured_content.as_mut())
    {
        map.insert("undo_id".to_string(), serde_json::Value::String(id));
    }
    result
}

/// The scope required to *see* and *call* each tool. `None` means any
/// authenticated token. Read-only tools fall through to `read`.
pub(super) fn required_scope(tool: &str) -> Option<&'static str> {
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
        | "restore_db_backup"
        | "delete_backup"
        | "create_backup_policy"
        | "delete_backup_policy"
        | "launch_app"
        | "github_create_webhook"
        | "github_delete_webhook"
        | "github_create_repo"
        | "cf_upsert_dns_record"
        | "cf_delete_dns_record"
        | "cf_set_ssl_mode"
        | "cf_purge_cache"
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
        | "publish_stack_site"
        | "publish_app"
        | "rollback_deploy" => "deploy",
        // Guarded shell & async jobs.
        "run_command" | "start_job" | "kill_job" | "batch_exec" => "exec",
        // Host-level hazards.
        "system_power"
        | "signal_process"
        | "apply_firewall_rule"
        | "ban_ip"
        | "unban_ip"
        | "set_exposure_mode"
        | "tunnel_bootstrap" => "admin",
        // Identity & toolset discovery: any authenticated token.
        "whoami" | "list_toolsets" => return None,
        // Everything else is a read.
        _ => "read",
    })
}
