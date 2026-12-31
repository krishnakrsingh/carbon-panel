//! Domain toolsets and compact presets for scoped MCP tool exposure.
//!
//! Loading 100+ tool JSON schemas into every AI turn burns context tokens and
//! degrades tool selection. Toolsets let each token (and each connection via
//! narrow-only `?preset=` / `?toolsets=` overrides) expose only the tools the
//! agent actually needs — e.g. `launchpad` exposes 20 tools instead of 109.

use serde::Serialize;

use super::McpAuth;

#[derive(Debug, Clone, Serialize)]
pub struct ToolsetInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub tool_count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct PresetInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub recommended_scopes: &'static [&'static str],
    pub toolsets: &'static [&'static str],
    pub tool_count: usize,
}

pub const DEFAULT_PAIR_PRESET: &str = "launchpad";

/// Whether the extended tool catalog beyond the minimal `launchpad` +
/// `observer` surface is enabled on this server. Defaults to `false` so a
/// fresh install exposes only the lean golden-path surface (set
/// `CARBON_MCP_FULL_SURFACE=1` to unlock all 124 tools).
pub fn full_surface_enabled() -> bool {
    parse_full_surface(std::env::var("CARBON_MCP_FULL_SURFACE").ok().as_deref())
}

pub fn parse_full_surface(raw: Option<&str>) -> bool {
    matches!(
        raw.map(str::trim).map(str::to_ascii_lowercase).as_deref(),
        Some("1" | "true" | "yes" | "on")
    )
}

/// True when `tool` belongs to the minimal default surface (`launchpad` or
/// `observer`).
pub fn is_minimal_surface_tool(tool: &str) -> bool {
    LAUNCHPAD_TOOLS.contains(&tool) || OBSERVER_TOOLS.contains(&tool)
}

pub const TOOLSET_IDS: &[&str] = &[
    "core",
    "launch",
    "deploys",
    "databases",
    "sites",
    "backups",
    "containers",
    "files",
    "observability",
    "security",
    "system",
    "tunnels",
    "github",
    "cloudflare",
    "exec",
];

pub const LAUNCHPAD_TOOLS: &[&str] = &[
    "whoami",
    "host_overview",
    "get_server_profile",
    "list_toolsets",
    "detect_repo_stack",
    "launch_app",
    "list_deploy_pipelines",
    "trigger_deploy",
    "rollback_deploy",
    "list_databases",
    "create_database",
    "publish_app",
    "check_dns_propagation",
    "container_logs",
    "list_backups",
    "create_backup",
    "restore_db_backup",
    "list_backup_policies",
    "create_backup_policy",
    "list_undo_snapshots",
    "undo_change",
    "github_list_repos",
    "cf_zone_status",
];

pub const OBSERVER_TOOLS: &[&str] = &[
    "whoami",
    "host_overview",
    "host_capabilities",
    "get_system_info",
    "get_server_profile",
    "list_toolsets",
    "list_containers",
    "container_stats",
    "container_logs",
    "list_services",
    "list_ports",
    "get_journal",
    "list_monitors",
    "list_deploy_pipelines",
    "list_databases",
    "get_security_audit",
    "host_triage",
    "list_activity",
];

pub const PRESET_IDS: &[&str] = &[
    "launchpad",
    "autopilot",
    "observer",
    "deployer",
    "files",
    "operator",
    "full",
];

