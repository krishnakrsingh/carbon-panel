import { useEffect, useState } from 'react';
import {
  Area,
  AreaChart,
  ResponsiveContainer,
  Tooltip,
} from 'recharts';
import {
  ArrowRight,
  Bot,
  History,
  Pause,
  Play,
  Plus,
  Rocket,
  ShieldAlert,
  ShieldCheck,
  TerminalSquare,
} from 'lucide-react';
import { fmtBytes, fmtTime, fmtUptime, type PageId, type TelemetrySnapshot } from '../lib/api';
import {
  observabilityApi,
  type ActivityEvent,
  type OverviewProfile,
} from '../features/observability/api';
import {
  agentsApi,
  type McpApprovalRecord,
  type McpTokenRecord,
  type McpUndoSnapshot,
} from '../features/agents/api';
import {
  Badge,
  Button,
  Callout,
  EmptyState,
  PageHeader,
  Panel,
  StatTile,
  StatusDot,
} from '../components/UI';
import { OnboardingChecklist } from '../features/onboarding/OnboardingChecklist';

export interface HistoryPoint {
  time: string;
  cpu: number;
  mem: number;
  rx: number;
  tx: number;
}

function eventTone(event: ActivityEvent): 'ok' | 'err' | 'warn' | 'blue' | 'neutral' {
  const action = (event.action || '').toLowerCase();
  if (action.includes('denied') || event.status !== 'ok') return 'err';
  if (action.includes('approval.approved')) return 'blue';
  if (action.includes('approval') || action.includes('pause')) return 'warn';
  return 'ok';
}

