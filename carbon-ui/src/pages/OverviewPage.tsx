import { useEffect, useMemo, useState } from 'react';
import {
  Area,
  AreaChart,
  CartesianGrid,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from 'recharts';
import {
  ArrowDown,
  ArrowRight,
  ArrowUp,
  Bot,
  Cpu,
  History,
  Plus,
  Rocket,
  ShieldAlert,
  TerminalSquare,
} from 'lucide-react';
import { fmtBytes, fmtTime, fmtUptime, type PageId, type TelemetrySnapshot } from '../lib/api';
import {
  observabilityApi,
  type ActivityEvent,
  type OverviewContainer,
  type OverviewProcess,
  type OverviewService,
  type TelemetryHistoryPoint,
} from '../features/observability/api';
import {
  agentsApi,
  type McpApprovalRecord,
  type McpTokenRecord,
  type McpUndoSnapshot,
} from '../features/agents/api';
import { backupsApi } from '../features/backups/api';
import {
  Badge,
  Button,
  EmptyState,
  Panel,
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

type ChartMetric = 'cpu' | 'mem' | 'net';

function eventTone(event: ActivityEvent): 'ok' | 'err' | 'warn' | 'blue' | 'neutral' {
  const action = (event.action || '').toLowerCase();
  if (action.includes('denied') || event.status !== 'ok') return 'err';
  if (action.includes('approval.approved')) return 'blue';
  if (action.includes('approval') || action.includes('pause')) return 'warn';
  return 'ok';
}

function MeterBar({ pct, tone = 'accent' }: { pct: number; tone?: 'accent' | 'ok' | 'warn' | 'danger' }) {
  const clamped = Math.max(0, Math.min(100, pct));
  const color =
    tone === 'danger'
      ? 'bg-danger'
      : tone === 'warn'
        ? 'bg-warn'
        : tone === 'ok'
          ? 'bg-ok'
          : 'bg-accent';
  return (
    <div className="h-1 w-full overflow-hidden rounded-full bg-surface-active">
      <div
        className={`h-full rounded-full transition-[width] duration-300 ${color}`}
        style={{ width: `${clamped}%` }}
      />
    </div>
  );
}

function meterTone(pct: number): 'accent' | 'warn' | 'danger' {
  if (pct >= 90) return 'danger';
  if (pct >= 75) return 'warn';
  return 'accent';
}

export function OverviewPage({
  telemetry,
  history,
  onJump,
  pausedAll = false,
  pendingApprovals = [],
}: {
  telemetry: TelemetrySnapshot | null;
  history: HistoryPoint[];
  onJump: (p: PageId) => void;
  pausedAll?: boolean;
  onTogglePause?: () => void;
  pendingApprovals?: McpApprovalRecord[];
}) {
  const [win, setWin] = useState<30 | 150>(30);
  const [rangeH, setRangeH] = useState(0); // 0 = live SSE window; >0 = persisted hours
  const [histPoints, setHistPoints] = useState<HistoryPoint[]>([]);
  const [chartMetric, setChartMetric] = useState<ChartMetric>('cpu');

  const [activity, setActivity] = useState<ActivityEvent[]>([]);
  const [tokens, setTokens] = useState<McpTokenRecord[]>([]);
  const [undos, setUndos] = useState<McpUndoSnapshot[]>([]);
  const [deployCount, setDeployCount] = useState(0);
  const [sitesCount, setSitesCount] = useState(0);
  const [backupsCount, setBackupsCount] = useState(0);
  const [containers, setContainers] = useState<OverviewContainer[]>([]);
  const [services, setServices] = useState<OverviewService[]>([]);
  const [procs, setProcs] = useState<OverviewProcess[]>([]);

  useEffect(() => {
    if (!rangeH) return;
    observabilityApi
      .getTelemetryHistory(rangeH, 300)
      .then((d) => {
        const pts: TelemetryHistoryPoint[] = d.points || [];
        setHistPoints(
          pts.map((p, i) => {
            const prev = pts[i - 1];
            const dt = prev ? Math.max(p.ts - prev.ts, 1) : 0;
            return {
              time: new Date(p.ts * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }),
              cpu: Math.round(p.cpu * 10) / 10,
              mem: p.mem_total_kb ? Math.round((p.mem_used_kb / p.mem_total_kb) * 1000) / 10 : 0,
              rx: prev ? Math.max(0, (p.rx - prev.rx) / dt) : 0,
              tx: prev ? Math.max(0, (p.tx - prev.tx) / dt) : 0,
            };
          }),
        );
      })
      .catch(() => setHistPoints([]));
  }, [rangeH]);

  useEffect(() => {
    const load = () => {
      observabilityApi.listActivity().then((d) => setActivity(Array.isArray(d) ? d.slice(0, 6) : [])).catch(() => {});
      agentsApi.listTokens().then((d) => setTokens(Array.isArray(d) ? d : [])).catch(() => {});
      agentsApi.listUndos().then((d) => setUndos(Array.isArray(d) ? d : [])).catch(() => {});
      observabilityApi.listDeploys().then((d) => setDeployCount(Array.isArray(d) ? d.length : 0)).catch(() => {});
      observabilityApi.listSites().then((d) => setSitesCount(Array.isArray(d?.sites) ? d.sites.length : 0)).catch(() => {});
      backupsApi.list().then((d) => setBackupsCount(Array.isArray(d) ? d.length : 0)).catch(() => {});
      observabilityApi.listContainers().then((d) => setContainers(Array.isArray(d) ? d : [])).catch(() => {});
      observabilityApi.listServices().then((d) => setServices(Array.isArray(d) ? d : [])).catch(() => {});
      observabilityApi.listTopProcesses().then((d) => setProcs(Array.isArray(d?.processes) ? d.processes : [])).catch(() => {});
    };
    load();
    const id = setInterval(load, 8000);
    return () => clearInterval(id);
  }, []);

  const chartData = useMemo(
    () => (rangeH ? histPoints : history.slice(-win)),
    [rangeH, histPoints, history, win],
  );
  const latestNet = chartData[chartData.length - 1] || history[history.length - 1] || { rx: 0, tx: 0 };

  const activeTokens = tokens.filter((t) => t.active).length;
  const runningCt = containers.filter((c) => c.State === 'running').length;
  const activeSvc = services.filter((s) => s.active === 'active').length;

  const cpuPct = telemetry ? Math.round(telemetry.cpu_percent) : 0;
  const memUsed = telemetry ? telemetry.memory.used_kb * 1024 : 0;
  const memTotal = telemetry ? telemetry.memory.total_kb * 1024 : 0;
  const memPct = memTotal ? Math.round((memUsed / memTotal) * 100) : 0;
  const rootDisk = telemetry?.disks?.find((d) => d.mount === '/') || telemetry?.disks?.[0];
  const diskPct = rootDisk && rootDisk.total_bytes
    ? Math.round((rootDisk.used_bytes / rootDisk.total_bytes) * 100)
    : 0;

  const fleetCounters: Array<{
    label: string;
    value: string | number;
    page: PageId;
    tone?: 'ok' | 'warn' | 'err' | 'blue' | 'neutral';
  }> = [
    {
      label: 'Agents',
      value: pausedAll ? 'Paused' : activeTokens,
      page: 'agents',
      tone: pausedAll ? 'err' : activeTokens > 0 ? 'ok' : 'neutral',
    },
    {
      label: 'Approvals',
      value: pendingApprovals.length,
      page: 'agents',
      tone: pendingApprovals.length > 0 ? 'warn' : 'neutral',
    },
    { label: 'Projects', value: deployCount, page: 'deploys' },
    { label: 'Containers', value: `${runningCt}/${containers.length}`, page: 'containers', tone: runningCt > 0 ? 'ok' : 'neutral' },
    { label: 'Sites', value: sitesCount, page: 'sites' },
    { label: 'Backups', value: backupsCount, page: 'backups' },
    { label: 'Snapshots', value: undos.length, page: 'recovery', tone: undos.length > 0 ? 'blue' : 'neutral' },
    { label: 'Services', value: `${activeSvc}/${services.length}`, page: 'services' },
  ];

  const subtitle = telemetry
    ? [
        telemetry.hostname,
        telemetry.os_name.replace('GNU/Linux ', ''),
        `Up ${fmtUptime(telemetry.uptime_secs)}`,
        `Load ${telemetry.load.one.toFixed(2)} ${telemetry.load.five.toFixed(2)} ${telemetry.load.fifteen.toFixed(2)}`,
        telemetry.cpu_temp_mc != null ? `${(telemetry.cpu_temp_mc / 1000).toFixed(0)}°C` : null,
      ]
        .filter(Boolean)
        .join(' · ')
    : 'Connecting to live telemetry stream…';

  return (
    <div className="space-y-3.5">
      {/* Single compact host + actions bar (no duplicate "Home" heading) */}
      <div className="flex flex-wrap items-center justify-between gap-2 pb-0.5">
        <p className="truncate font-mono text-[11.5px] text-fg-muted">{subtitle}</p>
        <div className="flex shrink-0 items-center gap-1.5">
          <Button size="sm" variant="secondary" onClick={() => onJump('terminal')}>
            <TerminalSquare className="h-3.5 w-3.5" /> Terminal
          </Button>
          <Button size="sm" variant="primary" onClick={() => onJump('deploys')}>
            <Rocket className="h-3.5 w-3.5" /> New Project
          </Button>
        </div>
      </div>

      {/* Sleek compact onboarding strip (hidden once dismissed) */}
      <OnboardingChecklist />

      {/* Live system telemetry strip (4 borderless tonal cards) */}
      <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <div className="rounded-xl bg-surface px-4 py-3.5">
          <div className="flex items-center justify-between text-[11.5px] font-medium text-fg-muted">
            <span>CPU</span>
            <span className="font-mono text-[11px] text-fg-faint tabular-nums">
              {telemetry ? `${telemetry.cpu_cores} cores` : '—'}
            </span>
          </div>
          <div className="mt-1.5 flex items-baseline justify-between gap-2">
            <span className="text-[24px] font-semibold leading-none tracking-[-0.03em] text-fg tabular-nums">
              {telemetry ? `${cpuPct}%` : '—'}
            </span>
            {telemetry?.cpu_freq_khz ? (
              <span className="font-mono text-[11px] text-fg-faint tabular-nums">
                {(telemetry.cpu_freq_khz / 1_000_000).toFixed(2)} GHz
              </span>
            ) : null}
          </div>
          <div className="mt-3">
            <MeterBar pct={cpuPct} tone={meterTone(cpuPct)} />
          </div>
        </div>

        <div className="rounded-xl bg-surface px-4 py-3.5">
          <div className="flex items-center justify-between text-[11.5px] font-medium text-fg-muted">
            <span>Memory</span>
            <span className="font-mono text-[11px] text-fg-faint tabular-nums">
              {telemetry ? fmtBytes(memTotal) : '—'}
            </span>
          </div>
          <div className="mt-1.5 flex items-baseline justify-between gap-2">
            <span className="text-[24px] font-semibold leading-none tracking-[-0.03em] text-fg tabular-nums">
              {telemetry ? `${memPct}%` : '—'}
            </span>
            <span className="font-mono text-[11px] text-fg-faint tabular-nums">
              {telemetry ? `${fmtBytes(memUsed)} used` : ''}
            </span>
          </div>
          <div className="mt-3">
            <MeterBar pct={memPct} tone={meterTone(memPct)} />
          </div>
        </div>

        <div className="rounded-xl bg-surface px-4 py-3.5">
          <div className="flex items-center justify-between text-[11.5px] font-medium text-fg-muted">
            <span>Disk {rootDisk?.mount || '/'}</span>
            <span className="font-mono text-[11px] text-fg-faint tabular-nums">
              {rootDisk ? fmtBytes(rootDisk.total_bytes) : '—'}
            </span>
          </div>
          <div className="mt-1.5 flex items-baseline justify-between gap-2">
            <span className="text-[24px] font-semibold leading-none tracking-[-0.03em] text-fg tabular-nums">
              {rootDisk ? `${diskPct}%` : '—'}
            </span>
            <span className="font-mono text-[11px] text-fg-faint tabular-nums">
              {rootDisk ? `${fmtBytes(rootDisk.free_bytes)} free` : ''}
            </span>
          </div>
          <div className="mt-3">
            <MeterBar pct={diskPct} tone={meterTone(diskPct)} />
          </div>
        </div>

        <div className="rounded-xl bg-surface px-4 py-3.5">
          <div className="flex items-center justify-between text-[11.5px] font-medium text-fg-muted">
            <span>Network</span>
            <span className="font-mono text-[11px] text-fg-faint">
              {telemetry?.wireless_iface || 'live'}
            </span>
          </div>
          <div className="mt-1.5 space-y-1">
            <div className="flex items-center justify-between font-mono text-[13px] text-fg tabular-nums">
              <span className="inline-flex items-center gap-1 text-fg-muted">
                <ArrowDown className="h-3 w-3 text-ok" /> Rx
              </span>
              <span>{fmtBytes(latestNet.rx)}/s</span>
            </div>
            <div className="flex items-center justify-between font-mono text-[13px] text-fg tabular-nums">
              <span className="inline-flex items-center gap-1 text-fg-muted">
                <ArrowUp className="h-3 w-3 text-accent" /> Tx
              </span>
              <span>{fmtBytes(latestNet.tx)}/s</span>
            </div>
          </div>
        </div>
      </div>

      {/* Compact fleet & control strip (8 clickable real counters) */}
      <div className="grid grid-cols-2 gap-2 sm:grid-cols-4 xl:grid-cols-8">
        {fleetCounters.map((c) => {
          const valClass =
            c.tone === 'ok'
              ? 'text-ok'
              : c.tone === 'warn'
                ? 'text-warn'
                : c.tone === 'err'
                  ? 'text-danger'
                  : c.tone === 'blue'
                    ? 'text-accent'
                    : 'text-fg';
          return (
            <button
              key={c.label}
              type="button"
              onClick={() => onJump(c.page)}
              className="rounded-xl bg-surface px-3.5 py-2.5 text-left transition-colors hover:bg-surface-hover"
            >
              <div className="text-[11px] font-medium text-fg-muted">{c.label}</div>
              <div className={`mt-1 font-mono text-[15px] font-semibold tabular-nums ${valClass}`}>
                {c.value}
              </div>
            </button>
          );
        })}
      </div>

      {/* Conditional approval queue (only takes space when something is waiting) */}
      {pendingApprovals.length > 0 && (
        <Panel
          title="Needs your approval"
          subtitle="Agent calls paused until you allow or deny"
          actions={
            <Button size="sm" variant="ghost" onClick={() => onJump('agents')}>
              Review all <ArrowRight className="h-3.5 w-3.5" />
            </Button>
          }
          bodyClass="space-y-1.5 px-3 pb-3 pt-1"
        >
          {pendingApprovals.slice(0, 4).map((a) => (
            <div
              key={a.id}
              className="flex flex-wrap items-center justify-between gap-3 rounded-lg bg-surface-muted px-3.5 py-2.5"
            >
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
                Review
              </Button>
            </div>
          ))}
        </Panel>
      )}

      {/* Telemetry chart + Key Services */}
      <div className="grid grid-cols-1 gap-4 xl:grid-cols-12">
        <Panel
          className="xl:col-span-8"
          title="Performance"
          subtitle={rangeH ? `Last ${rangeH === 1 ? '1 hour' : rangeH === 24 ? '24 hours' : '7 days'}` : win === 30 ? 'Live 1m window' : 'Live 5m window'}
          actions={
            <div className="flex flex-wrap items-center gap-2">
              <div className="inline-flex rounded-lg bg-surface-muted p-0.5">
                {([
                  ['cpu', 'CPU'],
                  ['mem', 'RAM'],
                  ['net', 'Net'],
                ] as const).map(([id, label]) => (
                  <button
                    key={id}
                    type="button"
                    onClick={() => setChartMetric(id)}
                    className={`rounded-md px-2.5 py-1 text-[11.5px] font-medium transition-colors ${
                      chartMetric === id ? 'bg-surface-active text-fg' : 'text-fg-muted hover:text-fg'
                    }`}
                  >
                    {label}
                  </button>
                ))}
              </div>
              <div className="inline-flex rounded-lg bg-surface-muted p-0.5">
                {([30, 150] as const).map((w) => (
                  <button
                    key={w}
                    type="button"
                    onClick={() => { setWin(w); setRangeH(0); }}
                    className={`rounded-md px-2 py-1 font-mono text-[10.5px] font-medium transition-colors ${
                      rangeH === 0 && win === w ? 'bg-surface-active text-fg' : 'text-fg-muted hover:text-fg'
                    }`}
                  >
                    {w === 30 ? '1m' : '5m'}
                  </button>
                ))}
                {([1, 24, 168] as const).map((h) => (
                  <button
                    key={h}
                    type="button"
                    onClick={() => setRangeH(h)}
                    className={`rounded-md px-2 py-1 font-mono text-[10.5px] font-medium transition-colors ${
                      rangeH === h ? 'bg-surface-active text-fg' : 'text-fg-muted hover:text-fg'
                    }`}
                  >
                    {h === 1 ? '1h' : h === 24 ? '24h' : '7d'}
                  </button>
                ))}
              </div>
            </div>
          }
          bodyClass="px-2 pb-3 pt-2"
        >
          <div className="h-[210px] w-full">
            {chartData.length < 2 ? (
              <div className="flex h-full items-center justify-center text-[12.5px] text-fg-muted">
                Collecting live samples…
              </div>
            ) : (
              <ResponsiveContainer width="100%" height="100%">
                <AreaChart data={chartData} margin={{ top: 8, right: 12, left: -12, bottom: 0 }}>
                  <defs>
                    <linearGradient id="perfPrimary" x1="0" y1="0" x2="0" y2="1">
                      <stop offset="5%" stopColor="var(--c-accent)" stopOpacity={0.28} />
                      <stop offset="95%" stopColor="var(--c-accent)" stopOpacity={0} />
                    </linearGradient>
                    <linearGradient id="perfSecondary" x1="0" y1="0" x2="0" y2="1">
                      <stop offset="5%" stopColor="var(--c-ok)" stopOpacity={0.24} />
                      <stop offset="95%" stopColor="var(--c-ok)" stopOpacity={0} />
                    </linearGradient>
                  </defs>
                  <CartesianGrid stroke="var(--c-border-subtle)" vertical={false} />
                  <XAxis
                    dataKey="time"
                    tick={{ fill: 'var(--c-text-faint)', fontSize: 10 }}
                    axisLine={false}
                    tickLine={false}
                    minTickGap={28}
                  />
                  <YAxis
                    tick={{ fill: 'var(--c-text-faint)', fontSize: 10 }}
                    axisLine={false}
                    tickLine={false}
                    domain={chartMetric === 'net' ? ['auto', 'auto'] : [0, 100]}
                    tickFormatter={(v) => (chartMetric === 'net' ? fmtBytes(Number(v)) : `${v}%`)}
                  />
                  <Tooltip
                    contentStyle={{
                      backgroundColor: 'var(--c-surface-muted)',
                      border: 'none',
                      borderRadius: '8px',
                      fontSize: '11.5px',
                      color: 'var(--c-text)',
                      boxShadow: '0 10px 28px rgba(0,0,0,0.4)',
                    }}
                    formatter={(value: unknown, name: string) => [
                      chartMetric === 'net' ? `${fmtBytes(Number(value))}/s` : `${Number(value).toFixed(1)}%`,
                      name === 'rx' ? 'Download' : name === 'tx' ? 'Upload' : name.toUpperCase(),
                    ]}
                  />
                  {chartMetric === 'net' ? (
                    <>
                      <Area
                        type="monotone"
                        dataKey="rx"
                        stroke="var(--c-ok)"
                        strokeWidth={1.75}
                        fill="url(#perfSecondary)"
                        isAnimationActive={false}
                      />
                      <Area
                        type="monotone"
                        dataKey="tx"
                        stroke="var(--c-accent)"
                        strokeWidth={1.75}
                        fill="url(#perfPrimary)"
                        isAnimationActive={false}
                      />
                    </>
                  ) : (
                    <Area
                      type="monotone"
                      dataKey={chartMetric}
                      stroke={chartMetric === 'mem' ? 'var(--c-ok)' : 'var(--c-accent)'}
                      strokeWidth={1.75}
                      fill={chartMetric === 'mem' ? 'url(#perfSecondary)' : 'url(#perfPrimary)'}
                      isAnimationActive={false}
                    />
                  )}
                </AreaChart>
              </ResponsiveContainer>
            )}
          </div>
        </Panel>

        <Panel
          className="xl:col-span-4"
          title="Top processes"
          subtitle="Highest CPU consumers"
          actions={
            <Button size="sm" variant="ghost" onClick={() => onJump('processes')}>
              All <ArrowRight className="h-3.5 w-3.5" />
            </Button>
          }
          bodyClass="px-2 pb-2 pt-1"
        >
          {procs.length === 0 ? (
            <EmptyState
              icon={<Cpu className="h-5 w-5" />}
              title="No process data"
              desc="Process telemetry will appear once the host reports metrics."
            />
          ) : (
            <div className="space-y-0.5">
              {procs.slice(0, 5).map((p) => (
                <div
                  key={p.pid}
                  className="flex items-center justify-between gap-3 rounded-lg px-3 py-2 text-[12px] hover:bg-surface-hover"
                >
                  <div className="min-w-0 flex-1">
                    <div className="truncate font-mono font-medium text-fg">{p.comm}</div>
                    <div className="font-mono text-[10.5px] text-fg-faint tabular-nums">
                      pid {p.pid}{p.user ? ` · ${p.user}` : ''}
                    </div>
                  </div>
                  <div className="shrink-0 text-right font-mono tabular-nums">
                    <div className="text-[12px] font-semibold text-fg">{p.cpu.toFixed(1)}%</div>
                    <div className="text-[10.5px] text-fg-faint">{fmtBytes(p.rss_kb * 1024)}</div>
                  </div>
                </div>
              ))}
            </div>
          )}
        </Panel>
      </div>

      {/* Operational bottom grid: Activity · Recovery · Services */}
      <div className="grid grid-cols-1 gap-4 xl:grid-cols-12">
        <Panel
          className="xl:col-span-5"
          title="Recent activity"
          subtitle="Hash-chained audit stream"
          actions={
            <Button size="sm" variant="ghost" onClick={() => onJump('activity')}>
              View all <ArrowRight className="h-3.5 w-3.5" />
            </Button>
          }
          bodyClass="px-2 pb-2 pt-1"
        >
          {activity.length === 0 ? (
            <EmptyState
              icon={<Bot className="h-5 w-5" />}
              title="No activity yet"
              desc="Allowed, approved, and blocked calls appear here."
              action={
                activeTokens === 0 ? (
                  <Button size="sm" variant="primary" onClick={() => onJump('agents')}>
                    <Plus className="h-3.5 w-3.5" /> Pair Agent
                  </Button>
                ) : undefined
              }
            />
          ) : (
            <div className="space-y-0.5">
              {activity.map((ev, i) => (
                <div
                  key={`${ev.ts}-${ev.action}-${i}`}
                  className="flex items-start justify-between gap-3 rounded-lg px-3 py-2 text-[12px] hover:bg-surface-hover"
                >
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <Badge tone={eventTone(ev)}>{ev.action}</Badge>
                      {ev.actor && (
                        <span className="font-mono text-[10.5px] text-fg-muted">{ev.actor}</span>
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

        <Panel
          className="xl:col-span-4"
          title="Recovery"
          subtitle="Reversible agent actions"
          actions={
            <Button size="sm" variant="ghost" onClick={() => onJump('recovery')}>
              Open <ArrowRight className="h-3.5 w-3.5" />
            </Button>
          }
          bodyClass="px-2 pb-2 pt-1"
        >
          {undos.length === 0 ? (
            <div className="px-3 py-8 text-center text-[12.5px] text-fg-muted">
              No snapshots yet. Mutating actions record rollback points automatically.
            </div>
          ) : (
            <div className="space-y-0.5">
              {undos.slice(0, 5).map((u) => (
                <button
                  key={u.id}
                  type="button"
                  onClick={() => onJump('recovery')}
                  className="flex w-full items-center justify-between gap-3 rounded-lg px-3 py-2 text-left transition-colors hover:bg-surface-hover"
                >
                  <div className="flex min-w-0 items-center gap-2.5">
                    <History className="h-3.5 w-3.5 shrink-0 text-accent" />
                    <div className="min-w-0">
                      <div className="truncate text-[12px] font-medium text-fg">
                        {u.summary?.trim() || u.tool || 'Recorded action'}
                      </div>
                      <div className="truncate font-mono text-[10.5px] text-fg-muted">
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
          className="xl:col-span-3"
          title="Services"
          subtitle={`${activeSvc} of ${services.length} active`}
          actions={
            <Button size="sm" variant="ghost" onClick={() => onJump('services')}>
              All <ArrowRight className="h-3.5 w-3.5" />
            </Button>
          }
          bodyClass="px-2 pb-2 pt-1"
        >
          {services.length === 0 ? (
            <div className="px-3 py-8 text-center text-[12.5px] text-fg-muted">
              No systemd services reported.
            </div>
          ) : (
            <div className="space-y-0.5">
              {services.slice(0, 6).map((s) => (
                <div
                  key={s.name}
                  className="flex items-center justify-between gap-2 rounded-lg px-3 py-1.5 text-[12px] hover:bg-surface-hover"
                >
                  <span className="truncate font-mono text-fg-secondary">{s.name}</span>
                  <span className="inline-flex shrink-0 items-center gap-1.5 text-[11px] text-fg-muted">
                    <StatusDot active={s.active === 'active'} />
                    {s.active}
                  </span>
                </div>
              ))}
            </div>
          )}
        </Panel>
      </div>
    </div>
  );
}