/// Map every MCP tool name to its canonical domain toolset.
/// Returning `None` is caught by the unit test `every_registered_tool_has_toolset`.
pub fn tool_toolset(tool: &str) -> Option<&'static str> {
    Some(match tool {
        // Core identity, overview, discovery & rollback
        "whoami"
        | "host_overview"
        | "get_server_profile"
        | "list_toolsets"
        | "list_undo_snapshots"
        | "undo_change" => "core",

        // 1-prompt app launch & domain publishing
        "detect_repo_stack" | "launch_app" | "publish_app" | "check_dns_propagation" => "launch",

        // Deploy pipelines
        "list_deploy_pipelines"
        | "create_deploy_pipeline"
        | "trigger_deploy"
        | "rollback_deploy"
        | "delete_deploy_pipeline" => "deploys",

        // Databases
        "list_databases"
        | "list_database_names"
        | "create_database"
        | "drop_database"
        | "list_db_users"
        | "create_db_user"
        | "drop_db_user"
        | "get_db_stats"
        | "list_db_processes"
        | "kill_db_query" => "databases",

        // Nginx sites & analytics
        "publish_stack_site" | "get_site_analytics" => "sites",

        // Backups, policies & migration bundles
        "list_backups"
        | "create_backup"
        | "restore_db_backup"
        | "delete_backup"
        | "list_backup_policies"
        | "create_backup_policy"
        | "delete_backup_policy"
        | "export_migration_bundle" => "backups",

        // Docker containers, stacks, images, volumes, networks
        "list_containers"
        | "inspect_container"
        | "container_stats"
        | "container_logs"
        | "list_images"
        | "list_volumes"
        | "list_networks"
        | "list_stacks"
        | "list_stack_templates"
        | "compose_up"
        | "pull_image"
        | "create_container"
        | "container_action"
        | "set_stack_env"
        | "delete_stack"
        | "prune_images"
        | "delete_image"
        | "delete_volume"
        | "delete_network" => "containers",

        // File manager
        "list_directory" | "read_file" | "search_files" | "write_file" | "patch_file"
        | "make_directory" | "move_path" | "delete_path" | "bulk_delete" | "chmod_path"
        | "compress_paths" | "extract_archive" => "files",

        // Host observability, logs, monitors & runbook memory
        "get_system_info"
        | "host_capabilities"
        | "list_ports"
        | "list_activity"
        | "list_processes"
        | "list_units"
        | "get_journal"
        | "list_monitors"
        | "host_triage"
        | "get_network_status"
        | "get_runbook"
        | "append_runbook_note" => "observability",

        // Security, WAF, Fail2ban & firewall
        "get_firewall"
        | "apply_firewall_rule"
        | "get_security_audit"
        | "get_waf_hits"
        | "ban_ip"
        | "unban_ip"
        | "list_tamper_watches" => "security",

        // Host administration, systemd, packages, cron, power
        "list_services"
        | "service_action"
        | "list_package_updates"
        | "list_installed_packages"
        | "refresh_package_index"
        | "list_cron_jobs"
        | "create_cron_job"
        | "run_cron_job"
        | "delete_cron_job"
        | "set_exposure_mode"
        | "signal_process"
        | "system_power" => "system",

        // Cloudflare Tunnel publishing
        "tunnel_status"
        | "list_tunnel_routes"
        | "publish_tunnel_route"
        | "delete_tunnel_route"
        | "save_tunnel_config"
        | "test_tunnel"
        | "tunnel_bootstrap" => "tunnels",

        // GitHub integration
        "github_status"
        | "github_list_repos"
        | "github_list_branches"
        | "github_list_prs"
        | "github_list_webhooks"
        | "github_create_webhook"
        | "github_delete_webhook"
        | "github_create_repo" => "github",

        // Cloudflare DNS / SSL / Cache controls
        "cf_zone_status"
        | "cf_list_dns_records"
        | "cf_upsert_dns_record"
        | "cf_delete_dns_record"
        | "cf_set_ssl_mode"
        | "cf_purge_cache" => "cloudflare",

        // Guarded shell & async jobs
        "run_command" | "start_job" | "list_jobs" | "tail_job_logs" | "kill_job" | "batch_exec" => {
            "exec"
        }

        _ => return None,
    })
}

/// All tool names belonging to the given preset's toolset view (None = all tools).
pub fn preset_toolsets(preset: &str) -> Option<&'static [&'static str]> {
    match preset {
        "autopilot" => Some(&[
            "core",
            "launch",
            "deploys",
            "databases",
            "backups",
            "github",
            "cloudflare",
        ]),
        "deployer" => Some(&[
            "core",
            "launch",
            "deploys",
            "databases",
            "sites",
            "backups",
            "containers",
            "tunnels",
            "github",
            "cloudflare",
        ]),
        "files" => Some(&["core", "files"]),
        "operator" => Some(&[
            "core",
            "launch",
            "deploys",
            "databases",
            "sites",
            "backups",
            "containers",
            "tunnels",
            "observability",
            "security",
            "system",
            "exec",
        ]),
        "full" => Some(TOOLSET_IDS),
        _ => None,
    }
}

