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

use std::{sync::Arc, time::Duration};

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
        Role, ServerCapabilities, ServerConfig,
    },
    prompt, prompt_router,
    service::RequestContext,
    tool, tool_handler, tool_router, ErrorData, RoleServer, ServerHandler,
};

use super::tools_resources::{read_resource, resource_catalog, resource_templates};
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

    /// Return the canonical list of all registered MCP tool names.
    pub fn all_tool_names() -> Vec<String> {
        Self::tool_router()
            .list_all()
            .into_iter()
            .map(|t| t.name.to_string())
            .collect()
    }
}

use super::tools_inputs::*;
use super::tools_support::*;

// ---------------------------------------------------------------------------
// Tool implementations
// ---------------------------------------------------------------------------

#[tool_router]
impl CarbonMcp {
    // ----- identity --------------------------------------------------------

    #[tool(
        description = "Return the scopes, active preset/toolsets, and identity of the bearer token making this call."
    )]
    async fn whoami(&self, ctx: RequestContext<RoleServer>) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "");
        let all_names: Vec<String> = self
            .tool_router
            .list_all()
            .into_iter()
            .map(|t| t.name.to_string())
            .collect();
        let exposed = all_names
            .iter()
            .filter(|name| {
                let scope_ok = match required_scope(name) {
                    None => true,
                    Some(s) => auth.has_scope(s),
                };
                scope_ok && super::toolsets::tool_allowed_for_auth(name, &auth)
            })
            .count();
        Ok(CallToolResult::structured(serde_json::json!({
            "token_id": auth.token_id,
            "token_name": auth.token_name,
            "scopes": auth.scopes,
            "preset": auth.preset,
            "toolsets": auth.toolsets,
            "exposed_tool_count": exposed,
            "total_tool_count": all_names.len(),
            "require_approval": auth.require_approval,
            "workspace": self.state.workspace,
            "workspace_root": auth.workspace_root,
            "exec_timeout_secs": self.state.exec.timeout.as_secs(),
            "exec_max_timeout_secs": self.state.exec.max_timeout.as_secs(),
            "exec_max_output_bytes": self.state.exec.max_output_bytes,
        })))
    }

    #[tool(
        description = "List available MCP toolsets and compact presets (e.g. launchpad, observer, deployer) plus how many tools this token exposes vs the full catalog.",
        annotations(read_only_hint = true)
    )]
    async fn list_toolsets(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "");
        let all_names: Vec<String> = self
            .tool_router
            .list_all()
            .into_iter()
            .map(|t| t.name.to_string())
            .collect();
        let exposed = all_names
            .iter()
            .filter(|name| {
                let scope_ok = match required_scope(name) {
                    None => true,
                    Some(s) => auth.has_scope(s),
                };
                scope_ok && super::toolsets::tool_allowed_for_auth(name, &auth)
            })
            .count();
        Ok(CallToolResult::structured(serde_json::json!({
            "active_preset": auth.preset,
            "active_toolsets": auth.toolsets,
            "override_preset": auth.override_preset,
            "override_toolsets": auth.override_toolsets,
            "exposed_tool_count": exposed,
            "total_tool_count": all_names.len(),
            "presets": super::toolsets::preset_catalog(&all_names),
            "toolsets": super::toolsets::toolset_catalog(&all_names),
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
            self.state,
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
            &self.state,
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
            self.state,
            auth,
            "create_database",
            &format!("{}:{}", input.id, input.name)
        );
        audit(
            &self.state,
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
            self.state,
            auth,
            "drop_database",
            &format!("{}:{}", input.id, input.name)
        );
        audit(
            &self.state,
            &auth,
            "drop_database",
            &format!("{} {}", input.id, input.name),
        );
        // Safety moat: take a restorable snapshot before dropping; if the
        // snapshot cannot be produced, refuse the destructive action.
        let backup_name = match crate::features::backups::local::snapshot_database(
            &input.id,
            &input.name,
        )
        .await
        {
            Ok(name) => name,
            Err((_, e)) => {
                return Ok(tool_error(format!(
                    "could not snapshot database before drop; refusing: {e}"
                )));
            }
        };
        let container_id = input.id.clone();
        let database = input.name.clone();
        let result = respond(crate::features::databases::engines::drop_database(
            AxumPath((input.id, input.name)),
        ))
        .await;
        let undo_id = if result_json(&result).is_some() {
            Some(super::undo::record_composite(
                "drop_database",
                &database,
                &format!("Restore dropped database {database} from {backup_name}"),
                vec![super::undo::UndoStep::RestoreDatabaseBackup {
                    container_id,
                    database: database.clone(),
                    backup_name,
                }],
            ))
        } else {
            None
        };
        Ok(attach_undo(result, undo_id))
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
        let env_keys = input
            .env
            .lines()
            .filter_map(|l| l.split_once('=').map(|(k, _)| k.trim().to_string()))
            .collect::<Vec<_>>()
            .join(",");
        let env_detail = format!(
            "{} keys=[{}] bytes={} sha256={}",
            input.id,
            env_keys,
            input.env.len(),
            short_hash(&input.env)
        );
        approval_gate!(self.state, auth, "set_stack_env", &env_detail);
        audit(&self.state, &auth, "set_stack_env", &env_detail);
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
            self.state,
            auth,
            "publish_stack_site",
            &format!("{} {}:{}", input.id, input.domain, input.port)
        );
        audit(
            &self.state,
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
        let auth = guard!(ctx, "files");
        let path = match input.path {
            Some(p) => Some(p),
            None => auth.workspace_root.clone(),
        };
        if let Some(p) = path.as_deref() {
            workspace_guard!(auth, p);
        }
        Ok(respond(crate::features::host::files::list_files(AxumQuery(
            crate::features::host::files::PathQuery { path },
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
        let auth = guard!(ctx, "files");
        workspace_guard!(auth, &input.path);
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
        let auth = guard!(ctx, "files");
        let path = match input.path {
            Some(p) => Some(p),
            None => auth.workspace_root.clone(),
        };
        if let Some(p) = path.as_deref() {
            workspace_guard!(auth, p);
        }
        Ok(
            respond(crate::features::host::files::search_files(AxumQuery(
                crate::features::host::files::SearchQuery { path, q: input.q },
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
        workspace_guard!(auth, &input.path);
        audit(&self.state, &auth, "write_file", &input.path);
        let write_detail = format!(
            "{} bytes={} sha256={}",
            input.path,
            input.content.len(),
            short_hash(&input.content)
        );
        approval_gate!(self.state, auth, "write_file", &write_detail);
        if input.content.len() > 8 * 1024 * 1024 {
            return Ok(tool_error("file content exceeds the 8 MiB MCP write limit"));
        }
        let target = std::path::PathBuf::from(input.path.trim());
        if !crate::features::host::files::is_safe_path(&target)
            || crate::features::host::files::is_protected_canonical(&target)
        {
            return Ok(tool_error("unsafe or protected file path"));
        }
        let existed = target.is_file();
        let snap_id = if existed {
            super::undo::record_snapshot("write_file", &target)
        } else {
            None
        };
        let path_str = input.path.clone();
        let result = respond(crate::features::host::files::write_file(AxumJson(
            crate::features::host::files::WriteFileBody {
                path: input.path,
                content: input.content,
            },
        )))
        .await;
        let undo_id = if result_json(&result).is_some() {
            if existed {
                snap_id
            } else {
                Some(super::undo::record_composite(
                    "write_file",
                    &path_str,
                    &format!("Remove newly-created file {path_str}"),
                    vec![super::undo::UndoStep::RemoveFile {
                        path: path_str.clone(),
                    }],
                ))
            }
        } else {
            None
        };
        Ok(attach_undo(result, undo_id))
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
        workspace_guard!(auth, &input.path);
        audit(&self.state, &auth, "make_directory", &input.path);
        approval_gate!(self.state, auth, "make_directory", &input.path);
        let path_str = input.path.clone();
        let result = respond(crate::features::host::files::mkdir(AxumJson(
            crate::features::host::files::MkdirBody { path: input.path },
        )))
        .await;
        let undo_id = if result_json(&result).is_some() {
            Some(super::undo::record_composite(
                "make_directory",
                &path_str,
                &format!("Remove directory {path_str} if still empty"),
                vec![super::undo::UndoStep::RemoveDirIfEmpty {
                    path: path_str.clone(),
                }],
            ))
        } else {
            None
        };
        Ok(attach_undo(result, undo_id))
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
        workspace_guard!(auth, &input.from);
        workspace_guard!(auth, &input.to);
        let move_detail = format!("{} -> {}", input.from, input.to);
        audit(&self.state, &auth, "move_path", &move_detail);
        approval_gate!(self.state, auth, "move_path", &move_detail);
        let from = input.from.clone();
        let to = input.to.clone();
        let result = respond(crate::features::host::files::rename_path(AxumJson(
            crate::features::host::files::RenameBody {
                from: input.from,
                to: input.to,
            },
        )))
        .await;
        let undo_id = if result_json(&result).is_some() {
            Some(super::undo::record_composite(
                "move_path",
                &to,
                &format!("Move {to} back to {from}"),
                vec![super::undo::UndoStep::RenameBack {
                    from: to.clone(),
                    to: from,
                }],
            ))
        } else {
            None
        };
        Ok(attach_undo(result, undo_id))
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
        workspace_guard!(auth, &input.path);
        audit(&self.state, &auth, "delete_path", &input.path);
        approval_gate!(self.state, auth, "delete_path", &input.path);
        let path_str = input.path.clone();
        let result = respond(crate::features::host::files::delete_path(AxumQuery(
            crate::features::host::files::PathQuery {
                path: Some(input.path),
            },
        )))
        .await;
        let trash_id = result_json(&result)
            .and_then(|v| v.get("trash_id"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let undo_id = trash_id.map(|trash_id| {
            super::undo::record_composite(
                "delete_path",
                &path_str,
                &format!("Restore {path_str} from recycle bin"),
                vec![super::undo::UndoStep::RestoreTrashItem { trash_id }],
            )
        });
        Ok(attach_undo(result, undo_id))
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
        for path in &input.paths {
            workspace_guard!(auth, path.as_str());
        }
        audit(
            &self.state,
            &auth,
            "bulk_delete",
            &format!("{} path(s)", input.paths.len()),
        );
        let bulk_detail = format!("{} path(s): {}", input.paths.len(), input.paths.join(", "));
        approval_gate!(self.state, auth, "bulk_delete", &bulk_detail);
        let count = input.paths.len();
        let result = respond(crate::features::host::files::bulk_delete(AxumJson(
            crate::features::host::files::BulkDeleteBody { paths: input.paths },
        )))
        .await;
        let steps: Vec<super::undo::UndoStep> = result_json(&result)
            .and_then(|v| v.get("items"))
            .and_then(|v| v.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        item.get("trash_id").and_then(|v| v.as_str()).map(|id| {
                            super::undo::UndoStep::RestoreTrashItem {
                                trash_id: id.to_string(),
                            }
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let undo_id = if steps.is_empty() {
            None
        } else {
            Some(super::undo::record_composite(
                "bulk_delete",
                &format!("{count} path(s)"),
                &format!("Restore {} item(s) from recycle bin", steps.len()),
                steps,
            ))
        };
        Ok(attach_undo(result, undo_id))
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
        workspace_guard!(auth, &input.path);
        let chmod_detail = format!("{} {}", input.mode, input.path);
        audit(&self.state, &auth, "chmod_path", &chmod_detail);
        approval_gate!(self.state, auth, "chmod_path", &chmod_detail);
        let path_str = input.path.clone();
        #[cfg(unix)]
        let prev_mode = {
            use std::os::unix::fs::PermissionsExt;
            std::fs::metadata(&path_str)
                .ok()
                .map(|m| format!("{:o}", m.permissions().mode() & 0o7777))
        };
        #[cfg(not(unix))]
        let prev_mode: Option<String> = None;
        let result = respond(crate::features::host::files::chmod_path(AxumJson(
            crate::features::host::files::ChmodBody {
                path: input.path,
                mode: input.mode,
            },
        )))
        .await;
        let undo_id = if result_json(&result).is_some() {
            prev_mode.map(|mode| {
                super::undo::record_composite(
                    "chmod_path",
                    &path_str,
                    &format!("Restore mode {mode} on {path_str}"),
                    vec![super::undo::UndoStep::ChmodBack {
                        path: path_str.clone(),
                        mode,
                    }],
                )
            })
        } else {
            None
        };
        Ok(attach_undo(result, undo_id))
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
        workspace_guard!(auth, &input.output);
        for path in &input.paths {
            workspace_guard!(auth, path.as_str());
        }
        audit(&self.state, &auth, "compress_paths", &input.output);
        let compress_detail = format!("{} -> {}", input.paths.join(", "), input.output);
        approval_gate!(self.state, auth, "compress_paths", &compress_detail);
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
        workspace_guard!(auth, &input.path);
        workspace_guard!(auth, &input.dest);
        audit(&self.state, &auth, "extract_archive", &input.dest);
        let extract_detail = format!("{} -> {}", input.path, input.dest);
        approval_gate!(self.state, auth, "extract_archive", &extract_detail);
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
        let compose_detail = format!(
            "stack {} yaml_len={} yaml_sha256={}",
            input.name,
            input.yaml.len(),
            short_hash(&input.yaml)
        );
        approval_gate!(self.state, auth, "compose_up", &compose_detail);
        audit(&self.state, &auth, "compose_up", &input.name);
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
        approval_gate!(self.state, auth, "pull_image", &input.image);
        audit(&self.state, &auth, "pull_image", &input.image);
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
        let env_keys = input
            .env
            .as_deref()
            .map(|env| {
                env.iter()
                    .filter_map(|e| e.split_once('=').map(|(k, _)| k.to_string()))
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_default();
        let env_fingerprint = input
            .env
            .as_deref()
            .map(|env| short_hash(&env.join("\n")))
            .unwrap_or_default();
        let container_detail = format!(
            "{} image={} ports=[{}] volumes=[{}] restart={} env_keys=[{}] env_sha256={}",
            input.name,
            input.image,
            input.ports.as_deref().unwrap_or(&[]).join(","),
            input.volumes.as_deref().unwrap_or(&[]).join(","),
            input.restart.as_deref().unwrap_or(""),
            env_keys,
            env_fingerprint
        );
        approval_gate!(self.state, auth, "create_container", &container_detail);
        audit(&self.state, &auth, "create_container", &input.name);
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
            self.state,
            auth,
            "container_action",
            &format!("{} {}", input.id, input.action)
        );
        audit(
            &self.state,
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
        let detail = format!("{} {}", input.action, input.name);
        audit(&self.state, &auth, "service_action", &detail);
        approval_gate!(self.state, auth, "service_action", &detail);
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
        // Bind every security-relevant pipeline field to the approval, including
        // the arbitrary shell build_command (shown in full).
        let env_keys = input
            .env_vars
            .as_deref()
            .map(|env| {
                env.lines()
                    .filter_map(|l| l.split_once('=').map(|(k, _)| k.trim().to_string()))
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_default();
        let pipeline_detail = format!(
            "{} repo={} branch={} target={} compose={} dockerfile={} domain={} port={} build_command={} env_keys=[{}] env_sha256={}",
            input.name,
            input.repo_url,
            input.branch.as_deref().unwrap_or("main"),
            input.target_type.as_deref().unwrap_or("compose"),
            input.compose_file.as_deref().unwrap_or("compose.yaml"),
            input.dockerfile.as_deref().unwrap_or("Dockerfile"),
            input.domain.as_deref().unwrap_or("(none)"),
            input.app_port.map(|p| p.to_string()).unwrap_or_default(),
            input.build_command.as_deref().unwrap_or("(none)"),
            env_keys,
            input
                .env_vars
                .as_deref()
                .map(short_hash)
                .unwrap_or_default()
        );
        approval_gate!(self.state, auth, "create_deploy_pipeline", &pipeline_detail);
        audit(&self.state, &auth, "create_deploy_pipeline", &input.name);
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
        approval_gate!(self.state, auth, "trigger_deploy", &input.id);
        audit(&self.state, &auth, "trigger_deploy", &input.id);
        Ok(respond(crate::features::deploys::pipelines::trigger_deploy(
            axum::Extension(self.state.live_builds.clone()),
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
        audit(&self.state, &auth, "delete_deploy_pipeline", &input.id);
        approval_gate!(self.state, auth, "delete_deploy_pipeline", &input.id);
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
        let cron_detail = format!(
            "{} every {}m: {}",
            input.name, input.interval_mins, input.command
        );
        audit(&self.state, &auth, "create_cron_job", &cron_detail);
        approval_gate!(self.state, auth, "create_cron_job", &cron_detail);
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
        audit(&self.state, &auth, "run_cron_job", &input.id);
        approval_gate!(self.state, auth, "run_cron_job", &input.id);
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
        audit(&self.state, &auth, "delete_cron_job", &input.id);
        approval_gate!(self.state, auth, "delete_cron_job", &input.id);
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
        let backup_detail = format!(
            "target={} label={}",
            input.target.as_deref().unwrap_or("config"),
            input.label.as_deref().unwrap_or("(default)")
        );
        audit(&self.state, &auth, "create_backup", &backup_detail);
        approval_gate!(self.state, auth, "create_backup", &backup_detail);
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
        description = "Restore a `.sql.gz` database backup archive (created by create_backup with target `db:<container_id>:<db_name>`) into a running SQL database container. Snapshots the current database first.",
        annotations(destructive_hint = true)
    )]
    async fn restore_db_backup(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<RestoreDbBackupInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard_tool!(ctx, "deploy", "restore_db_backup");
        approval_gate!(
            self.state,
            auth,
            "restore_db_backup",
            &format!(
                "{} -> {}/{}",
                input.backup_name, input.container_id, input.database
            )
        );
        audit(
            &self.state,
            &auth,
            "restore_db_backup",
            &format!("{} -> {}", input.backup_name, input.database),
        );
        let container_id = input.container_id.clone();
        let database = input.database.clone();
        let result = respond(crate::features::backups::local::restore_db_backup_handler(
            AxumPath(input.backup_name),
            AxumJson(crate::features::backups::local::RestoreDbBackupBody {
                container_id: input.container_id,
                database: input.database,
            }),
        ))
        .await;
        let pre_snapshot = result_json(&result)
            .and_then(|v| v.get("pre_restore_snapshot"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let undo_id = pre_snapshot.map(|backup_name| {
            super::undo::record_composite(
                "restore_db_backup",
                &format!("{container_id}/{database}"),
                &format!("Restore {database} to its pre-restore snapshot {backup_name}"),
                vec![super::undo::UndoStep::RestoreDatabaseBackup {
                    container_id,
                    database,
                    backup_name,
                }],
            )
        });
        Ok(attach_undo(result, undo_id))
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
        audit(&self.state, &auth, "delete_backup", &name);
        approval_gate!(self.state, auth, "delete_backup", &name);
        Ok(
            respond(crate::features::backups::local::delete_backup(AxumPath(
                name,
            )))
            .await,
        )
    }

    #[tool(
        description = "List scheduled daily/weekly backup policies.",
        annotations(read_only_hint = true)
    )]
    async fn list_backup_policies(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        guard!(ctx, "read");
        Ok(CallToolResult::structured(serde_json::json!(
            crate::features::backups::policies::list_policies_data()
        )))
    }

    #[tool(
        description = "Create a scheduled daily or weekly backup policy (supports `config`, `compose`, absolute paths, or `db:<container_id>:<db_name>`).",
        annotations(destructive_hint = true)
    )]
    async fn create_backup_policy(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<BackupPolicyCreateInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard_tool!(ctx, "deploy", "create_backup_policy");
        let policy_detail = format!(
            "{} target={} interval={} retention={} destination={}",
            input.name,
            input.target,
            input.interval.as_deref().unwrap_or("daily"),
            input.retention.unwrap_or(7),
            input.destination.as_deref().unwrap_or("(local)")
        );
        audit(&self.state, &auth, "create_backup_policy", &policy_detail);
        approval_gate!(self.state, auth, "create_backup_policy", &policy_detail);
        match crate::features::backups::policies::create_policy_data(
            crate::features::backups::policies::PolicyBody {
                name: input.name,
                target: input.target,
                label: input.label,
                interval: input.interval,
                retention: input.retention,
                destination: input.destination,
                enabled: input.enabled,
            },
        ) {
            Ok(policy) => Ok(CallToolResult::structured(serde_json::json!(policy))),
            Err((_, msg)) => Ok(tool_error(msg)),
        }
    }

    #[tool(
        description = "Delete a scheduled backup policy by ID.",
        annotations(destructive_hint = true)
    )]
    async fn delete_backup_policy(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard_tool!(ctx, "deploy", "delete_backup_policy");
        approval_gate!(self.state, auth, "delete_backup_policy", &input.id);
        audit(&self.state, &auth, "delete_backup_policy", &input.id);
        match crate::features::backups::policies::delete_policy_data(&input.id) {
            Ok(()) => Ok(CallToolResult::structured(
                serde_json::json!({ "status": "deleted", "id": input.id }),
            )),
            Err(e) => Ok(tool_error(e)),
        }
    }

    #[tool(
        description = "One-shot full-stack app launch: inspect repo, optionally provision loopback Postgres/MySQL/MariaDB/Redis/MongoDB (injecting connection URL into write-only 0600 .env), build & deploy pipeline, publish to domain, request Let's Encrypt SSL (graceful DNS check), schedule daily backups, and record a single composite undo snapshot. Pass dry_run=true to preview the plan first.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn launch_app(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<super::launch::LaunchAppInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard_tool!(ctx, "deploy", "launch_app");
        let is_dry = input.dry_run.unwrap_or(false);
        if !is_dry {
            let summary = super::launch::approval_summary(&input);
            approval_gate!(self.state, auth, "launch_app", &summary);
            audit(&self.state, &auth, "launch_app", &summary);
        }
        match super::launch::execute_launch(&self.state, input).await {
            Ok(receipt) => Ok(CallToolResult::structured(receipt)),
            Err(e) => Ok(tool_error(e)),
        }
    }

    // ----- GitHub integration ---------------------------------------------

    #[tool(
        description = "Connected GitHub account status (never exposes access token).",
        annotations(read_only_hint = true)
    )]
    async fn github_status(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let _auth = guard_tool!(ctx, "read", "github_status");
        Ok(super::tools_integrations::github_status_result())
    }

    #[tool(
        description = "List private and public repositories accessible to the connected GitHub account.",
        annotations(read_only_hint = true)
    )]
    async fn github_list_repos(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<super::tools_integrations::GhListReposInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let _auth = guard_tool!(ctx, "read", "github_list_repos");
        Ok(super::tools_integrations::github_list_repos_result(input).await)
    }

    #[tool(
        description = "List branch names for a connected GitHub repository (`owner/repo`).",
        annotations(read_only_hint = true)
    )]
    async fn github_list_branches(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<super::tools_integrations::GhRepoInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let _auth = guard_tool!(ctx, "read", "github_list_branches");
        Ok(super::tools_integrations::github_list_branches_result(input).await)
    }

    #[tool(
        description = "List pull requests for a connected GitHub repository.",
        annotations(read_only_hint = true)
    )]
    async fn github_list_prs(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<super::tools_integrations::GhRepoInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let _auth = guard_tool!(ctx, "read", "github_list_prs");
        Ok(super::tools_integrations::github_list_prs_result(input).await)
    }

    #[tool(
        description = "List webhooks configured on a connected GitHub repository.",
        annotations(read_only_hint = true)
    )]
    async fn github_list_webhooks(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<super::tools_integrations::GhRepoInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let _auth = guard_tool!(ctx, "read", "github_list_webhooks");
        Ok(super::tools_integrations::github_list_webhooks_result(input).await)
    }

    #[tool(
        description = "Idempotently register a push/PR HMAC webhook on a GitHub repository.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn github_create_webhook(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<super::tools_integrations::GhCreateWebhookInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard_tool!(ctx, "deploy", "github_create_webhook");
        let detail = format!(
            "{} -> {} events=[{}] secret_sha256={}",
            input.repo,
            input.callback_url,
            input.events.join(","),
            short_hash(&input.secret)
        );
        approval_gate!(self.state, auth, "github_create_webhook", &detail);
        audit(&self.state, &auth, "github_create_webhook", &detail);
        Ok(super::tools_integrations::github_create_webhook_result(input).await)
    }

    #[tool(
        description = "Delete a webhook by ID on a GitHub repository.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn github_delete_webhook(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<super::tools_integrations::GhDeleteWebhookInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard_tool!(ctx, "deploy", "github_delete_webhook");
        let detail = format!("{}#{}", input.repo, input.hook_id);
        approval_gate!(self.state, auth, "github_delete_webhook", &detail);
        audit(&self.state, &auth, "github_delete_webhook", &detail);
        Ok(super::tools_integrations::github_delete_webhook_result(input).await)
    }

    #[tool(
        description = "Create a new repository on the connected GitHub account.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn github_create_repo(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<super::tools_integrations::GhCreateRepoInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard_tool!(ctx, "deploy", "github_create_repo");
        approval_gate!(self.state, auth, "github_create_repo", &input.name);
        audit(&self.state, &auth, "github_create_repo", &input.name);
        Ok(super::tools_integrations::github_create_repo_result(input).await)
    }

    // ----- Cloudflare DNS / SSL / Cache controls --------------------------

    #[tool(
        description = "Connected Cloudflare zone status, nameservers, SSL mode, and DNS record count.",
        annotations(read_only_hint = true)
    )]
    async fn cf_zone_status(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let _auth = guard_tool!(ctx, "read", "cf_zone_status");
        Ok(super::tools_integrations::cf_zone_status_result().await)
    }

    #[tool(
        description = "List DNS records in the connected Cloudflare zone.",
        annotations(read_only_hint = true)
    )]
    async fn cf_list_dns_records(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let _auth = guard_tool!(ctx, "read", "cf_list_dns_records");
        Ok(super::tools_integrations::cf_list_dns_result().await)
    }

    #[tool(
        description = "Idempotently create or update a DNS record in the connected Cloudflare zone.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn cf_upsert_dns_record(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<super::tools_integrations::CfUpsertDnsInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard_tool!(ctx, "deploy", "cf_upsert_dns_record");
        let detail = format!(
            "{} {} -> {} proxied={} ttl={}",
            input.rtype,
            input.name,
            input.content,
            input.proxied.unwrap_or(false),
            input.ttl.unwrap_or(1)
        );
        approval_gate!(self.state, auth, "cf_upsert_dns_record", &detail);
        audit(&self.state, &auth, "cf_upsert_dns_record", &detail);
        Ok(super::tools_integrations::cf_upsert_dns_result(input).await)
    }

    #[tool(
        description = "Delete a DNS record by ID from the connected Cloudflare zone.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn cf_delete_dns_record(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard_tool!(ctx, "deploy", "cf_delete_dns_record");
        approval_gate!(self.state, auth, "cf_delete_dns_record", &input.id);
        audit(&self.state, &auth, "cf_delete_dns_record", &input.id);
        Ok(super::tools_integrations::cf_delete_dns_result(&input.id).await)
    }

    #[tool(
        description = "Set Cloudflare zone SSL/TLS mode (`off`, `flexible`, `full`, or `strict`).",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn cf_set_ssl_mode(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<super::tools_integrations::CfSslModeInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard_tool!(ctx, "deploy", "cf_set_ssl_mode");
        approval_gate!(self.state, auth, "cf_set_ssl_mode", &input.mode);
        audit(&self.state, &auth, "cf_set_ssl_mode", &input.mode);
        Ok(super::tools_integrations::cf_set_ssl_mode_result(input).await)
    }

    #[tool(
        description = "Purge cache on the connected Cloudflare zone (all files when `files` is omitted).",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn cf_purge_cache(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<super::tools_integrations::CfPurgeCacheInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard_tool!(ctx, "deploy", "cf_purge_cache");
        approval_gate!(self.state, auth, "cf_purge_cache", "zone cache");
        audit(&self.state, &auth, "cf_purge_cache", "zone cache");
        Ok(super::tools_integrations::cf_purge_cache_result(input).await)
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
        audit(&self.state, &auth, "refresh_package_index", "");
        approval_gate!(self.state, auth, "refresh_package_index", "apt-get update");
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
        let route_detail = format!(
            "{} -> {} protect={} allow_email={}",
            input.subdomain,
            input.service,
            input.protect_access.unwrap_or(false),
            input.allow_email.as_deref().unwrap_or("")
        );
        audit(&self.state, &auth, "publish_tunnel_route", &route_detail);
        approval_gate!(self.state, auth, "publish_tunnel_route", &route_detail);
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
        audit(&self.state, &auth, "delete_tunnel_route", &input.hostname);
        approval_gate!(self.state, auth, "delete_tunnel_route", &input.hostname);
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
        approval_gate!(self.state, auth, "delete_stack", &input.id);
        audit(&self.state, &auth, "delete_stack", &input.id);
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
        audit(&self.state, &auth, "prune_images", "");
        approval_gate!(
            self.state,
            auth,
            "prune_images",
            "prune unused Docker images"
        );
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
        audit(&self.state, &auth, "delete_image", &input.id);
        approval_gate!(self.state, auth, "delete_image", &input.id);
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
        audit(&self.state, &auth, "delete_volume", &input.id);
        approval_gate!(self.state, auth, "delete_volume", &input.id);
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
        audit(&self.state, &auth, "delete_network", &input.id);
        approval_gate!(self.state, auth, "delete_network", &input.id);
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
        let tunnel_detail = format!(
            "zone={} zone_id={} account={} tunnel={} token_sha256={}",
            input.zone_name,
            input.zone_id,
            input.account_id,
            input.tunnel_id,
            short_hash(&input.api_token)
        );
        audit(&self.state, &auth, "save_tunnel_config", &tunnel_detail);
        approval_gate!(self.state, auth, "save_tunnel_config", &tunnel_detail);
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
        let auth = guard!(ctx, "deploy");
        audit(&self.state, &auth, "test_tunnel", "cloudflare tunnel probe");
        Ok(respond(crate::features::edge::tunnel::test_connection()).await)
    }

    // ----- exec ------------------------------------------------------------

    #[tool(
        description = "Run a shell command on the managed host. Bounded by a timeout, output cap and a global concurrency limit; the working directory must be an absolute, traversal-free path. Catastrophic commands (root/system deletion, disk formatting/raw writes, fork bombs, host power changes, recursive root permission clobbering) are refused by a hard deny-list regardless of approval.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn run_command(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<RunCommandInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "exec");
        approval_gate!(self.state, auth, "run_command", &input.command);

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
                workspace_root: auth.workspace_root.as_deref(),
            },
        )
        .await;

        match outcome {
            Ok(outcome) => {
                audit(
                    &self.state,
                    &auth,
                    "run_command",
                    &truncate(&input.command, 160),
                );
                let failed = outcome.timed_out || outcome.exit_code != Some(0);
                let value = serde_json::to_value(&outcome).unwrap_or(serde_json::Value::Null);
                let mut result = CallToolResult::structured(value);
                if failed {
                    result.is_error = Some(true);
                }
                Ok(result)
            }
            Err(e) => {
                if e.contains("safety deny-list") || e.contains("workspace root") {
                    crate::features::observability::activity::record(
                        "mcp.denied",
                        &format!(
                            "[{}] run_command blocked: {}",
                            auth.token_name,
                            truncate(&e, 160)
                        ),
                        "err",
                    );
                }
                Ok(tool_error(e))
            }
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
            self.state,
            auth,
            "signal_process",
            &format!("pid {} sig={:?}", input.pid, input.signal)
        );
        audit(
            &self.state,
            &auth,
            "signal_process",
            &format!("pid {}", input.pid),
        );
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
        approval_gate!(self.state, auth, "system_power", &input.action);
        audit(&self.state, &auth, "system_power", &input.action);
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
        let detail = format!(
            "mode={:?} cf={:?} public_url={}",
            mode,
            input.cloudflare_enabled,
            input.public_url.as_deref().unwrap_or("(unchanged)")
        );
        approval_gate!(self.state, auth, "set_exposure_mode", &detail);
        audit(&self.state, &auth, "set_exposure_mode", &detail);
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
        approval_gate!(self.state, auth, "publish_app", &detail);
        audit(&self.state, &auth, "publish_app", &detail);
        // Snapshot an existing Nginx vhost before republishing so a bad
        // upstream/domain change is reversible with undo_change. Returns None
        // for a brand-new site (removal is already covered by site undo steps).
        let site_slug = crate::features::sites::vhosts::slugify(&input.name);
        let target_label = input.host.clone().unwrap_or_else(|| input.name.clone());
        let nginx_snapshot = crate::features::sites::vhosts::snapshot_site_config(&site_slug);
        let auth_state = self.state.auth.clone();
        let result = respond(crate::features::edge::publish::publish_app(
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
        .await;
        // Attach a reversible step only when the publish actually succeeded.
        if let Some(body) = result_json(&result) {
            let mut steps: Vec<super::undo::UndoStep> = Vec::new();
            if body.get("proxy").and_then(|v| v.as_str()) == Some("caddy") {
                steps.push(super::undo::UndoStep::RemoveCaddySite {
                    name: site_slug.clone(),
                });
            } else if let Some(snapshot) = nginx_snapshot {
                steps.push(super::undo::UndoStep::RestoreNginxConfig {
                    site_name: site_slug.clone(),
                    snapshot: Some(snapshot),
                });
            }
            if !steps.is_empty() {
                let undo_id = super::undo::record_composite(
                    "publish_app",
                    &target_label,
                    "Undo publish_app proxy change",
                    steps,
                );
                return Ok(attach_undo(result, Some(undo_id)));
            }
        }
        Ok(result)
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
        approval_gate!(self.state, auth, "rollback_deploy", &input.id);
        audit(&self.state, &auth, "rollback_deploy", &input.id);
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
        let detail = format!(
            "zone={} zone_id={} account={} tunnel_id={} tunnel_name={} expose_panel={} allow_email={} token_sha256={}",
            input.zone_name,
            input.zone_id,
            input.account_id,
            input.tunnel_id.as_deref().unwrap_or(""),
            input.tunnel_name.as_deref().unwrap_or(""),
            input.expose_panel.unwrap_or(false),
            input.allow_email.as_deref().unwrap_or(""),
            short_hash(&input.api_token)
        );
        approval_gate!(self.state, auth, "tunnel_bootstrap", &detail);
        audit(&self.state, &auth, "tunnel_bootstrap", &detail);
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
        audit(&self.state, &auth, "list_db_users", &input.id);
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
            "{} user={} priv={:?} database={} host={}",
            input.id,
            input.username,
            input.privilege,
            input.database.as_deref().unwrap_or("*"),
            input.host.as_deref().unwrap_or("%")
        );
        approval_gate!(self.state, auth, "create_db_user", &detail);
        audit(&self.state, &auth, "create_db_user", &detail);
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
        approval_gate!(self.state, auth, "drop_db_user", &detail);
        audit(&self.state, &auth, "drop_db_user", &detail);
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
        audit(&self.state, &auth, "get_db_stats", &input.id);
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
        audit(&self.state, &auth, "list_db_processes", &input.id);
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
        approval_gate!(self.state, auth, "kill_db_query", &detail);
        audit(&self.state, &auth, "kill_db_query", &detail);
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
        audit(&self.state, &auth, "get_security_audit", "host");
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
        audit(&self.state, &auth, "get_waf_hits", "nginx");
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
        approval_gate!(self.state, auth, "ban_ip", &detail);
        audit(&self.state, &auth, "ban_ip", &detail);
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
        approval_gate!(self.state, auth, "unban_ip", &input.id);
        audit(&self.state, &auth, "unban_ip", &input.id);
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
        audit(&self.state, &auth, "list_tamper_watches", "all");
        Ok(respond(crate::features::security::tamper::list_watches()).await)
    }

    #[tool(description = "List uptime monitors, latency, and uptime percentages.")]
    async fn list_monitors(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "read");
        audit(&self.state, &auth, "list_monitors", "all");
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
        audit(&self.state, &auth, "get_site_analytics", &input.id);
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
        approval_gate!(self.state, auth, "export_migration_bundle", "host");
        audit(&self.state, &auth, "export_migration_bundle", "host");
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
        audit(&self.state, &auth, "host_triage", "host");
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
            "live_sessions": self.state.sessions.list_sessions(),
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
        workspace_guard!(auth, &input.path);
        audit(&self.state, &auth, "patch_file", &input.path);
        let patch_detail = format!(
            "{} target={} sha256={} replacement={} sha256={} replace_all={}",
            input.path,
            input.target.len(),
            short_hash(&input.target),
            input.replacement.len(),
            short_hash(&input.replacement),
            input.replace_all.unwrap_or(false)
        );
        approval_gate!(self.state, auth, "patch_file", &patch_detail);
        let path = std::path::PathBuf::from(input.path.trim());
        if !crate::features::host::files::is_safe_path(&path)
            || crate::features::host::files::is_protected_canonical(&path)
            || crate::features::host::files::is_read_protected(&path)
        {
            return Ok(tool_error("unsafe or protected file path"));
        }
        if std::fs::metadata(&path)
            .map(|m| m.len() > 2 * 1024 * 1024)
            .unwrap_or(true)
        {
            return Ok(tool_error(
                "file is missing or exceeds the 2 MiB patch limit",
            ));
        }
        if input.target.is_empty() || input.target.len() > 512 * 1024 {
            return Ok(tool_error("target string must be 1 byte..512 KiB"));
        }
        if input.replacement.len() > 2 * 1024 * 1024 {
            return Ok(tool_error("replacement exceeds the 2 MiB limit"));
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
        // Approval binds the FULL command, not a 160-char prefix.
        let detail = input.command.clone();
        approval_gate!(self.state, auth, "start_job", &detail);
        audit(
            &self.state,
            &auth,
            "start_job",
            &truncate(&input.command, 160),
        );
        let cwd = input.cwd.unwrap_or_else(|| self.state.workspace.clone());
        if let Some(root) = auth.workspace_root.as_deref() {
            if let Err(e) = exec::cwd_within_workspace(root, &cwd) {
                return Ok(tool_error(e));
            }
        }
        match self.state.jobs.start_job(input.command, cwd) {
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
        audit(&self.state, &auth, "list_jobs", "all");
        Ok(CallToolResult::structured(serde_json::json!(self
            .state
            .jobs
            .list_jobs())))
    }

    #[tool(description = "Fetch status, exit code, and trailing logs of an async background job.")]
    async fn tail_job_logs(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "read");
        audit(&self.state, &auth, "tail_job_logs", &input.id);
        match self.state.jobs.get_job(&input.id) {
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
        approval_gate!(self.state, auth, "kill_job", &input.id);
        audit(&self.state, &auth, "kill_job", &input.id);
        Ok(CallToolResult::structured(serde_json::json!({
            "killed": self.state.jobs.kill_job(&input.id),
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
        // Approval binds every command, not just the step count.
        let summary = format!(
            "{} step(s) cwd={}: {}",
            input.commands.len(),
            input.cwd.as_deref().unwrap_or(&self.state.workspace),
            input.commands.join(" ; ")
        );
        approval_gate!(self.state, auth, "batch_exec", &summary);
        audit(&self.state, &auth, "batch_exec", &truncate(&summary, 300));
        let cwd = input.cwd.unwrap_or_else(|| self.state.workspace.clone());
        let stop_on_error = input.stop_on_error.unwrap_or(true);
        let mut results = Vec::new();
        for cmd in input.commands.into_iter().take(15) {
            // Share the global exec concurrency gate with run_command.
            let _permit = match self.state.gate.acquire().await {
                Ok(permit) => permit,
                Err(_) => {
                    results.push(serde_json::json!({
                        "command": cmd,
                        "error": "exec queue unavailable (semaphore closed)"
                    }));
                    break;
                }
            };
            let req = exec::ExecRequest {
                command: &cmd,
                cwd: &cwd,
                timeout: Some(Duration::from_secs(60)),
                env: None,
                workspace_root: auth.workspace_root.as_deref(),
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
        audit(&self.state, &auth, "get_runbook", "read");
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
        if input.note.is_empty() || input.note.len() > 16 * 1024 {
            return Ok(tool_error("runbook note must be 1 byte..16 KiB"));
        }
        approval_gate!(self.state, auth, "append_runbook_note", &input.note);
        audit(&self.state, &auth, "append_runbook_note", &input.note);
        match super::runbook::append_note(&input.note) {
            Ok(_) => Ok(CallToolResult::structured(
                serde_json::json!({ "status": "appended" }),
            )),
            Err(e) => Ok(tool_error(e)),
        }
    }

    #[tool(
        description = "List recent reversible undo snapshots captured before agent file edits or composite launches."
    )]
    async fn list_undo_snapshots(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "read");
        audit(&self.state, &auth, "list_undo_snapshots", "all");
        let items: Vec<serde_json::Value> = super::undo::list_undo()
            .into_iter()
            .rev()
            .map(|u| {
                serde_json::json!({
                    "id": u.id,
                    "kind": u.kind,
                    "tool": u.tool,
                    "target_path": u.target_path,
                    "summary": u.summary,
                    "created_epoch": u.created_epoch,
                    "prev_bytes_len": u.prev_bytes_len,
                    "steps_count": u.steps.len(),
                })
            })
            .collect();
        Ok(CallToolResult::structured(serde_json::json!(items)))
    }

    #[tool(
        description = "Restore a file or roll back a composite launch_app deployment from an undo snapshot ID.",
        annotations(destructive_hint = true)
    )]
    async fn undo_change(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(input): Parameters<IdInput>,
    ) -> Result<CallToolResult, ErrorData> {
        let auth = guard!(ctx, "deploy");
        approval_gate!(self.state, auth, "undo_change", &input.id);
        audit(&self.state, &auth, "undo_change", &input.id);
        match super::undo::restore_snapshot_async(&input.id).await {
            Ok((path, actions)) => Ok(CallToolResult::structured(
                serde_json::json!({ "status": "restored", "target": path, "actions": actions }),
            )),
            Err(e) => Ok(tool_error(e)),
        }
    }
}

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

    #[prompt(
        name = "golden_path",
        description = "The exact Carbon golden-path recipe: deploy a repo with Postgres + TLS + daily backups, prove backup/restore, then roll back with undo_change. Use this to validate a host end to end."
    )]
    async fn golden_path(
        &self,
        Parameters(args): Parameters<GoldenPathArgs>,
    ) -> Vec<PromptMessage> {
        let repo = args
            .repo_url
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "<git repository URL>".to_string());
        let domain = args
            .domain
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "<domain or <ip-dashed>.sslip.io>".to_string());
        let text = format!(
            "Run the Carbon golden path on this host, step by step. The goal is a \
             proven deploy -> protect -> recover -> undo cycle. Do not skip verification.\n\
             \n\
             1. CONNECT/CONTEXT\n\
             - Call `whoami` to confirm scopes and approval policy. If a call returns an \
             approval requirement, wait for the operator's decision; never try to bypass it.\n\
             \n\
             2. DEPLOY (one call)\n\
             - Call `launch_app` with:\n\
             \x20  repo_url={repo}\n\
             \x20  branch=\"main\", name=\"golden-demo\", domain=\"{domain}\",\n\
             \x20  database=\"postgres\", ssl=true, ssl_challenge=\"http-01\",\n\
             \x20  daily_backup=true, backup_retention=3, mode=\"direct\",\n\
             \x20  auto_dns=false, auto_webhook=false, dry_run=false.\n\
             - Record `pipeline_id`, `undo_id`, the database container name, and `ssl_status`. \
             If `ssl_status` is `pending`, read the warning and fix DNS/port 80 before continuing.\n\
             \n\
             3. VERIFY THE RUNNING APP + DATABASE\n\
             - `list_containers` and `container_logs`; confirm the app container is running.\n\
             - `list_ports`; confirm the app/nginx ports.\n\
             - Smoke-test over nginx (HTTPS when active): `run_command` with curl to the domain.\n\
             - Confirm the DB container is on the shared `carbon-apps` network and accepts \
             connections; write a small seed row.\n\
             \n\
             4. PROVE BACKUP -> MUTATE -> RESTORE\n\
             - `create_backup` for the launched Postgres database (target `db:<container>:<db>`).\n\
             - Mutate the data (insert/update a row) and confirm the change.\n\
             - `restore_db_backup` from the backup created above; Carbon snapshots the current DB \
             first (note `pre_restore_snapshot`). Verify the data matches the pre-mutation state.\n\
             \n\
             5. PROVE UNDO\n\
             - Call `undo_change` with the launch `undo_id`.\n\
             - Verify via `list_containers`, `list_volumes`, `list_sites`/`list_deploy_pipelines`, \
             and `list_backup_policies` that the app + DB containers, DB volume, nginx site, \
             pipeline and backup policy are gone and the site no longer answers.\n\
             \n\
             6. REPORT\n\
             - Summarize each step with the exact tool result evidence, the backup name, the \
             restore snapshot, and the undo actions list. If any step fails, stop, capture \
             `container_logs`/`get_journal` evidence, and report the minimal reversible fix \
             rather than forcing destructive commands.\n\
             \n\
             Safety: stay inside the token's workspace and scopes; the deny-list and approval \
             gates exist to protect a host that may already run live apps. If ports 80/443 are \
             owned by another proxy (e.g. Caddy), report it and use tunnel/free-port mode instead \
             of overwriting it.",
            repo = repo,
            domain = domain,
        );
        vec![PromptMessage::new_text(Role::User, text)]
    }
}

