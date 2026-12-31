//! MCP resource catalog, RFC 6570 templates, and `read_resource` dispatch.
//! Extracted from `mcp/tools.rs`.

use axum::extract::Query as AxumQuery;
use rmcp::{
    model::{
        ErrorData, ReadResourceRequestParams, ReadResourceResponse, Resource, ResourceContents,
        ResourceTemplate,
    },
    service::RequestContext,
    RoleServer,
};

use super::tools::json_body;
use super::tools_support::{capabilities_json, overview_json};
use super::{McpAuth, McpState};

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
pub(super) fn resource_catalog() -> Vec<Resource> {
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

/// The tool that a resource exposes data for. Preset/toolset profiles gate
/// resources the same way they gate tools, so an observer or launchpad token
/// cannot read logs/runbooks/security data outside its assigned surface.
pub(super) fn resource_tool(uri: &str) -> &'static str {
    match uri {
        RESOURCE_TELEMETRY => "get_system_info",
        RESOURCE_ACTIVITY => "list_activity",
        RESOURCE_SERVICES => "list_services",
        RESOURCE_PORTS => "list_ports",
        RESOURCE_RUNBOOK => "get_runbook",
        RESOURCE_SECURITY_AUDIT => "get_security_audit",
        RESOURCE_DATABASES => "list_databases",
        RESOURCE_MONITORS => "list_monitors",
        u if u.starts_with("carbon://journal/") => "get_journal",
        // Discovery/identity/overview/approvals are always visible.
        RESOURCE_OVERVIEW | RESOURCE_CAPABILITIES | RESOURCE_MCP_INFO | RESOURCE_APPROVALS => {
            "whoami"
        }
        _ => "whoami",
    }
}

pub(super) fn resource_allowed_for_auth(uri: &str, auth: &McpAuth) -> bool {
    super::toolsets::tool_allowed_for_auth(resource_tool(uri), auth)
}

/// Prompt ↔ tool profile mapping so prompts can't be used to bypass toolset
/// restrictions.
pub(super) fn prompt_allowed_for_auth(name: &str, auth: &McpAuth) -> bool {
    let tool = match name {
        "deploy_project" => "launch_app",
        "golden_path" => "launch_app",
        "diagnose_host" => "host_triage",
        _ => return false,
    };
    super::toolsets::tool_allowed_for_auth(tool, auth)
}

/// RFC 6570 templates for parameterised resources.
pub(super) fn resource_templates() -> Vec<ResourceTemplate> {
    vec![ResourceTemplate::new(TEMPLATE_JOURNAL, "Systemd journal")
        .with_description(
            "Journal entries for a systemd unit, e.g. carbon://journal/docker (last 200 lines).",
        )
        .with_mime_type("application/json")]
}

pub(super) async fn read_resource(
    state: &McpState,
    request: ReadResourceRequestParams,
    context: RequestContext<RoleServer>,
) -> Result<ReadResourceResponse, ErrorData> {
    let auth = McpAuth::from_context(&context)
        .filter(|a| a.has_scope("read"))
        .ok_or_else(|| {
            ErrorData::invalid_request(
                "permission denied: reading resources requires the 'read' scope",
                None,
            )
        })?;
    let uri = request.uri;
    if !resource_allowed_for_auth(&uri, &auth) {
        return Err(ErrorData::invalid_request(
            format!("permission denied: resource '{uri}' is outside this token's active preset/toolset profile"),
            None,
        ));
    }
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
                axum::extract::State(state.auth.clone()),
            ))
            .await
        }
        RESOURCE_DATABASES => {
            json_body(crate::features::databases::engines::list_databases()).await
        }
        RESOURCE_MONITORS => {
            json_body(crate::features::observability::monitors::list_monitors()).await
        }
        RESOURCE_APPROVALS => Ok(serde_json::json!(state
            .approvals
            .list_approvals()
            .into_iter()
            .filter(|a| a.status == "pending")
            .collect::<Vec<_>>())),
        RESOURCE_MCP_INFO => Ok(serde_json::json!({
            "server": "carbon-panel",
            "version": env!("CARGO_PKG_VERSION"),
            "workspace": state.workspace,
            "exec_timeout_secs": state.exec.timeout.as_secs(),
            "exec_max_timeout_secs": state.exec.max_timeout.as_secs(),
            "exec_max_output_bytes": state.exec.max_output_bytes,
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
    let value = value
        .map_err(|e| ErrorData::resource_not_found(format!("cannot read '{uri}': {e}"), None))?;
    let text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| "null".to_string());
    let contents = vec![ResourceContents::text(text, uri).with_mime_type("application/json")];
    Ok(rmcp::model::ReadResourceResult::new(contents).into())
}