/// Normalise and validate a preset name.
pub fn normalize_preset(raw: Option<&str>) -> Result<Option<String>, String> {
    let Some(p) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let low = p.to_ascii_lowercase();
    if PRESET_IDS.contains(&low.as_str()) {
        Ok(Some(low))
    } else {
        Err(format!(
            "unknown preset '{low}' (valid: {})",
            PRESET_IDS.join(", ")
        ))
    }
}

/// Normalise and validate an explicit list of toolset IDs.
pub fn clean_toolsets(toolsets: Vec<String>) -> Result<Vec<String>, String> {
    let mut clean = Vec::new();
    for t in toolsets {
        let low = t.trim().to_ascii_lowercase();
        if low.is_empty() {
            continue;
        }
        if !TOOLSET_IDS.contains(&low.as_str()) {
            return Err(format!(
                "unknown toolset '{low}' (valid: {})",
                TOOLSET_IDS.join(", ")
            ));
        }
        if !clean.contains(&low) {
            clean.push(low);
        }
    }
    Ok(clean)
}

/// True when `tool` is allowed by `(preset, toolsets)` (ignoring `scopes`,
/// which are checked separately for defence-in-depth).
pub fn tool_allowed_by_profile(tool: &str, preset: Option<&str>, toolsets: &[String]) -> bool {
    // Discovery & identity are always visible so agents can understand limits.
    if matches!(tool, "whoami" | "list_toolsets") {
        return true;
    }
    // Explicit toolset list takes precedence when present.
    if !toolsets.is_empty() {
        return tool_toolset(tool).is_some_and(|ts| toolsets.iter().any(|t| t == ts));
    }
    match preset.map(str::trim).filter(|s| !s.is_empty()) {
        None | Some("full") => true,
        Some("launchpad") => LAUNCHPAD_TOOLS.contains(&tool),
        Some("observer") => OBSERVER_TOOLS.contains(&tool),
        Some(other) => match preset_toolsets(other) {
            Some(allowed_ts) => tool_toolset(tool).is_some_and(|ts| allowed_ts.contains(&ts)),
            None => false,
        },
    }
}

/// Check whether `auth` allows seeing and invoking `tool` (after scope check).
/// Also honours any narrow-only per-connection override stored on `auth`.
pub fn tool_allowed_for_auth(tool: &str, auth: &McpAuth) -> bool {
    if !tool_allowed_by_profile(tool, auth.preset.as_deref(), &auth.toolsets) {
        return false;
    }
    if auth.override_preset.is_some() || !auth.override_toolsets.is_empty() {
        return tool_allowed_by_profile(
            tool,
            auth.override_preset.as_deref(),
            &auth.override_toolsets,
        );
    }
    true
}

/// Count how many tools from `all_tools` are exposed under a given profile.
pub fn count_exposed(all_tools: &[String], preset: Option<&str>, toolsets: &[String]) -> usize {
    all_tools
        .iter()
        .filter(|name| tool_allowed_by_profile(name, preset, toolsets))
        .count()
}