export function OverviewPage({
  telemetry,
  history,
  onJump,
  pausedAll = false,
  onTogglePause,
  pendingApprovals = [],
}: {
  telemetry: TelemetrySnapshot | null;
  history: HistoryPoint[];
  onJump: (p: PageId) => void;
  pausedAll?: boolean;
  onTogglePause?: () => void;
  pendingApprovals?: McpApprovalRecord[];
}) {
  const [activity, setActivity] = useState<ActivityEvent[]>([]);
  const [tokens, setTokens] = useState<McpTokenRecord[]>([]);
  const [undos, setUndos] = useState<McpUndoSnapshot[]>([]);
  const [deployCount, setDeployCount] = useState<number>(0);
  const [profile, setProfile] = useState<OverviewProfile | null>(null);

  useEffect(() => {
    observabilityApi.getProfile().then(setProfile).catch(() => {});
  }, []);

  useEffect(() => {
    const load = () => {
      observabilityApi
        .listActivity()
        .then((d) => setActivity(Array.isArray(d) ? d.slice(0, 8) : []))
        .catch(() => {});
      agentsApi
        .listTokens()
        .then((d) => setTokens(Array.isArray(d) ? d : []))
        .catch(() => {});
      agentsApi
        .listUndos()
        .then((d) => setUndos(Array.isArray(d) ? d : []))
        .catch(() => {});
      observabilityApi
        .listDeploys()
        .then((d) => setDeployCount(Array.isArray(d) ? d.length : 0))
        .catch(() => {});
    };
    load();
    const id = setInterval(load, 8000);
    return () => clearInterval(id);
  }, []);

  const activeTokens = tokens.filter((t) => t.active);
  const memUsed = telemetry ? telemetry.memory.used_kb * 1024 : 0;
  const memTotal = telemetry ? telemetry.memory.total_kb * 1024 : 0;
  const memPct = memTotal ? Math.round((memUsed / memTotal) * 100) : 0;
  const rootDisk = telemetry?.disks?.find((d) => d.mount === '/') || telemetry?.disks?.[0];
  const diskPct = rootDisk && rootDisk.total_bytes
    ? Math.round((rootDisk.used_bytes / rootDisk.total_bytes) * 100)
    : 0;
  const spark = history.slice(-30);

  return (
    <div className="space-y-5">
      <OnboardingChecklist />

      <PageHeader
        title="Mission Control"
        meta={
          <Badge tone={pausedAll ? 'err' : 'ok'}>
            <StatusDot active={!pausedAll} danger={pausedAll} pulse={pausedAll} />
            {pausedAll ? 'Paused' : 'Active'}
          </Badge>
        }
        subtitle={
          telemetry
            ? `${telemetry.hostname} · ${telemetry.os_name.replace('GNU/Linux ', '')} · Up ${fmtUptime(telemetry.uptime_secs)}`
            : 'Observe, govern, and recover every agent action on this server.'
        }
        actions={
          <>
            {onTogglePause && (
              <Button size="sm" variant={pausedAll ? 'primary' : 'danger'} onClick={onTogglePause}>
                {pausedAll ? <Play className="h-3.5 w-3.5" /> : <Pause className="h-3.5 w-3.5" />}
                {pausedAll ? 'Resume Agents' : 'Pause All'}
              </Button>
            )}
            <Button size="sm" onClick={() => onJump('terminal')}>
              <TerminalSquare className="h-3.5 w-3.5" /> Terminal
            </Button>
            <Button size="sm" variant="primary" onClick={() => onJump('deploys')}>
              <Rocket className="h-3.5 w-3.5" /> New Project
            </Button>
          </>
        }
      />

      {/* Top governance strip */}
      <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <StatTile
          label="Agent access"
          value={pausedAll ? 'PAUSED' : 'ACTIVE'}
          hint={`${activeTokens.length} active token${activeTokens.length === 1 ? '' : 's'}`}
          tone={pausedAll ? 'err' : 'ok'}
          onClick={() => onJump('agents')}
        />
        <StatTile
          label="Pending approvals"
          value={pendingApprovals.length}
          hint={pendingApprovals.length > 0 ? 'Waiting for operator' : 'All requests cleared'}
          tone={pendingApprovals.length > 0 ? 'warn' : 'neutral'}
          onClick={() => onJump('agents')}
        />
        <StatTile
          label="Recovery snapshots"
          value={undos.length}
          hint={undos.length > 0 ? 'Ready for 1-click undo' : 'No snapshots yet'}
          tone={undos.length > 0 ? 'blue' : 'neutral'}
          onClick={() => onJump('recovery')}
        />
        <StatTile
          label="Projects"
          value={deployCount}
          hint="Managed deploy pipelines"
          tone="neutral"
          onClick={() => onJump('deploys')}
        />
      </div>

      {/* Onboarding hint (only when not dismissed) */}
      {profile && !profile.onboarding_done && (
        <Callout
          tone="info"
          title="Finish setting up Carbon"
          action={
            <Button
              size="sm"
              onClick={async () => {
                await observabilityApi.dismissOnboarding().catch(() => {});
                setProfile((p) => ({ ...(p || {}), onboarding_done: true }));
              }}
            >
              Dismiss
            </Button>
          }
        >
          <div className="mt-1.5 flex flex-wrap gap-2">
            <button
              type="button"
              onClick={() => onJump('tunnels')}
              className="rounded-[5px] border border-line bg-surface px-2.5 py-1 text-[12px] text-fg hover:bg-surface-hover"
            >
              1. Domain / HTTPS{' '}
              <span className="ml-1 font-mono text-[10.5px] text-fg-muted">
                {(profile.exposure_mode === 'tunnel' ? profile.cf_configured : profile.panel_https_configured)
                  ? 'done'
                  : 'setup →'}
              </span>
            </button>
            <button
              type="button"
              onClick={() => onJump('agents')}
              className="rounded-[5px] border border-line bg-surface px-2.5 py-1 text-[12px] text-fg hover:bg-surface-hover"
            >
              2. Pair an AI Agent{' '}
              <span className="ml-1 font-mono text-[10.5px] text-fg-muted">
                {activeTokens.length > 0 ? 'done' : 'connect →'}
              </span>
            </button>
            <button
              type="button"
              onClick={() => onJump('deploys')}
              className="rounded-[5px] border border-line bg-surface px-2.5 py-1 text-[12px] text-fg hover:bg-surface-hover"
            >
              3. Deploy a Project{' '}
              <span className="ml-1 font-mono text-[10.5px] text-fg-muted">
                {deployCount > 0 ? 'done' : 'deploy →'}
              </span>
            </button>
          </div>
        </Callout>
      )}

      {/* Main 2-column Mission Control grid */}
      <div className="grid grid-cols-1 gap-4 xl:grid-cols-12">
        {/* Left: Approvals + Live Activity */}
        <div className="space-y-4 xl:col-span-7">
          <Panel
            title="Approvals queue"
            subtitle="Privileged MCP calls pause here until you decide"
            actions={
              <Button size="sm" variant="ghost" onClick={() => onJump('agents')}>
                Open Agents <ArrowRight className="h-3.5 w-3.5" />
              </Button>
            }
            bodyClass={pendingApprovals.length > 0 ? 'divide-y divide-line p-0' : 'p-0'}
          >
            {pendingApprovals.length === 0 ? (
              <div className="flex items-center justify-between gap-3 px-4 py-5">
                <div className="flex items-center gap-3">
                  <div className="flex h-8 w-8 items-center justify-center rounded-[8px] border border-ok-border bg-ok-subtle text-ok">
                    <ShieldCheck className="h-4 w-4" />
                  </div>
                  <div>
                    <div className="text-[13px] font-medium text-fg">No pending approvals</div>
                    <p className="text-[12px] text-fg-muted">
                      {activeTokens.length > 0
                        ? `${activeTokens.length} paired agent token${activeTokens.length === 1 ? '' : 's'} operating within policy.`
                        : 'Pair Claude Code, Codex, OpenCode, or Cursor to start.'}
                    </p>
                  </div>
                </div>
                {activeTokens.length === 0 && (
                  <Button size="sm" variant="primary" onClick={() => onJump('agents')}>
                    <Plus className="h-3.5 w-3.5" /> Pair Agent
                  </Button>
                )}
              </div>
            ) : (
              pendingApprovals.slice(0, 4).map((a) => (
                <div key={a.id} className="flex flex-wrap items-center justify-between gap-3 px-4 py-3 hover:bg-surface-hover">
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <ShieldAlert className="h-3.5 w-3.5 shrink-0 text-warn" />
                      <span className="truncate font-mono text-[12.5px] font-semibold text-fg">{a.tool}</span>
                      <Badge tone="warn">pending</Badge>
                    </div>
                    <div className="mt-1 truncate font-mono text-[11.5px] text-fg-muted">
                      {a.token_name || 'agent'} · {a.detail || '(no payload detail)'}
                    </div>
                  </div>
                  <Button size="sm" variant="secondary" onClick={() => onJump('agents')}>
                    Review →
                  </Button>
                </div>
              ))
            )}
          </Panel>

          <Panel
            title="Agent & operator activity"
            subtitle="Recent hash-chained audit events"
            actions={
              <Button size="sm" variant="ghost" onClick={() => onJump('activity')}>
                Full audit <ArrowRight className="h-3.5 w-3.5" />
              </Button>
            }
            bodyClass="p-0"
          >
            {activity.length === 0 ? (
              <EmptyState
                icon={<Bot className="h-5 w-5" />}
                title="No activity yet"
                desc="Allowed, approved, and blocked calls will stream into this tamper-evident log."
              />
            ) : (
              <div className="divide-y divide-line">
                {activity.map((ev, i) => (
                  <div key={`${ev.ts}-${ev.action}-${i}`} className="flex items-start justify-between gap-3 px-4 py-2.5 text-[12px] hover:bg-surface-hover">
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <Badge tone={eventTone(ev)}>{ev.action}</Badge>
                        {ev.actor && (
                          <span className="font-mono text-[11px] text-fg-muted">{ev.actor}</span>
                        )}
                      </div>
                      <p className="mt-1 truncate font-mono text-[11.5px] text-fg-secondary">
                        {ev.detail}
                      </p>
                    </div>
                    <span className="shrink-0 font-mono text-[10.5px] text-fg-faint tabular-nums">
                      {fmtTime(ev.ts)}
                    </span>
                  </div>
                ))}
              </div>
            )}
          </Panel>
        </div>

        {/* Right: Recovery Readiness + Compact Server Vitals */}
        <div className="space-y-4 xl:col-span-5">
          <Panel
            title="Recovery readiness"
            subtitle="Latest reversible snapshots"
            actions={
              <Button size="sm" variant="ghost" onClick={() => onJump('recovery')}>
                Open Recovery <ArrowRight className="h-3.5 w-3.5" />
              </Button>
            }
            bodyClass="p-0"
          >
            {undos.length === 0 ? (
              <div className="px-4 py-5 text-[12.5px] text-fg-muted">
                No undo snapshots recorded yet. Mutating actions like <code className="font-mono text-fg">launch_app</code> and file edits capture rollback records automatically.
              </div>
            ) : (
              <div className="divide-y divide-line">
                {undos.slice(0, 4).map((u) => (
                  <button
                    key={u.id}
                    type="button"
                    onClick={() => onJump('recovery')}
                    className="flex w-full items-center justify-between gap-3 px-4 py-2.5 text-left transition-colors hover:bg-surface-hover"
                  >
                    <div className="flex min-w-0 items-center gap-2.5">
                      <History className="h-3.5 w-3.5 shrink-0 text-accent" />
                      <div className="min-w-0">
                        <div className="truncate text-[12.5px] font-medium text-fg">
                          {u.summary?.trim() || u.tool || 'Recorded action'}
                        </div>
                        <div className="truncate font-mono text-[11px] text-fg-muted">
                          {u.target_path || u.kind || 'snapshot'}
                        </div>
                      </div>
                    </div>
                    <Badge tone="blue">undo</Badge>
                  </button>
                ))}
              </div>
            )}
          </Panel>

          <Panel
            title="Host vitals"
            subtitle={telemetry ? `${telemetry.arch} · kernel ${telemetry.kernel}` : 'Connecting to telemetry…'}
            bodyClass="space-y-4 p-4"
          >
            <div className="grid grid-cols-3 gap-2">
              <div className="rounded-[8px] border border-line bg-surface-muted px-3 py-2">
                <div className="font-mono text-[10px] uppercase tracking-[0.06em] text-fg-muted">CPU</div>
                <div className="mt-1 font-mono text-[16px] font-semibold text-fg tabular-nums">
                  {telemetry ? `${Math.round(telemetry.cpu_percent)}%` : '—'}
                </div>
                <div className="font-mono text-[10.5px] text-fg-faint tabular-nums">
                  {telemetry ? `${telemetry.cpu_cores} cores` : ''}
                </div>
              </div>
              <div className="rounded-[8px] border border-line bg-surface-muted px-3 py-2">
                <div className="font-mono text-[10px] uppercase tracking-[0.06em] text-fg-muted">RAM</div>
                <div className="mt-1 font-mono text-[16px] font-semibold text-fg tabular-nums">
                  {telemetry ? `${memPct}%` : '—'}
                </div>
                <div className="font-mono text-[10.5px] text-fg-faint tabular-nums">
                  {telemetry ? fmtBytes(memUsed) : ''}
                </div>
              </div>
              <div className="rounded-[8px] border border-line bg-surface-muted px-3 py-2">
                <div className="font-mono text-[10px] uppercase tracking-[0.06em] text-fg-muted">Disk</div>
                <div className="mt-1 font-mono text-[16px] font-semibold text-fg tabular-nums">
                  {rootDisk ? `${diskPct}%` : '—'}
                </div>
                <div className="font-mono text-[10.5px] text-fg-faint tabular-nums">
                  {rootDisk ? fmtBytes(rootDisk.free_bytes) + ' free' : ''}
                </div>
              </div>
            </div>

            {spark.length > 1 && (
              <div className="h-24 w-full rounded-[8px] border border-line bg-surface-muted px-1 pt-2">
                <ResponsiveContainer width="100%" height="100%">
                  <AreaChart data={spark}>
                    <defs>
                      <linearGradient id="cpuGrad" x1="0" y1="0" x2="0" y2="1">
                        <stop offset="5%" stopColor="var(--c-accent)" stopOpacity={0.28} />
                        <stop offset="95%" stopColor="var(--c-accent)" stopOpacity={0} />
                      </linearGradient>
                    </defs>
                    <Tooltip
                      contentStyle={{
                        backgroundColor: 'var(--c-surface)',
                        border: '1px solid var(--c-border)',
                        borderRadius: '6px',
                        fontSize: '11px',
                        color: 'var(--c-text)',
                      }}
                    />
                    <Area
                      type="monotone"
                      dataKey="cpu"
                      stroke="var(--c-accent)"
                      strokeWidth={1.5}
                      fill="url(#cpuGrad)"
                      isAnimationActive={false}
                    />
                  </AreaChart>
                </ResponsiveContainer>
              </div>
            )}

            <div className="flex flex-wrap gap-2 border-t border-line pt-3">
              <Button size="sm" onClick={() => onJump('containers')}>Resources</Button>
              <Button size="sm" onClick={() => onJump('backups')}>Backups</Button>
              <Button size="sm" onClick={() => onJump('security')}>Security Center</Button>
            </div>
          </Panel>
        </div>
      </div>
    </div>
  );
}
