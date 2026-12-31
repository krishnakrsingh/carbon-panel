// Human-readable descriptions for MCP undo/rollback steps.
//
// The server stores composite undo snapshots as an ordered list of
// serde-tagged `UndoStep` values (see
// carbon-server/src/features/mcp/undo.rs, enum `UndoStep`). The UI only needs
// a one-line preview of each step for the Recovery Center, so this module maps
// every known `type` to an operator-facing sentence. Unknown/future variants
// fall back to a humanized type plus their scalar fields rather than throwing.

import type { UndoStepDescriptor } from './api';

/** Every `UndoStep` variant currently emitted by the Rust server. */
export const KNOWN_UNDO_STEP_TYPES = [
  'remove_backup_policy',
  'remove_site_by_domain',
  'remove_site_by_id',
  'delete_deploy_pipeline',
  'rollback_deploy_pipeline',
  'remove_tunnel_subdomain',
  'remove_cloudflare_dns_record',
  'remove_github_webhook',
  'remove_container',
  'remove_volume',
  'remove_file',
  'remove_dir_if_empty',
  'rename_back',
  'restore_trash_item',
  'restore_database_backup',
  'chmod_back',
  'restore_nginx_config',
  'remove_caddy_site',
  'restore_container_spec',
  'restore_volume_archive',
] as const;

type Scalar = string | number | boolean;

/** Coerce an unknown JSON field to a display string without printing "undefined". */
function field(step: UndoStepDescriptor, key: string): string {
  const v = step[key];
  if (v === null || v === undefined) return '';
  if (typeof v === 'object') return '';
  return String(v);
}

/** Humanize an unknown step type, e.g. `remove_foo_bar` -> "remove foo bar". */
function humanizeType(type: string): string {
  const words = type.replace(/[_-]+/g, ' ').trim();
  if (!words) return 'Unknown rollback step';
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** Compact JSON of the variant's scalar fields (excluding the tag). */
function scalarFieldsJson(step: UndoStepDescriptor): string {
  const out: Record<string, Scalar> = {};
  for (const [key, value] of Object.entries(step)) {
    if (key === 'type') continue;
    if (typeof value === 'string' || typeof value === 'number' || typeof value === 'boolean') {
      out[key] = value;
    }
  }
  const keys = Object.keys(out);
  if (keys.length === 0) return '';
  try {
    return JSON.stringify(out);
  } catch {
    return keys.map((k) => `${k}=${String(out[k])}`).join(', ');
  }
}

/**
 * Describe a single rollback step as a full sentence. Never throws and always
 * returns a non-empty string for a well-formed descriptor.
 */
export function describeStep(step: UndoStepDescriptor | null | undefined): string {
  if (!step || typeof step !== 'object') return 'Unknown rollback step';
  const type = typeof step.type === 'string' ? step.type : '';

  switch (type) {
    case 'remove_file':
      return `Delete file ${field(step, 'path')}`.trim();
    case 'remove_dir_if_empty':
      return `Remove empty directory ${field(step, 'path')}`.trim();
    case 'rename_back': {
      const from = field(step, 'from');
      const to = field(step, 'to');
      return `Rename ${from} back to ${to}`.replace(/\s+/g, ' ').trim();
    }
    case 'restore_trash_item':
      return `Restore recycled item ${field(step, 'trash_id')}`.trim();
    case 'restore_database_backup': {
      const database = field(step, 'database');
      const backup = field(step, 'backup_name');
      const container = field(step, 'container_id');
      const base = `Restore database ${database} from ${backup}`.trim();
      return container ? `${base} (container ${container})` : base;
    }
    case 'chmod_back':
      return `Restore permissions ${field(step, 'mode')} on ${field(step, 'path')}`
        .replace(/\s+/g, ' ')
        .trim();
    case 'restore_nginx_config': {
      const site = field(step, 'site_name');
      const hasSnapshot = step.snapshot !== null && step.snapshot !== undefined && step.snapshot !== '';
      return hasSnapshot
        ? `Restore Nginx config for ${site}`.trim()
        : `Remove Nginx config for ${site} (no previous config existed)`.trim();
    }
    case 'remove_caddy_site':
      return `Remove Caddy site ${field(step, 'name')}`.trim();
    case 'restore_container_spec': {
      const name = field(step, 'name');
      const image = field(step, 'image');
      return `Recreate container ${name} from ${image}`.replace(/\s+/g, ' ').trim();
    }
    case 'restore_volume_archive': {
      const volume = field(step, 'volume');
      const archive = field(step, 'archive_path');
      const base = archive ? archive.split(/[\\/]/).pop() || archive : '';
      return `Restore volume ${volume}${base ? ` from ${base}` : ''}`.trim();
    }
    case 'remove_container':
      return `Remove container ${field(step, 'id')}`.trim();
    case 'remove_volume':
      return `Remove volume ${field(step, 'name')}`.trim();
    case 'remove_site_by_id':
      return `Remove website ${field(step, 'site_id')}`.trim();
    case 'remove_site_by_domain':
      return `Remove website for domain ${field(step, 'domain')}`.trim();
    case 'delete_deploy_pipeline':
      return `Delete deployment pipeline ${field(step, 'pipeline_id')}`.trim();
    case 'rollback_deploy_pipeline':
      return `Roll back deployment pipeline ${field(step, 'pipeline_id')}`.trim();
    case 'remove_backup_policy':
      return `Remove backup policy ${field(step, 'policy_id')}`.trim();
    case 'remove_tunnel_subdomain':
      return `Remove tunnel subdomain ${field(step, 'subdomain')}`.trim();
    case 'remove_cloudflare_dns_record':
      return `Remove Cloudflare DNS record ${field(step, 'record_id')}`.trim();
    case 'remove_github_webhook': {
      const owner = field(step, 'owner');
      const repo = field(step, 'repo');
      const hookId = field(step, 'hook_id');
      const target = owner && repo ? `${owner}/${repo}` : [owner, repo].filter(Boolean).join('/');
      return `Remove GitHub webhook #${hookId} on ${target}`.replace(/\s+/g, ' ').trim();
    }
    default: {
      const head = humanizeType(type);
      const details = scalarFieldsJson(step);
      return details ? `${head} ${details}` : head;
    }
  }
}