/// Return the metadata catalog of domain toolsets (with live tool counts).
pub fn toolset_catalog(all_tools: &[String]) -> Vec<ToolsetInfo> {
    let meta: &[(&str, &str, &str)] = &[
        (
            "core",
            "Core",
            "Identity, overview, toolset discovery, and undo/rollback.",
        ),
        (
            "launch",
            "Launch",
            "1-prompt repo detection, launch_app, publish, and DNS checks.",
        ),
        (
            "deploys",
            "Deploys",
            "Git deploy pipelines, triggers, and rollbacks.",
        ),
        (
            "databases",
            "Databases",
            "Provision databases, users, stats, and slow-query controls.",
        ),
        ("sites", "Sites", "Nginx proxy sites and access analytics."),
        (
            "backups",
            "Backups",
            "Local/cloud backups, daily schedules, and migration exports.",
        ),
        (
            "containers",
            "Containers",
            "Docker containers, Compose stacks, images, volumes, and networks.",
        ),
        (
            "files",
            "Files",
            "Browse, edit, patch, search, compress, and manage server files.",
        ),
        (
            "observability",
            "Observability",
            "Telemetry, logs, monitors, triage, and server runbook memory.",
        ),
        (
            "security",
            "Security",
            "Firewall rules, WAF hits, Fail2ban bans, and security audits.",
        ),
        (
            "system",
            "System",
            "Services, packages, cron jobs, exposure mode, and power controls.",
        ),
        (
            "tunnels",
            "Tunnels",
            "Cloudflare Tunnel setup, routes, and config.",
        ),
        (
            "github",
            "GitHub",
            "Connected GitHub repos, branches, PRs, webhooks, and repo creation.",
        ),
        (
            "cloudflare",
            "Cloudflare",
            "Zone status, DNS record upsert/delete, SSL mode, and cache purge.",
        ),
        (
            "exec",
            "Exec",
            "Guarded shell commands, batch exec, and async jobs.",
        ),
    ];
    meta.iter()
        .map(|(id, label, description)| ToolsetInfo {
            id,
            label,
            description,
            tool_count: all_tools
                .iter()
                .filter(|t| tool_toolset(t) == Some(*id))
                .count(),
        })
        .collect()
}

