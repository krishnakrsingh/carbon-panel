import { describe, expect, it } from 'vitest';
import { describeStep, KNOWN_UNDO_STEP_TYPES } from './undoSteps';
import type { UndoStepDescriptor } from './api';

/** Minimal valid field set per step type (mirrors the Rust struct fields). */
const SAMPLE_FIELDS: Record<string, Record<string, unknown>> = {
  remove_backup_policy: { policy_id: 'pol_1' },
  remove_site_by_domain: { domain: 'app.example.com' },
  remove_site_by_id: { site_id: 'site_7' },
  delete_deploy_pipeline: { pipeline_id: 'pipe_1' },
  rollback_deploy_pipeline: { pipeline_id: 'pipe_1' },
  remove_tunnel_subdomain: { subdomain: 'app' },
  remove_cloudflare_dns_record: { record_id: 'dns_9' },
  remove_github_webhook: { owner: 'acme', repo: 'shop', hook_id: 42 },
  remove_container: { id: 'abc123' },
  remove_volume: { name: 'pgdata' },
  remove_file: { path: '/srv/app/new.txt' },
  remove_dir_if_empty: { path: '/srv/app/empty-dir' },
  rename_back: { from: '/srv/app/b.txt', to: '/srv/app/a.txt' },
  restore_trash_item: { trash_id: 'trash_3' },
  restore_database_backup: {
    container_id: 'pg',
    database: 'shop',
    backup_name: 'carbon-predrop-shop.sql.gz',
  },
  chmod_back: { path: '/srv/app/run.sh', mode: '755' },
  restore_nginx_config: { site_name: 'shop', snapshot: '/var/backups/shop.conf' },
  remove_caddy_site: { name: 'shop' },
  restore_container_spec: { name: 'shop-app', image: 'nginx:1.27' },
  restore_volume_archive: {
    volume: 'shop-data',
    archive_path: '/var/lib/carbon/data/undo-volumes/shop-data-1.tar.gz',
  },
};

describe('describeStep', () => {
  it('has sample fields for every known step type', () => {
    for (const type of KNOWN_UNDO_STEP_TYPES) {
      expect(SAMPLE_FIELDS[type], `missing sample for ${type}`).toBeTruthy();
    }
    expect(Object.keys(SAMPLE_FIELDS).sort()).toEqual([...KNOWN_UNDO_STEP_TYPES].sort());
  });

  it.each([...KNOWN_UNDO_STEP_TYPES])(
    'returns a non-empty sentence for %s',
    (type) => {
      const step = { type, ...SAMPLE_FIELDS[type] } as UndoStepDescriptor;
      const text = describeStep(step);
      expect(typeof text).toBe('string');
      expect(text.trim().length).toBeGreaterThan(0);
      // The raw snake_case tag must not leak into the operator-facing sentence.
      expect(text).not.toContain(type);
    },
  );

  it('describes file and rename steps with their paths', () => {
    expect(describeStep({ type: 'remove_file', path: '/tmp/x' })).toBe('Delete file /tmp/x');
    expect(describeStep({ type: 'remove_dir_if_empty', path: '/tmp/d' })).toBe(
      'Remove empty directory /tmp/d',
    );
    expect(describeStep({ type: 'rename_back', from: '/tmp/b', to: '/tmp/a' })).toBe(
      'Rename /tmp/b back to /tmp/a',
    );
  });

  it('describes database restore with database and backup name', () => {
    const text = describeStep({
      type: 'restore_database_backup',
      container_id: 'pg',
      database: 'shop',
      backup_name: 'pre.sql.gz',
    });
    expect(text).toContain('shop');
    expect(text).toContain('pre.sql.gz');
    expect(text.toLowerCase()).toContain('restore database');
  });

  it('describes nginx restore and notes removal when no snapshot existed', () => {
    expect(describeStep({ type: 'restore_nginx_config', site_name: 'shop', snapshot: '/x' })).toBe(
      'Restore Nginx config for shop',
    );
    const noSnapshot = describeStep({
      type: 'restore_nginx_config',
      site_name: 'shop',
      snapshot: null,
    });
    expect(noSnapshot).toContain('Remove Nginx config for shop');
  });

  it('describes github webhook with owner/repo and hook id', () => {
    const text = describeStep({
      type: 'remove_github_webhook',
      owner: 'acme',
      repo: 'shop',
      hook_id: 7,
    });
    expect(text).toContain('acme/shop');
    expect(text).toContain('#7');
  });

  it('falls back to a humanized type plus scalar fields for unknown variants', () => {
    const text = describeStep({
      type: 'frobnicate_widget',
      widget_id: 'w1',
      force: true,
      nested: { ignored: true },
    });
    expect(text).toContain('Frobnicate widget');
    expect(text).toContain('widget_id');
    expect(text).toContain('w1');
    expect(text).toContain('force');
    // Object/array fields are not serialized into the compact scalar summary.
    expect(text).not.toContain('ignored');
  });

  it('falls back gracefully for a missing or malformed step', () => {
    expect(describeStep(undefined)).toBeTruthy();
    expect(describeStep(null)).toBeTruthy();
    expect(describeStep({ type: '' })).toBeTruthy();
    expect(describeStep({ type: 'totally_new' })).toContain('Totally new');
  });
});
