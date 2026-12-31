// UI-side risk classification for MCP approval requests.
//
// The Rust server remains the source of truth for which tools are gated and
// which may use the 15-minute grant. This module only drives the operator
// badge and whether the "Allow 15 min" action is offered. HIGH_IMPACT_TOOLS
// mirrors `NO_LONG_GRANT` in carbon-server/src/features/mcp/approvals.rs — keep
// the two lists in sync when the server list changes.

export type ApprovalRiskLevel = 'high' | 'medium' | 'low';

export interface ApprovalRisk {
  level: ApprovalRiskLevel;
  label: string;
  /**
   * True when the server forbids the argument-independent 15-minute grant
   * (`NO_LONG_GRANT`): every call must be approved individually.
   */
  noLongGrant: boolean;
  /** Human-readable explanation for the badge tooltip. */
  reason: string;
}

/**
 * Mirrors `NO_LONG_GRANT` in carbon-server/src/features/mcp/approvals.rs.
 * These high-impact tools can never use `approve15m`.
 */
export const HIGH_IMPACT_TOOLS: ReadonlySet<string> = new Set<string>([
  'run_command',
  'start_job',
  'batch_exec',
  'compose_up',
  'create_container',
  'create_deploy_pipeline',
  'launch_app',
  'export_migration_bundle',
  'tunnel_bootstrap',
  'save_tunnel_config',
  'system_power',
  'signal_process',
  'apply_firewall_rule',
  'ban_ip',
  'unban_ip',
  'write_file',
  'patch_file',
  'delete_path',
  'bulk_delete',
  'chmod_path',
  'extract_archive',
  'compress_paths',
  'drop_database',
  'drop_db_user',
  'restore_db_backup',
  'create_backup',
  'create_backup_policy',
  'create_cron_job',
  'run_cron_job',
  'delete_cron_job',
  'set_stack_env',
  'publish_tunnel_route',
  'delete_tunnel_route',
  'delete_stack',
  'prune_images',
  'delete_image',
  'delete_volume',
  'delete_network',
  'apply_ssh_hardening',
]);

const READ_PREFIX = /^(get|list|read|status|info|describe|search|fetch|preview|dry_run|check|test|validate|export_logs|tail)_/i;

const HIGH_RISK_PATTERN =
  /(exec|command|shell|power|reboot|shutdown|firewall|ban_ip|delete|drop|destroy|remove|prune|restore|launch|deploy|tunnel|chmod|extract|cron|grant|secret|password|ssh|user)/i;

const MUTATING_PATTERN =
  /(create|update|set|save|write|patch|add|edit|start|stop|restart|install|issue|publish|enable|disable|run|compose|build|upload|move|rename|bulk|approve|decide)/i;

const REASONS: Record<ApprovalRiskLevel, string> = {
  high: 'Can run commands, change infrastructure, delete data, alter access or expose services.',
  medium: 'Creates or changes configuration or state on the server.',
  low: 'Read-only inspection; no state changes.',
};

/**
 * Classify an MCP tool name for the approval card. Never throws — an unknown
 * tool falls back to a conservative "mutating" classification.
 */
export function approvalRisk(tool: string | null | undefined): ApprovalRisk {
  const name = (tool || '').trim();
  const noLongGrant = HIGH_IMPACT_TOOLS.has(name);

  if (noLongGrant) {
    return { level: 'high', label: 'High risk', noLongGrant: true, reason: REASONS.high };
  }
  if (name && READ_PREFIX.test(name)) {
    return { level: 'low', label: 'Read-only', noLongGrant: false, reason: REASONS.low };
  }
  if (name && HIGH_RISK_PATTERN.test(name)) {
    return { level: 'high', label: 'High risk', noLongGrant: false, reason: REASONS.high };
  }
  if (!name || MUTATING_PATTERN.test(name)) {
    return { level: 'medium', label: 'Mutating', noLongGrant: false, reason: REASONS.medium };
  }
  return { level: 'low', label: 'Low risk', noLongGrant: false, reason: REASONS.low };
}