/// Return the metadata catalog of curated presets (with live tool counts).
pub fn preset_catalog(all_tools: &[String]) -> Vec<PresetInfo> {
    vec![
        PresetInfo {
            id: "launchpad",
            label: "Launchpad",
            description: "Lean vibecoder preset (~22 tools): deploy a repo with Postgres, SSL, daily backups, logs, and undo.",
            recommended_scopes: &["read", "deploy", "files"],
            toolsets: &["core", "launch", "deploys", "databases", "backups"],
            tool_count: count_exposed(all_tools, Some("launchpad"), &[]),
        },
        PresetInfo {
            id: "autopilot",
            label: "Autopilot",
            description: "Zero-human GitHub + Cloudflare + VPS preset: private repos, webhooks, DNS, DNS-01 SSL, DBs, backups & undo.",
            recommended_scopes: &["read", "deploy"],
            toolsets: preset_toolsets("autopilot").unwrap_or(&[]),
            tool_count: count_exposed(all_tools, Some("autopilot"), &[]),
        },
        PresetInfo {
            id: "observer",
            label: "Observer",
            description: "Read-only diagnostics and logs (~18 tools) for safe monitoring.",
            recommended_scopes: &["read"],
            toolsets: &["core", "observability"],
            tool_count: count_exposed(all_tools, Some("observer"), &[]),
        },
        PresetInfo {
            id: "deployer",
            label: "Deployer",
            description: "Full app lifecycle: deploys, containers, databases, sites, backups, and tunnels.",
            recommended_scopes: &["read", "deploy"],
            toolsets: preset_toolsets("deployer").unwrap_or(&[]),
            tool_count: count_exposed(all_tools, Some("deployer"), &[]),
        },
        PresetInfo {
            id: "files",
            label: "Files",
            description: "File editing, search, archive management, and undo snapshots.",
            recommended_scopes: &["read", "files"],
            toolsets: preset_toolsets("files").unwrap_or(&[]),
            tool_count: count_exposed(all_tools, Some("files"), &[]),
        },
        PresetInfo {
            id: "operator",
            label: "Operator",
            description: "Infra, observability, security, system controls, and guarded shell exec.",
            recommended_scopes: &["read", "deploy", "exec"],
            toolsets: preset_toolsets("operator").unwrap_or(&[]),
            tool_count: count_exposed(all_tools, Some("operator"), &[]),
        },
        PresetInfo {
            id: "full",
            label: "Full",
            description: "Every tool permitted by the token's scopes (highest context usage).",
            recommended_scopes: &["read", "deploy", "files", "exec"],
            toolsets: TOOLSET_IDS,
            tool_count: all_tools.len(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_auth(
        preset: Option<&str>,
        toolsets: &[&str],
        ov_preset: Option<&str>,
        ov_toolsets: &[&str],
    ) -> McpAuth {
        McpAuth {
            token_id: "t1".into(),
            token_name: "test".into(),
            scopes: vec!["admin".into()],
            require_approval: false,
            preset: preset.map(str::to_string),
            toolsets: toolsets.iter().map(|s| s.to_string()).collect(),
            override_preset: ov_preset.map(str::to_string),
            override_toolsets: ov_toolsets.iter().map(|s| s.to_string()).collect(),
            workspace_root: None,
        }
    }

    #[test]
    fn launchpad_preset_is_compact_and_covers_hero_flow() {
        assert!(LAUNCHPAD_TOOLS.len() <= 24);
        let auth = mk_auth(Some("launchpad"), &[], None, &[]);
        for needed in [
            "launch_app",
            "detect_repo_stack",
            "create_database",
            "publish_app",
            "create_backup_policy",
            "rollback_deploy",
            "undo_change",
            "list_toolsets",
            "whoami",
        ] {
            assert!(tool_allowed_for_auth(needed, &auth), "missing {needed}");
        }
        assert!(!tool_allowed_for_auth("system_power", &auth));
        assert!(!tool_allowed_for_auth("run_command", &auth));
        assert!(!tool_allowed_for_auth("apply_firewall_rule", &auth));

        let auto = mk_auth(Some("autopilot"), &[], None, &[]);
        for needed in [
            "launch_app",
            "github_list_repos",
            "github_create_webhook",
            "cf_zone_status",
            "cf_upsert_dns_record",
            "cf_set_ssl_mode",
            "cf_purge_cache",
            "undo_change",
        ] {
            assert!(
                tool_allowed_for_auth(needed, &auto),
                "autopilot missing {needed}"
            );
        }
        assert!(!tool_allowed_for_auth("run_command", &auto));
        assert!(!tool_allowed_for_auth("system_power", &auto));
    }

    #[test]
    fn override_only_narrows_and_never_widens() {
        let launch_auth = mk_auth(Some("launchpad"), &[], Some("full"), &[]);
        assert!(!tool_allowed_for_auth("run_command", &launch_auth));
        assert!(!tool_allowed_for_auth("system_power", &launch_auth));
        assert!(tool_allowed_for_auth("launch_app", &launch_auth));

        let full_narrowed = mk_auth(Some("full"), &[], Some("observer"), &[]);
        assert!(tool_allowed_for_auth("host_overview", &full_narrowed));
        assert!(!tool_allowed_for_auth("launch_app", &full_narrowed));

        let ts_narrowed = mk_auth(Some("full"), &[], None, &["backups"]);
        assert!(tool_allowed_for_auth("create_backup_policy", &ts_narrowed));
        assert!(tool_allowed_for_auth("whoami", &ts_narrowed));
        assert!(!tool_allowed_for_auth("delete_container", &ts_narrowed));
        assert!(!tool_allowed_for_auth("create_database", &ts_narrowed));
    }

    #[test]
    fn legacy_token_without_profile_allows_all() {
        let legacy = mk_auth(None, &[], None, &[]);
        assert!(tool_allowed_for_auth("launch_app", &legacy));
        assert!(tool_allowed_for_auth("run_command", &legacy));
        assert!(tool_allowed_for_auth("system_power", &legacy));
    }

    #[test]
    fn minimal_surface_defaults_off_and_includes_launchpad_and_observer() {
        assert!(!parse_full_surface(None));
        assert!(!parse_full_surface(Some("0")));
        assert!(!parse_full_surface(Some("false")));
        assert!(parse_full_surface(Some("1")));
        assert!(parse_full_surface(Some("true")));

        assert!(is_minimal_surface_tool("launch_app"));
        assert!(is_minimal_surface_tool("undo_change"));
        assert!(is_minimal_surface_tool("host_overview"));
        assert!(!is_minimal_surface_tool("run_command"));
        assert!(!is_minimal_surface_tool("system_power"));
    }
}
