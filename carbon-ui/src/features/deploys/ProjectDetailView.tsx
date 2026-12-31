import { useEffect, useState } from 'react';
import {
  Activity,
  ArrowLeft,
  Globe,
  History,
  KeyRound,
  Link2,
  Play,
  RotateCcw,
  Settings,
  Square,
  Terminal,
  TestTube,
  Trash2,
} from 'lucide-react';
import { errMsg, fmtTime } from '../../lib/api';
import { deploysApi, type DeployPipeline } from './api';
import { githubApi } from './githubApi';
import {
  Badge,
  Button,
  Callout,
  CopyField,
  EmptyState,
  ImpactList,
  Panel,
  StatusDot,
  Tabs,
  type TabItem,
} from '../../components/UI';
import { BrandLogo } from '../../components/AppLogo';

export type ProjectTabId = 'overview' | 'deployments' | 'logs' | 'env' | 'domains' | 'settings';

function statusTone(status?: string): 'ok' | 'err' | 'warn' | 'neutral' {
  if (status === 'success') return 'ok';
  if (status === 'failed') return 'err';
  if (status === 'rolled_back') return 'warn';
  return 'neutral';
}

export function ProjectDetailView({
  project,
  running,
  liveLines,
  liveStatus,
  onBack,
  onDeploy,
  onCancel,
  onOpenLogs,
  onRollback,
  onPreview,
  onOpenDeployKey,
  onRemove,
  onSaved,
  toast,
}: {
  project: DeployPipeline;
  running: boolean;
  liveLines: string[];
  liveStatus: 'idle' | 'running' | 'done';
  onBack: () => void;
  onDeploy: () => void;
  onCancel: () => void;
  onOpenLogs: () => void;
  onRollback: () => void;
  onPreview: () => void;
  onOpenDeployKey: () => void;
  onRemove: () => void;
  onSaved: () => void;
  toast: (m: string, k?: 'ok' | 'err' | 'warn') => void;
}) {
  const [tab, setTab] = useState<ProjectTabId>('overview');
  const [draft, setDraft] = useState<DeployPipeline>({ ...project });
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    setDraft({ ...project });
  }, [project]);

  const history = project.history || [];

  const tabs: TabItem<ProjectTabId>[] = [
    { id: 'overview', label: 'Overview', icon: Activity },
    { id: 'deployments', label: 'Deployments', icon: History, count: history.length },
    { id: 'logs', label: 'Logs', icon: Terminal },
    { id: 'env', label: 'Environment', icon: KeyRound },
    { id: 'domains', label: 'Domains & Preview', icon: Globe },
    { id: 'settings', label: 'Settings', icon: Settings },
  ];

  const save = async (successMsg = 'Project updated') => {
    setSaving(true);
    try {
      await deploysApi.update(project.id, {
        name: draft.name,
        branch: draft.branch,
        app_port: Number(draft.app_port) || 80,
        domain: draft.domain || '',
        health_path: draft.health_path || '/',
        env_vars: draft.env_vars || '',
        auto_publish: !!draft.auto_publish,
        blue_green: !!draft.blue_green,
        preview_enabled: !!draft.preview_enabled,
        preview_base_domain: draft.preview_base_domain || '',
      });
      toast(successMsg);
      onSaved();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="space-y-4">
      {/* Unified project header (Dokploy-style) */}
      <div className="space-y-3 border-b border-line pb-3">
        <button
          type="button"
          onClick={onBack}
          className="inline-flex items-center gap-1.5 text-[12px] font-medium text-fg-muted hover:text-fg"
        >
          <ArrowLeft className="h-3.5 w-3.5" /> All projects
        </button>

        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex min-w-0 items-center gap-3">
            <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-[10px] border border-line bg-surface-muted">
              <BrandLogo name={project.target_type || 'compose'} size="sm" />
            </div>
            <div className="min-w-0">
              <div className="flex flex-wrap items-center gap-2">
                <h1 className="truncate text-[20px] font-semibold tracking-[-0.025em] text-fg">
                  {project.name}
                </h1>
                <Badge tone={statusTone(project.last_status)}>
                  <StatusDot
                    active={project.last_status === 'success'}
                    warn={project.last_status === 'rolled_back'}
                    danger={project.last_status === 'failed'}
                    pulse={running}
                  />
                  {running ? 'deploying' : project.last_status || 'never run'}
                </Badge>
              </div>
              <p className="mt-0.5 truncate font-mono text-[11.5px] text-fg-muted">
                {project.branch} · {project.target_type || 'compose'}
                {project.app_port > 0 ? ` · :${project.app_port}` : ''}
                {project.domain ? ` · ${project.domain}` : ''}
              </p>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <Button
              size="sm"
              variant="primary"
              disabled={running}
              onClick={() => {
                onDeploy();
                setTab('logs');
              }}
            >
              <Play className="h-3.5 w-3.5" /> {running ? 'Deploying…' : 'Deploy'}
            </Button>
            {running && (
              <Button size="sm" variant="danger" onClick={onCancel}>
                <Square className="h-3 w-3" /> Cancel
              </Button>
            )}
            {project.prev_image_tag && (
              <Button size="sm" disabled={running} onClick={onRollback}>
                <RotateCcw className="h-3.5 w-3.5" /> Rollback
              </Button>
            )}
          </div>
        </div>

        <Tabs
          items={tabs}
          active={tab}
          onChange={(next) => {
            setTab(next);
            if (next === 'logs' && liveStatus === 'idle' && liveLines.length === 0) {
              onOpenLogs();
            }
          }}
          ariaLabel="Project workspace tabs"
          className="border-b-0 -mb-3"
        />
      </div>

      {/* Tab content */}
      {tab === 'overview' && (
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
          <div className="space-y-4 lg:col-span-7">
            <Panel title="Repository & runtime" subtitle="Source configuration for this deployment pipeline">
              <div className="space-y-3">
                <CopyField label="Repository URL" value={project.repo_url} />
                <div className="grid grid-cols-2 gap-3 text-[12.5px] sm:grid-cols-3">
                  <div>
                    <div className="font-mono text-[10px] uppercase tracking-[0.06em] text-fg-muted">Branch</div>
                    <div className="mt-1 font-mono text-fg">{project.branch}</div>
                  </div>
                  <div>
                    <div className="font-mono text-[10px] uppercase tracking-[0.06em] text-fg-muted">Target</div>
                    <div className="mt-1 font-mono text-fg">{project.target_type || 'compose'}</div>
                  </div>
                  <div>
                    <div className="font-mono text-[10px] uppercase tracking-[0.06em] text-fg-muted">Port</div>
                    <div className="mt-1 font-mono text-fg tabular-nums">{project.app_port || '—'}</div>
                  </div>
                </div>
                <div className="grid grid-cols-2 gap-3 border-t border-line pt-3 text-[12.5px]">
                  <div>
                    <div className="font-mono text-[10px] uppercase tracking-[0.06em] text-fg-muted">Health check</div>
                    <div className="mt-1 font-mono text-fg">{project.health_path || '/'}</div>
                  </div>
                  <div>
                    <div className="font-mono text-[10px] uppercase tracking-[0.06em] text-fg-muted">Last deploy</div>
                    <div className="mt-1 font-mono text-fg tabular-nums">
                      {project.last_deploy_epoch ? fmtTime(project.last_deploy_epoch) : 'Never'}
                    </div>
                  </div>
                </div>
              </div>
            </Panel>

            <Panel
              title="Quick actions"
              subtitle="Keys, webhooks, and PR previews"
              bodyClass="flex flex-wrap gap-2 p-4"
            >
              <Button size="sm" onClick={onOpenDeployKey}>
                <KeyRound className="h-3.5 w-3.5" /> Deploy Key
              </Button>
              {project.repo_url.includes('github.com') && (
                <Button
                  size="sm"
                  onClick={async () => {
                    try {
                      const r = await githubApi.attachWebhook(project.id);
                      toast(
                        r.created
                          ? `Attached GitHub webhook #${r.hook_id}`
                          : `Webhook #${r.hook_id} already active`,
                      );
                    } catch (e: unknown) {
                      toast(errMsg(e), 'err');
                    }
                  }}
                >
                  <Link2 className="h-3.5 w-3.5" /> Auto-Webhook
                </Button>
              )}
              {project.preview_enabled && (
                <Button size="sm" onClick={onPreview}>
                  <TestTube className="h-3.5 w-3.5" /> PR Preview
                </Button>
              )}
              <Button size="sm" onClick={() => setTab('logs')}>
                <Terminal className="h-3.5 w-3.5" /> Live Logs
              </Button>
            </Panel>
          </div>

          <div className="space-y-4 lg:col-span-5">
            <Panel title="Safety & recovery">
              <ImpactList
                heading="What Carbon tracks for this project"
                items={[
                  {
                    label: project.prev_image_tag
                      ? 'Previous image retained — 1-click rollback available'
                      : 'No previous image retained yet (created after next deploy)',
                    tone: project.prev_image_tag ? 'ok' : 'neutral',
                  },
                  {
                    label: project.blue_green
                      ? 'Zero-downtime blue/green swaps enabled'
                      : 'Standard container swap on deploy',
                    tone: project.blue_green ? 'ok' : 'neutral',
                  },
                  {
                    label: project.auto_publish
                      ? 'Auto-publishes domain & TLS after healthy deploy'
                      : 'Manual domain publishing',
                    tone: project.auto_publish ? 'ok' : 'neutral',
                  },
                ]}
              />
            </Panel>
          </div>
        </div>
      )}

      {tab === 'deployments' && (
        <Panel title="Deployment history" subtitle="Recent build and rollback runs" bodyClass="p-0">
          {history.length === 0 ? (
            <EmptyState
              icon={<History className="h-5 w-5" />}
              title="No deployments yet"
              desc="Trigger a deploy to build this repository and record history."
              action={
                <Button size="sm" variant="primary" onClick={() => { onDeploy(); setTab('logs'); }}>
                  <Play className="h-3.5 w-3.5" /> Deploy now
                </Button>
              }
            />
          ) : (
            <table className="w-full text-left text-[12.5px]">
              <thead className="border-b border-line bg-surface-muted font-mono text-[10px] uppercase tracking-[0.06em] text-fg-muted">
                <tr>
                  <th className="px-4 py-2">Status</th>
                  <th className="px-4 py-2">Commit / note</th>
                  <th className="px-4 py-2">Duration</th>
                  <th className="px-4 py-2">Started</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-line">
                {history.map((run, i) => (
                  <tr key={`${run.started_epoch}-${i}`} className="hover:bg-surface-hover">
                    <td className="whitespace-nowrap px-4 py-2.5">
                      <Badge tone={statusTone(run.status)}>{run.status}</Badge>
                    </td>
                    <td className="px-4 py-2.5 font-mono text-[12px] text-fg-secondary">
                      {run.commit_message || run.note || run.commit || '—'}
                    </td>
                    <td className="whitespace-nowrap px-4 py-2.5 font-mono text-fg-muted tabular-nums">
                      {run.duration_secs != null ? `${run.duration_secs}s` : '—'}
                    </td>
                    <td className="whitespace-nowrap px-4 py-2.5 font-mono text-fg-muted tabular-nums">
                      {fmtTime(run.started_epoch)}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </Panel>
      )}

      {tab === 'logs' && (
        <Panel
          title="Build logs"
          subtitle={liveStatus === 'running' ? 'Streaming live output…' : 'Latest deployment stream'}
          actions={
            <div className="flex items-center gap-2">
              <Button size="sm" onClick={onOpenLogs}>Reconnect stream</Button>
              {running && (
                <Button size="sm" variant="danger" onClick={onCancel}>
                  <Square className="h-3 w-3" /> Cancel
                </Button>
              )}
            </div>
          }
          bodyClass="p-0"
        >
          <pre className="min-h-[320px] max-h-[540px] overflow-auto bg-[#050507] p-4 font-mono text-[12px] leading-relaxed text-[#d4d4d8]">
            {liveLines.length > 0
              ? liveLines.join('\n')
              : project.last_log || 'No logs buffered yet. Click Deploy or Reconnect stream.'}
          </pre>
        </Panel>
      )}

      {tab === 'env' && (
        <Panel
          title="Environment variables"
          subtitle="Encrypted at rest (XChaCha20-Poly1305) and written with mode 0600 on deploy"
        >
          <div className="space-y-3">
            <Callout tone="info">
              Format: <code className="font-mono">KEY=VALUE</code> per line. Secret values are hidden on read — leaving a value blank keeps the existing stored secret.
            </Callout>
            <textarea
              rows={8}
              value={draft.env_vars || ''}
              onChange={(e) => setDraft({ ...draft, env_vars: e.target.value })}
              placeholder="DATABASE_URL=...&#10;NODE_ENV=production"
              className="w-full rounded-[8px] border border-line bg-surface-muted p-3 font-mono text-[12px] text-fg outline-none focus:border-line-strong"
            />
            <div className="flex justify-end">
              <Button variant="primary" disabled={saving} onClick={() => save('Environment saved')}>
                {saving ? 'Saving…' : 'Save Environment'}
              </Button>
            </div>
          </div>
        </Panel>
      )}

      {tab === 'domains' && (
        <Panel title="Domains & PR previews" subtitle="Custom domain routing, HTTPS, and preview environments">
          <div className="space-y-4">
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <label className="block">
                <span className="mb-1 block text-[12px] font-medium text-fg-secondary">Primary domain</span>
                <input
                  value={draft.domain || ''}
                  onChange={(e) => setDraft({ ...draft, domain: e.target.value })}
                  placeholder="app.example.com"
                  className="h-9 w-full rounded-[6px] border border-line bg-surface-muted px-3 font-mono text-[12.5px] text-fg outline-none focus:border-line-strong"
                />
              </label>
              <label className="block">
                <span className="mb-1 block text-[12px] font-medium text-fg-secondary">Preview base domain</span>
                <input
                  value={draft.preview_base_domain || ''}
                  onChange={(e) => setDraft({ ...draft, preview_base_domain: e.target.value })}
                  placeholder="Defaults to primary domain"
                  className="h-9 w-full rounded-[6px] border border-line bg-surface-muted px-3 font-mono text-[12.5px] text-fg outline-none focus:border-line-strong"
                />
              </label>
            </div>

            <label className="flex cursor-pointer items-center gap-2 text-[12.5px] text-fg-secondary">
              <input
                type="checkbox"
                checked={!!draft.auto_publish}
                onChange={(e) => setDraft({ ...draft, auto_publish: e.target.checked })}
              />
              Auto-publish domain and TLS after a healthy deploy
            </label>
            <label className="flex cursor-pointer items-center gap-2 text-[12.5px] text-fg-secondary">
              <input
                type="checkbox"
                checked={!!draft.preview_enabled}
                onChange={(e) => setDraft({ ...draft, preview_enabled: e.target.checked })}
              />
              Enable ephemeral PR preview environments
            </label>

            <div className="flex items-center justify-between pt-2">
              {project.preview_enabled ? (
                <Button size="sm" onClick={onPreview}>
                  <TestTube className="h-3.5 w-3.5" /> Manage PR Preview
                </Button>
              ) : (
                <span />
              )}
              <Button variant="primary" disabled={saving} onClick={() => save('Domain settings saved')}>
                {saving ? 'Saving…' : 'Save Domain Settings'}
              </Button>
            </div>
          </div>
        </Panel>
      )}

      {tab === 'settings' && (
        <div className="space-y-4">
          <Panel title="General settings" subtitle="Pipeline name, branch, port, and deploy strategy">
            <div className="space-y-3">
              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <label className="block">
                  <span className="mb-1 block text-[12px] font-medium text-fg-secondary">Project name</span>
                  <input
                    value={draft.name}
                    onChange={(e) => setDraft({ ...draft, name: e.target.value })}
                    className="h-9 w-full rounded-[6px] border border-line bg-surface-muted px-3 text-[13px] text-fg outline-none focus:border-line-strong"
                  />
                </label>
                <label className="block">
                  <span className="mb-1 block text-[12px] font-medium text-fg-secondary">Branch</span>
                  <input
                    value={draft.branch}
                    onChange={(e) => setDraft({ ...draft, branch: e.target.value })}
                    className="h-9 w-full rounded-[6px] border border-line bg-surface-muted px-3 font-mono text-[12.5px] text-fg outline-none focus:border-line-strong"
                  />
                </label>
              </div>
              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <label className="block">
                  <span className="mb-1 block text-[12px] font-medium text-fg-secondary">App port</span>
                  <input
                    type="number"
                    value={draft.app_port}
                    onChange={(e) => setDraft({ ...draft, app_port: Number(e.target.value) || 80 })}
                    className="h-9 w-full rounded-[6px] border border-line bg-surface-muted px-3 font-mono text-[12.5px] text-fg outline-none focus:border-line-strong"
                  />
                </label>
                <label className="block">
                  <span className="mb-1 block text-[12px] font-medium text-fg-secondary">Health check path</span>
                  <input
                    value={draft.health_path || '/'}
                    onChange={(e) => setDraft({ ...draft, health_path: e.target.value })}
                    className="h-9 w-full rounded-[6px] border border-line bg-surface-muted px-3 font-mono text-[12.5px] text-fg outline-none focus:border-line-strong"
                  />
                </label>
              </div>
              <label className="flex cursor-pointer items-center gap-2 text-[12.5px] text-fg-secondary">
                <input
                  type="checkbox"
                  checked={!!draft.blue_green}
                  onChange={(e) => setDraft({ ...draft, blue_green: e.target.checked })}
                />
                Zero-downtime blue/green deploys (Dockerfile target + domain required)
              </label>
              <div className="flex justify-end">
                <Button variant="primary" disabled={saving} onClick={() => save('Settings saved')}>
                  {saving ? 'Saving…' : 'Save Settings'}
                </Button>
              </div>
            </div>
          </Panel>

          <Panel title="Danger zone" subtitle="Irreversible pipeline removal">
            <Callout
              tone="danger"
              title="Delete project pipeline"
              action={
                <Button size="sm" variant="danger" onClick={onRemove}>
                  <Trash2 className="h-3.5 w-3.5" /> Delete Pipeline
                </Button>
              }
            >
              Removes the pipeline config and history. Running containers stay up until explicitly removed in Resources.
            </Callout>
          </Panel>
        </div>
      )}
    </div>
  );
}