/// Await a domain handler and return its JSON body (used by MCP resources).
pub(super) async fn json_body<R, F>(handler: F) -> Result<serde_json::Value, String>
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

pub(super) fn truncate(s: &str, max: usize) -> String {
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

const SERVER_INSTRUCTIONS: &str = "Carbon Panel is an AI-native control plane for an Ubuntu Linux VPS. Prefer `launch_app` (with `dry_run=true` first if unsure) to deploy a git repo with a database, SSL, and daily backups in one guarded step. Call `list_toolsets` to see your active preset and toolset limits; only tools allowed by both your token's scopes and preset are listed. Privileged actions wait for in-turn operator approval when required, and `undo_change` rolls back file edits or entire `launch_app` runs. All mutating calls are audited.";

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
            .filter(|tool| {
                let name = tool.name.as_ref();
                if !super::toolsets::full_surface_enabled()
                    && !super::toolsets::is_minimal_surface_tool(name)
                {
                    return false;
                }
                let scope_ok = match required_scope(name) {
                    None => true,
                    Some(scope) => auth.as_ref().is_some_and(|a| a.has_scope(scope)),
                };
                scope_ok
                    && auth
                        .as_ref()
                        .is_some_and(|a| super::toolsets::tool_allowed_for_auth(name, a))
            })
            .collect();
        Ok(ListToolsResult::with_all_items(tools))
    }

    /// Enforce active preset/toolset membership for *every* tool invocation
    /// (defense-in-depth alongside `list_tools` filtering).
    async fn call_tool(
        &self,
        request: rmcp::model::CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<rmcp::model::CallToolResponse, ErrorData> {
        let auth = McpAuth::from_context(&context);
        let name = request.name.as_ref();
        if !super::toolsets::full_surface_enabled()
            && !super::toolsets::is_minimal_surface_tool(name)
        {
            if let Some(ref a) = auth {
                crate::features::observability::activity::record(
                    "mcp.denied",
                    &format!("[{}] {name} blocked by minimal surface mode", a.token_name),
                    "err",
                );
            }
            return Ok(tool_error(format!(
                "tool '{name}' is disabled in minimal-surface mode (set CARBON_MCP_FULL_SURFACE=1 to enable extended tools)"
            ))
            .into());
        }
        if let Some(ref a) = auth {
            if !super::toolsets::tool_allowed_for_auth(name, a) {
                crate::features::observability::activity::record(
                    "mcp.denied",
                    &format!("[{}] {name} not in active toolset/preset", a.token_name),
                    "err",
                );
                return Ok(tool_error(format!(
                    "tool '{name}' is not enabled in this token's active toolset/preset profile (call list_toolsets to inspect)"
                ))
                .into());
            }
            if let Some(scope) = required_scope(name) {
                if !a.has_scope(scope) {
                    crate::features::observability::activity::record(
                        "mcp.denied",
                        &format!("[{}] {name} missing scope '{scope}'", a.token_name),
                        "err",
                    );
                    return Ok(tool_error(format!(
                        "permission denied: token '{}' requires the '{scope}' scope (granted: {})",
                        a.token_name,
                        if a.scopes.is_empty() {
                            "none".to_string()
                        } else {
                            a.scopes.join(", ")
                        }
                    ))
                    .into());
                }
            }
        }
        let tcc = rmcp::handler::server::tool::ToolCallContext::new(self, request, context);
        self.tool_router.call(tcc).await
    }

    async fn list_prompts(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, ErrorData> {
        reject_cursor(request.as_ref())?;
        let auth = McpAuth::from_context(&context).filter(|a| a.has_scope("read"));
        let prompts = match auth {
            Some(a) => self
                .prompt_router
                .list_all()
                .into_iter()
                .filter(|p| super::tools_resources::prompt_allowed_for_auth(p.name.as_ref(), &a))
                .collect(),
            None => Vec::new(),
        };
        Ok(ListPromptsResult::with_all_items(prompts))
    }

    async fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, ErrorData> {
        let auth = McpAuth::from_context(&context)
            .filter(|a| a.has_scope("read"))
            .ok_or_else(|| {
                ErrorData::invalid_request(
                    "permission denied: prompts require the 'read' scope",
                    None,
                )
            })?;
        if !super::tools_resources::prompt_allowed_for_auth(request.name.as_str(), &auth) {
            return Err(ErrorData::invalid_request(
                format!(
                    "permission denied: prompt '{}' is outside this token's active preset/toolset profile",
                    request.name
                ),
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
        let auth = McpAuth::from_context(&context).filter(|a| a.has_scope("read"));
        let resources = match auth {
            Some(a) => resource_catalog()
                .into_iter()
                .filter(|r| super::tools_resources::resource_allowed_for_auth(r.uri.as_str(), &a))
                .collect(),
            None => Vec::new(),
        };
        Ok(ListResourcesResult::with_all_items(resources))
    }

    async fn list_resource_templates(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, ErrorData> {
        reject_cursor(request.as_ref())?;
        let auth = McpAuth::from_context(&context).filter(|a| a.has_scope("read"));
        let templates = match auth {
            Some(a) => resource_templates()
                .into_iter()
                .filter(|t| {
                    super::tools_resources::resource_allowed_for_auth(t.uri_template.as_str(), &a)
                })
                .collect(),
            None => Vec::new(),
        };
        Ok(ListResourceTemplatesResult::with_all_items(templates))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        read_resource(&self.state, request, context).await
    }
}

#[cfg(test)]
mod tests {
    use super::super::tools_support::required_scope;

    #[test]
    fn required_scope_enforces_least_privilege() {
        assert_eq!(required_scope("whoami"), None);
        assert_eq!(required_scope("list_toolsets"), None);
        assert_eq!(required_scope("list_containers"), Some("read"));
        assert_eq!(required_scope("list_backup_policies"), Some("read"));
        assert_eq!(required_scope("read_file"), Some("files"));
        assert_eq!(required_scope("write_file"), Some("files"));
        assert_eq!(required_scope("delete_path"), Some("files"));
        assert_eq!(required_scope("trigger_deploy"), Some("deploy"));
        assert_eq!(required_scope("launch_app"), Some("deploy"));
        assert_eq!(required_scope("create_backup_policy"), Some("deploy"));
        assert_eq!(required_scope("delete_backup_policy"), Some("deploy"));
        assert_eq!(required_scope("create_database"), Some("deploy"));
        assert_eq!(required_scope("delete_backup"), Some("deploy"));
        assert_eq!(required_scope("run_command"), Some("exec"));
        assert_eq!(required_scope("start_job"), Some("exec"));
        assert_eq!(required_scope("system_power"), Some("admin"));
        assert_eq!(required_scope("signal_process"), Some("admin"));
        assert_eq!(required_scope("apply_firewall_rule"), Some("admin"));
        // Mutating tools whose handlers guard higher than "read" must not be
        // advertised with the default read scope (security audit §1.2).
        assert_eq!(required_scope("set_exposure_mode"), Some("admin"));
        assert_eq!(required_scope("tunnel_bootstrap"), Some("admin"));
        assert_eq!(required_scope("publish_app"), Some("deploy"));
        assert_eq!(required_scope("rollback_deploy"), Some("deploy"));
    }

    #[test]
    fn every_registered_tool_has_toolset() {
        let router = super::CarbonMcp::tool_router();
        let all = router.list_all();
        let mut missing = Vec::new();
        for t in &all {
            if super::super::toolsets::tool_toolset(t.name.as_ref()).is_none() {
                missing.push(t.name.to_string());
            }
        }
        assert!(
            missing.is_empty(),
            "tools missing from toolsets.rs: {missing:?}"
        );
        let names: Vec<String> = all.iter().map(|t| t.name.to_string()).collect();
        let launch_count = super::super::toolsets::count_exposed(&names, Some("launchpad"), &[]);
        assert!(
            launch_count < names.len() / 2,
            "launchpad preset ({launch_count}) should be much smaller than full catalog ({})",
            names.len()
        );
    }
}
