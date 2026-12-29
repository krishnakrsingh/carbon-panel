import React, { useEffect, useState } from 'react';
import {
  Area,
  AreaChart,
  CartesianGrid,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from 'recharts';
import { ArrowUpRight, Pin, Plus, Rocket, TerminalSquare, X } from 'lucide-react';
import { fmtBytes, fmtUptime, type PageId, type TelemetrySnapshot } from '../lib/api';
import {
  observabilityApi,
  type ActivityEvent,
  type OverviewContainer,
  type OverviewProcess,
  type OverviewProfile,
  type OverviewService,
  type TelemetryHistoryPoint,
} from '../features/observability/api';
import { Button, Panel, StatusDot } from '../components/UI';

const PINNABLE_PAGES: Array<{ id: PageId; label: string }> = [
  { id: 'sites', label: 'Websites' },
  { id: 'apps', label: 'App Store' },
  { id: 'containers', label: 'Containers' },
  { id: 'databases', label: 'Databases' },
  { id: 'deploys', label: 'Deployments' },
  { id: 'tunnels', label: 'Tunnels' },
  { id: 'monitors', label: 'Monitors' },
  { id: 'security', label: 'Security' },
  { id: 'files', label: 'Files' },
  { id: 'backups', label: 'Backups' },
  { id: 'terminal', label: 'Terminal' },
  { id: 'cron', label: 'Cron Jobs' },
  { id: 'settings', label: 'Settings' },
];

const DEFAULT_PINS: PageId[] = ['apps', 'containers', 'databases', 'deploys'];

export interface HistoryPoint {
  time: string;
  cpu: number;
  mem: number;
  rx: number;
  tx: number;
}

export function OverviewPage({
  telemetry,
  history,
  onJump,
}: {
  telemetry: TelemetrySnapshot | null;
  history: HistoryPoint[];
  onJump: (p: PageId) => void;
}) {
  const [win, setWin] = useState<30 | 150>(30);
  const [rangeH, setRangeH] = useState(0); // 0 = live SSE window; >0 = persisted history hours
  const [histPoints, setHistPoints] = useState<HistoryPoint[]>([]);

  useEffect(() => {
    if (!rangeH) return;
    observabilityApi.getTelemetryHistory(rangeH, 300)
      .then((d) => {
        const pts: TelemetryHistoryPoint[] = d.points || [];
        setHistPoints(pts.map((p, i) => {
          const prev = pts[i - 1];
          const dt = prev ? Math.max(p.ts - prev.ts, 1) : 0;
          return {
            time: new Date(p.ts * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }),
            cpu: p.cpu,
            mem: p.mem_total_kb ? (p.mem_used_kb / p.mem_total_kb) * 100 : 0,
            rx: prev ? Math.max(0, (p.rx - prev.rx) / dt) : 0,
            tx: prev ? Math.max(0, (p.tx - prev.tx) / dt) : 0,
          };
        }));
      })
      .catch(() => setHistPoints([]));
  }, [rangeH]);
  const [containers, setContainers] = useState<OverviewContainer[]>([]);
  const [services, setServices] = useState<OverviewService[]>([]);
  const [procs, setProcs] = useState<OverviewProcess[]>([]);
  const [activity, setActivity] = useState<ActivityEvent[]>([]);
  const [profile, setProfile] = useState<OverviewProfile | null>(null);
  const [hasAgent, setHasAgent] = useState(false);
  const [hasProject, setHasProject] = useState(false);
  const [pins, setPins] = useState<PageId[]>(() => {
    try {
      const raw = localStorage.getItem('carbon_dashboard_pins');
      if (raw) {
        const parsed = JSON.parse(raw);
        if (Array.isArray(parsed)) return parsed;
      }
    } catch {}
    return DEFAULT_PINS;
  });
  const [pinMenuOpen, setPinMenuOpen] = useState(false);

  const togglePin = (id: PageId) => {
    setPins((prev) => {
      const next = prev.includes(id) ? prev.filter((p) => p !== id) : [...prev, id];
      try { localStorage.setItem('carbon_dashboard_pins', JSON.stringify(next)); } catch {}
      return next;
    });
  };

  useEffect(() => {
    observabilityApi.getProfile().then(setProfile).catch(() => {});
    observabilityApi.listMcpTokens().then((d) => setHasAgent(Array.isArray(d) && d.some((t) => t.active))).catch(() => {});
    Promise.all([
      observabilityApi.listDeploys().catch(() => []),
      observabilityApi.listSites().catch(() => ({ sites: [] })),
    ]).then(([deps, s]) => setHasProject((deps?.length || 0) > 0 || (s?.sites?.length || 0) > 0));
  }, []);

  useEffect(() => {
    const load = () => {
      observabilityApi.listContainers().then((d) => setContainers(Array.isArray(d) ? d : [])).catch(() => {});
      observabilityApi.listServices().then((d) => setServices(Array.isArray(d) ? d : [])).catch(() => {});
      observabilityApi.listTopProcesses().then((d) => setProcs(d.processes || [])).catch(() => {});
      observabilityApi.listActivity().then((d) => setActivity(Array.isArray(d) ? d.slice(0, 5) : [])).catch(() => {});
    };
    load();
    const id = setInterval(load, 8000);
    return () => clearInterval(id);
  }, []);

  const chartData = rangeH ? histPoints : history.slice(-win);
  const runningCt = containers.filter((c) => c.State === 'running').length;
  const activeSvc = services.filter((s) => s.active === 'active').length;
  const svcMap = Object.fromEntries(services.map((s) => [s.name, s.active]));

  const memUsed = telemetry ? telemetry.memory.used_kb * 1024 : 0;
  const memTotal = telemetry ? telemetry.memory.total_kb * 1024 : 0;
  const memPct = memTotal ? (memUsed / memTotal) * 100 : 0;
  const latestNet = chartData[chartData.length - 1] || history[history.length - 1] || { rx: 0, tx: 0 };

  return (
    <div>
      {/* Node Header */}
      <div className="mb-4 flex flex-wrap items-end justify-between gap-3 border-b border-[#ebebeb] pb-3.5">
        <div>
          <div className="flex items-center gap-2.5">
            <StatusDot active />
            <h1 className="text-[20px] font-semibold tracking-[-0.03em] text-[#171717]">
              {telemetry?.hostname || 'Connecting…'}
            </h1>
            {telemetry?.cpu_temp_mc != null && (
              <span className="rounded-full border border-[#ebebeb] bg-white px-2 py-0.5 font-mono text-[11px] text-[#4d4d4d]">
                {(telemetry.cpu_temp_mc / 1000).toFixed(1)}°C
              </span>
            )}
          </div>
          <p className="mt-1 font-mono text-[12px] text-[#8f8f8f]">
            {telemetry
              ? `${telemetry.os_name.replace('GNU/Linux ', '')} · ${telemetry.arch} · Up ${fmtUptime(telemetry.uptime_secs)} · ${telemetry.wireless_iface || 'eth0'}`
              : 'Waiting for live telemetry stream…'}
          </p>
        </div>
        <div className="flex items-center gap-2">
          <div className="inline-flex rounded-[6px] border border-[#ebebeb] bg-white p-0.5">
            {([30, 150] as const).map((w) => (
              <button
                key={w}
                onClick={() => { setWin(w); setRangeH(0); }}
                className={`rounded-[4px] px-2.5 py-1 font-mono text-[11.5px] font-medium transition-colors ${
                  rangeH === 0 && win === w ? 'bg-[#171717] text-white' : 'text-[#8f8f8f] hover:text-[#171717]'
                }`}
              >
                {w === 30 ? '1m' : '5m'}
              </button>
            ))}
            {([1, 24, 168] as const).map((h) => (
              <button
                key={h}
                onClick={() => setRangeH(h)}
                className={`rounded-[4px] px-2.5 py-1 font-mono text-[11.5px] font-medium transition-colors ${
                  rangeH === h ? 'bg-[#171717] text-white' : 'text-[#8f8f8f] hover:text-[#171717]'
                }`}
              >
                {h === 1 ? '1h' : h === 24 ? '24h' : '7d'}
              </button>
            ))}
          </div>
          <Button size="sm" onClick={() => onJump('terminal')}>
            <TerminalSquare className="h-3.5 w-3.5" /> Terminal
          </Button>
          <Button size="sm" variant="primary" onClick={() => onJump('apps')}>
            <Rocket className="h-3.5 w-3.5" /> Deploy App
          </Button>
        </div>
      </div>

      {/* Dismissible Getting Started Checklist */}
      {profile && !profile.onboarding_done && (
        <Panel
          title="Getting Started"
          subtitle={profile.exposure_mode === 'tunnel' ? 'Behind-NAT / Home PC setup' : 'Public VPS setup'}
          className="mb-4"
          actions={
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
          <div className="grid grid-cols-1 gap-2 md:grid-cols-3">
            <button
              onClick={() => onJump('tunnels')}
              className="flex items-center justify-between rounded-[8px] border border-[#ebebeb] px-3 py-2 text-left text-[12.5px] hover:bg-[#fafafa]"
            >
              <span>1. {profile.exposure_mode === 'tunnel' ? 'Connect Cloudflare Tunnel' : 'Configure domain / HTTPS'}</span>
              <span className={`font-mono text-[11px] ${(profile.exposure_mode === 'tunnel' ? profile.cf_configured : profile.panel_https_configured) ? 'text-[#059669]' : 'text-[#8f8f8f]'}`}>
                {(profile.exposure_mode === 'tunnel' ? profile.cf_configured : profile.panel_https_configured) ? 'done' : 'setup →'}
              </span>
            </button>
            <button
              onClick={() => onJump('agents')}
              className="flex items-center justify-between rounded-[8px] border border-[#ebebeb] px-3 py-2 text-left text-[12.5px] hover:bg-[#fafafa]"
            >
              <span>2. Connect AI Agent (MCP)</span>
              <span className={`font-mono text-[11px] ${hasAgent ? 'text-[#059669]' : 'text-[#8f8f8f]'}`}>
                {hasAgent ? 'done' : 'connect →'}
              </span>
            </button>
            <button
              onClick={() => onJump('deploys')}
              className="flex items-center justify-between rounded-[8px] border border-[#ebebeb] px-3 py-2 text-left text-[12.5px] hover:bg-[#fafafa]"
            >
              <span>3. Deploy your first project</span>
              <span className={`font-mono text-[11px] ${hasProject ? 'text-[#059669]' : 'text-[#8f8f8f]'}`}>
                {hasProject ? 'done' : 'deploy →'}
              </span>
            </button>
          </div>
        </Panel>
      )}

      {/* Non-Linux Dev Environment Notice (QA-05) */}
      {telemetry && /windows/i.test(telemetry.os_name || '') && (
        <div className="mb-4 flex flex-wrap items-center justify-between gap-2 rounded-[9px] border border-[#e5e5e5] bg-[#fafafa] px-3.5 py-2.5 text-[12px] text-[#4d4d4d]">
          <span>
            <strong className="font-semibold text-[#171717]">Development mode (Windows host):</strong>{' '}
            Linux telemetry, Docker, Nginx, systemd, and iptables require a Linux server — UI flows remain testable locally.
          </span>
          <span className="rounded-full border border-[#ebebeb] bg-white px-2 py-0.5 font-mono text-[10.5px] text-[#8f8f8f]">
            {telemetry.arch}
          </span>
        </div>
      )}

      {/* Pinned Shortcuts (UX-06) */}
      <div className="mb-4 flex flex-wrap items-center gap-1.5">
        <span className="mr-1 inline-flex items-center gap-1 font-mono text-[10.5px] uppercase tracking-wider text-[#8f8f8f]">
          <Pin className="h-3 w-3" /> Pinned
        </span>
        {pins.map((pid) => {
          const meta = PINNABLE_PAGES.find((p) => p.id === pid);
          if (!meta) return null;
          return (
            <div key={pid} className="inline-flex items-center rounded-full border border-[#ebebeb] bg-white text-[12px] shadow-[0_1px_1px_rgba(0,0,0,0.02)]">
              <button
                type="button"
                onClick={() => onJump(pid)}
                className="px-2.5 py-1 font-medium text-[#171717] hover:text-[#0070f3]"
              >
                {meta.label}
              </button>
              <button
                type="button"
                aria-label={`Unpin ${meta.label}`}
                onClick={() => togglePin(pid)}
                className="border-l border-[#f0f0f0] px-1.5 py-1 text-[#a1a1a1] hover:text-[#c50000]"
              >
                <X className="h-3 w-3" />
              </button>
            </div>
          );
        })}
        <div className="relative">
          <button
            type="button"
            onClick={() => setPinMenuOpen((v) => !v)}
            className="inline-flex items-center gap-1 rounded-full border border-dashed border-[#d4d4d4] px-2.5 py-1 text-[11.5px] text-[#666] hover:border-[#171717] hover:text-[#171717]"
          >
            <Plus className="h-3 w-3" /> Pin
          </button>
          {pinMenuOpen && (
            <div className="absolute top-8 left-0 z-30 w-44 rounded-[8px] border border-[#ebebeb] bg-white p-1.5 shadow-[0_8px_24px_rgba(0,0,0,0.1)]">
              {PINNABLE_PAGES.map((p) => {
                const pinned = pins.includes(p.id);
                return (
                  <button
                    key={p.id}
                    type="button"
                    onClick={() => togglePin(p.id)}
                    className="flex w-full items-center justify-between rounded-[5px] px-2.5 py-1.5 text-left text-[12px] hover:bg-[#f5f5f5]"
                  >
                    <span>{p.label}</span>
                    {pinned && <span className="font-mono text-[10px] text-[#059669]">pinned</span>}
                  </button>
                );
              })}
            </div>
          )}
        </div>
      </div>

      {/* Unified 4-Column Metric Strip */}
      <div className="mb-4 grid grid-cols-2 overflow-hidden rounded-[10px] border border-[#ebebeb] bg-white shadow-[0_1px_1px_rgba(0,0,0,0.03)] lg:grid-cols-4">
        <div className="border-r border-b border-[#ebebeb] p-4 lg:border-b-0">
          <div className="flex items-center justify-between text-[12px] text-[#8f8f8f]">
            <span>CPU</span>
            <span className="font-mono text-[11px]">
              {telemetry ? `${telemetry.cpu_cores}c${telemetry.cpu_freq_khz ? ` · ${(telemetry.cpu_freq_khz / 1000).toFixed(0)}MHz` : ''}` : '—'}
            </span>
          </div>
          <div className="mt-1 text-[26px] font-semibold tracking-[-0.04em] tabular-nums text-[#171717]">
            {telemetry ? `${telemetry.cpu_percent.toFixed(1)}%` : '—'}
          </div>
          <div className="font-mono text-[11.5px] text-[#8f8f8f]">
            {telemetry ? `Load ${telemetry.load.one.toFixed(2)} / ${telemetry.load.five.toFixed(2)} / ${telemetry.load.fifteen.toFixed(2)}` : '—'}
          </div>
        </div>
        <div className="border-b border-[#ebebeb] p-4 lg:border-r lg:border-b-0">
          <div className="flex items-center justify-between text-[12px] text-[#8f8f8f]">
            <span>Memory</span>
            <span className="font-mono text-[11px]">{telemetry ? `${memPct.toFixed(1)}%` : '—'}</span>
          </div>
          <div className="mt-1 text-[26px] font-semibold tracking-[-0.04em] tabular-nums text-[#171717]">
            {telemetry ? fmtBytes(memUsed) : '—'}
          </div>
          <div className="font-mono text-[11.5px] text-[#8f8f8f]">
            {telemetry ? `of ${fmtBytes(memTotal)} total` : '—'}
          </div>
        </div>
        <div className="border-r border-[#ebebeb] p-4">
          <div className="flex items-center justify-between text-[12px] text-[#8f8f8f]">
            <span>Network</span>
            <span className="font-mono text-[11px]">{telemetry ? `${fmtBytes(telemetry.net_rx_bytes)} RX` : '—'}</span>
          </div>
          <div className="mt-1 text-[26px] font-semibold tracking-[-0.04em] tabular-nums text-[#171717]">
            {`${fmtBytes(latestNet.rx)}/s`}
          </div>
          <div className="font-mono text-[11.5px] text-[#8f8f8f]">↑ {fmtBytes(latestNet.tx)}/s outbound</div>
        </div>
        <div className="p-4">
          <div className="flex items-center justify-between text-[12px] text-[#8f8f8f]">
            <span>Containers</span>
            <button onClick={() => onJump('services')} className="inline-flex items-center gap-0.5 font-mono text-[11px] text-[#0070f3] hover:underline">
              {activeSvc}/{services.length} svc <ArrowUpRight className="h-3 w-3" />
            </button>
          </div>
          <div className="mt-1 text-[26px] font-semibold tracking-[-0.04em] tabular-nums text-[#171717]">
            {`${runningCt} / ${containers.length}`}
          </div>
          <div className="font-mono text-[11.5px] text-[#8f8f8f]">
            {runningCt > 0 ? `${runningCt} active workload(s)` : 'Ready to deploy apps'}
          </div>
        </div>
      </div>

      {/* Charts + System/Storage */}
      <div className="mb-4 grid grid-cols-1 gap-4 xl:grid-cols-12">
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:col-span-8">
          <Panel
            title="CPU & Memory"
            actions={
              <div className="flex items-center gap-3 font-mono text-[11px] text-[#666]">
                <span className="inline-flex items-center gap-1.5"><i className="h-1.5 w-1.5 rounded-full bg-[#0070f3]" />CPU</span>
                <span className="inline-flex items-center gap-1.5"><i className="h-1.5 w-1.5 rounded-full bg-[#171717]" />RAM</span>
              </div>
            }
            bodyClass="px-2 pt-3 pb-1"
          >
            <div className="h-[185px] w-full">
              <ResponsiveContainer width="100%" height="100%">
                <AreaChart data={chartData} margin={{ top: 4, right: 12, left: -18, bottom: 0 }}>
                  <defs>
                    <linearGradient id="cpuGrad" x1="0" y1="0" x2="0" y2="1">
                      <stop offset="5%" stopColor="#0070f3" stopOpacity={0.18} />
                      <stop offset="95%" stopColor="#0070f3" stopOpacity={0} />
                    </linearGradient>
                  </defs>
                  <CartesianGrid strokeDasharray="3 3" stroke="#f0f0f0" vertical={false} />
                  <XAxis dataKey="time" tick={{ fontSize: 10, fill: '#8f8f8f' }} tickLine={false} axisLine={false} minTickGap={28} />
                  <YAxis domain={[0, 100]} tickFormatter={(v) => `${v}%`} tick={{ fontSize: 10, fill: '#8f8f8f' }} tickLine={false} axisLine={false} />
                  <Tooltip
                    contentStyle={{ fontSize: 12, borderRadius: 8, border: '1px solid #ebebeb', boxShadow: '0 4px 14px rgba(0,0,0,0.06)' }}
                    formatter={(v: any, name: any) => [`${Number(v).toFixed(1)}%`, name === 'cpu' ? 'CPU' : 'RAM']}
                  />
                  <Area type="monotone" dataKey="cpu" stroke="#0070f3" strokeWidth={1.8} fill="url(#cpuGrad)" isAnimationActive={false} />
                  <Area type="monotone" dataKey="mem" stroke="#171717" strokeWidth={1.5} strokeDasharray="3 3" fill="none" isAnimationActive={false} />
                </AreaChart>
              </ResponsiveContainer>
            </div>
          </Panel>

          <Panel
            title="Network Throughput"
            actions={
              <div className="flex items-center gap-3 font-mono text-[11px] text-[#666]">
                <span className="inline-flex items-center gap-1.5"><i className="h-1.5 w-1.5 rounded-full bg-[#0070f3]" />RX</span>
                <span className="inline-flex items-center gap-1.5"><i className="h-1.5 w-1.5 rounded-full bg-[#10b981]" />TX</span>
              </div>
            }
            bodyClass="px-2 pt-3 pb-1"
          >
            <div className="h-[185px] w-full">
              <ResponsiveContainer width="100%" height="100%">
                <AreaChart data={chartData} margin={{ top: 4, right: 12, left: -6, bottom: 0 }}>
                  <defs>
                    <linearGradient id="rxGrad" x1="0" y1="0" x2="0" y2="1">
                      <stop offset="5%" stopColor="#0070f3" stopOpacity={0.18} />
                      <stop offset="95%" stopColor="#0070f3" stopOpacity={0} />
                    </linearGradient>
                  </defs>
                  <CartesianGrid strokeDasharray="3 3" stroke="#f0f0f0" vertical={false} />
                  <XAxis dataKey="time" tick={{ fontSize: 10, fill: '#8f8f8f' }} tickLine={false} axisLine={false} minTickGap={28} />
                  <YAxis tickFormatter={(v) => fmtBytes(Number(v)).replace(' ', '')} tick={{ fontSize: 10, fill: '#8f8f8f' }} tickLine={false} axisLine={false} />
                  <Tooltip
                    contentStyle={{ fontSize: 12, borderRadius: 8, border: '1px solid #ebebeb', boxShadow: '0 4px 14px rgba(0,0,0,0.06)' }}
                    formatter={(v: any, name: any) => [`${fmtBytes(Number(v))}/s`, name === 'rx' ? 'Inbound' : 'Outbound']}
                  />
                  <Area type="monotone" dataKey="rx" stroke="#0070f3" strokeWidth={1.8} fill="url(#rxGrad)" isAnimationActive={false} />
                  <Area type="monotone" dataKey="tx" stroke="#10b981" strokeWidth={1.6} fill="none" isAnimationActive={false} />
                </AreaChart>
              </ResponsiveContainer>
            </div>
          </Panel>
        </div>

        <Panel
          title="Storage & Services"
          className="xl:col-span-4"
          actions={<button onClick={() => onJump('hardware')} className="text-[12px] font-medium text-[#0070f3] hover:underline">Hardware</button>}
          bodyClass="p-4"
        >
          <div className="mb-3 space-y-2.5 border-b border-[#ebebeb] pb-3">
            {(telemetry?.disks || []).map((d) => {
              const pct = d.total_bytes ? (d.used_bytes / d.total_bytes) * 100 : 0;
              return (
                <div key={d.mount}>
                  <div className="mb-1 flex items-center justify-between font-mono text-[12px]">
                    <span className="font-medium text-[#171717]">{d.mount}</span>
                    <span className="text-[11px] text-[#8f8f8f]">
                      {fmtBytes(d.used_bytes)} / {fmtBytes(d.total_bytes)} ({pct.toFixed(0)}%)
                    </span>
                  </div>
                  <div className="h-1.5 w-full overflow-hidden rounded-full bg-[#f0f0f0]">
                    <div className="h-full rounded-full bg-[#0070f3] transition-all" style={{ width: `${Math.min(100, pct)}%` }} />
                  </div>
                </div>
              );
            })}
          </div>
          <div className="divide-y divide-[#ebebeb] text-[12.5px]">
            {[
              ['Docker Engine', svcMap.docker, 'services'],
              ['Cloudflare Tunnel', svcMap.cloudflared, 'tunnels'],
              ['Firewall', svcMap['unoq-firewall'], 'firewall'],
              ['Kernel', telemetry?.kernel || '—', null],
            ].map(([label, val, jump]) => (
              <div
                key={String(label)}
                onClick={() => jump && onJump(jump as PageId)}
                className={`flex items-center justify-between py-1.5 ${jump ? 'cursor-pointer hover:text-[#0070f3]' : ''}`}
              >
                <span className="text-[#666]">{label}</span>
                <span className="inline-flex items-center gap-1.5 font-mono text-[11.5px] text-[#171717]">
                  {jump && <StatusDot active={val === 'active'} />}
                  {val || '—'}
                </span>
              </div>
            ))}
          </div>
        </Panel>
      </div>

      {/* Bottom: Live Top Processes + Recent Activity */}
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
        <Panel
          title="Top Processes"
          className="lg:col-span-7"
          actions={<button onClick={() => onJump('processes')} className="text-[12px] font-medium text-[#0070f3] hover:underline">Task Manager</button>}
          bodyClass="p-0"
        >
          <div className="overflow-x-auto">
            <table className="w-full text-left text-[12.5px]">
              <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
                <tr>
                  <th className="px-4 py-2 font-medium">PID</th>
                  <th className="px-4 py-2 font-medium">Process</th>
                  <th className="px-4 py-2 font-medium">User</th>
                  <th className="px-4 py-2 text-right font-medium">CPU</th>
                  <th className="px-4 py-2 text-right font-medium">RAM</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-[#ebebeb]">
                {procs.map((p) => (
                  <tr key={p.pid} className="hover:bg-[#fafafa]">
                    <td className="px-4 py-2 font-mono text-[#8f8f8f]">{p.pid}</td>
                    <td className="px-4 py-2 font-mono font-medium text-[#171717]">{p.comm}</td>
                    <td className="px-4 py-2 font-mono text-[#666]">{p.user}</td>
                    <td className="px-4 py-2 text-right font-mono tabular-nums">{p.cpu.toFixed(1)}%</td>
                    <td className="px-4 py-2 text-right font-mono tabular-nums">{fmtBytes(p.rss_kb * 1024)}</td>
                  </tr>
                ))}
                {procs.length === 0 && (
                  <tr><td colSpan={5} className="px-4 py-6 text-center text-[#8f8f8f]">Loading live processes…</td></tr>
                )}
              </tbody>
            </table>
          </div>
        </Panel>

        <Panel
          title="Recent Activity"
          className="lg:col-span-5"
          actions={<button onClick={() => onJump('activity')} className="text-[12px] font-medium text-[#0070f3] hover:underline">View all</button>}
          bodyClass="divide-y divide-[#ebebeb] px-4 py-1"
        >
          {activity.length === 0 ? (
            <div className="py-8 text-center text-[12.5px] text-[#8f8f8f]">No actions recorded yet.</div>
          ) : (
            activity.map((a, i) => (
              <div key={i} className="flex items-center justify-between gap-3 py-2 text-[12.5px]">
                <div className="flex min-w-0 items-center gap-2">
                  <StatusDot active={a.status === 'ok'} />
                  <span className="font-medium text-[#171717]">{a.action}</span>
                  <span className="truncate font-mono text-[11.5px] text-[#666]">{a.detail}</span>
                </div>
                <span className="shrink-0 font-mono text-[11px] text-[#8f8f8f]">
                  {new Date(a.ts * 1000).toLocaleTimeString()}
                </span>
              </div>
            ))
          )}
        </Panel>
      </div>
    </div>
  );
}
