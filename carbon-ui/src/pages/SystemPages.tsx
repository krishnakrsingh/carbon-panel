import React, { useEffect, useRef, useState } from 'react';
import { Power, RefreshCw, Search, Shield, ShieldCheck, Skull } from 'lucide-react';
import { api, fmtBytes } from '../lib/api';
import { Badge, Button, ConfirmDialog, PageHeader, Panel } from '../components/UI';

// ---- PROCESSES / TASK MANAGER ----
export function ProcessesPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [procs, setProcs] = useState<any[]>([]);
  const [total, setTotal] = useState(0);
  const [q, setQ] = useState('');
  const [sort, setSort] = useState<'cpu' | 'mem' | 'pid' | 'name'>('cpu');
  const [confirmKill, setConfirmKill] = useState<{ pid: number; comm: string; sig: string } | null>(null);

  const load = () => {
    api(`/api/processes?q=${encodeURIComponent(q)}&sort=${sort}&limit=120`)
      .then((d) => { setProcs(d.processes || []); setTotal(d.total || 0); })
      .catch(() => {});
  };

  useEffect(() => {
    load();
    const id = setInterval(load, 4000);
    return () => clearInterval(id);
  }, [q, sort]);

  const kill = (pid: number, comm: string, sig: string) => {
    setConfirmKill({ pid, comm, sig });
  };

  return (
    <div>
      <PageHeader
        title="Processes"
        subtitle={`${total} active Linux processes · Auto-refreshes every 4s. Protected system daemons cannot be killed.`}
        actions={
          <div className="flex flex-wrap items-center gap-2">
            <div className="relative">
              <Search className="pointer-events-none absolute top-2 left-2.5 h-3.5 w-3.5 text-[#a1a1a1]" />
              <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Filter process, user, PID…" className="h-8 w-52 rounded-[6px] border border-[#ebebeb] bg-white pl-8 pr-3 text-[12.5px] outline-none focus:border-[#171717]" />
            </div>
            <select value={sort} onChange={(e) => setSort(e.target.value as any)} className="h-8 rounded-[6px] border border-[#ebebeb] bg-white px-2.5 text-[12.5px]">
              <option value="cpu">Sort: CPU</option>
              <option value="mem">Sort: Memory</option>
              <option value="pid">Sort: PID</option>
              <option value="name">Sort: Name</option>
            </select>
            <Button size="sm" onClick={load}><RefreshCw className="h-3.5 w-3.5" /></Button>
          </div>
        }
      />
      <Panel bodyClass="p-0">
        <div className="overflow-x-auto">
          <table className="w-full text-left text-[12.5px]">
            <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
              <tr>
                <th className="px-4 py-2.5">PID</th>
                <th className="px-4 py-2.5">Process</th>
                <th className="px-4 py-2.5">User</th>
                <th className="px-4 py-2.5 text-right">CPU</th>
                <th className="px-4 py-2.5 text-right">RAM</th>
                <th className="px-4 py-2.5">Uptime</th>
                <th className="px-4 py-2.5">Command</th>
                <th className="px-4 py-2.5 text-right">Signal</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-[#ebebeb]">
              {procs.map((p) => (
                <tr key={p.pid} className="hover:bg-[#fafafa]">
                  <td className="px-4 py-2 font-mono text-[#8f8f8f]">{p.pid}</td>
                  <td className="px-4 py-2 font-mono font-medium text-[#171717]">
                    {p.comm} {p.protected && <Badge tone="blue" className="ml-1">core</Badge>}
                  </td>
                  <td className="px-4 py-2 font-mono text-[#666]">{p.user}</td>
                  <td className="px-4 py-2 text-right font-mono tabular-nums">{p.cpu.toFixed(1)}%</td>
                  <td className="px-4 py-2 text-right font-mono tabular-nums">{fmtBytes(p.rss_kb * 1024)}</td>
                  <td className="px-4 py-2 font-mono text-[#8f8f8f]">{p.etime}</td>
                  <td className="max-w-[260px] truncate px-4 py-2 font-mono text-[11.5px] text-[#666]" title={p.args}>{p.args}</td>
                  <td className="px-4 py-2 text-right">
                    {!p.protected ? (
                      <Button size="sm" variant="danger" onClick={() => kill(p.pid, p.comm, 'TERM')}>
                        <Skull className="h-3 w-3" /> Stop
                      </Button>
                    ) : (
                      <span className="font-mono text-[11px] text-[#a1a1a1]">locked</span>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </Panel>
      <ConfirmDialog
        open={!!confirmKill}
        title={confirmKill ? `Send SIG${confirmKill.sig}` : 'Signal process'}
        message={confirmKill ? `Send SIG${confirmKill.sig} to PID ${confirmKill.pid} (${confirmKill.comm})?` : ''}
        confirmLabel="Send Signal"
        onConfirm={async () => {
          if (!confirmKill) return;
          try {
            await api(`/api/processes/${confirmKill.pid}/signal`, { method: 'POST', body: { signal: confirmKill.sig } as any });
            toast(`Sent SIG${confirmKill.sig} to ${confirmKill.comm}`);
            load();
          } catch (e: any) { toast(e.message, 'err'); }
        }}
        onClose={() => setConfirmKill(null)}
      />
    </div>
  );
}

// ---- SYSTEM LOGS (JOURNALCTL) ----
export function SystemLogsPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [units, setUnits] = useState<string[]>([]);
  const [unit, setUnit] = useState('');
  const [prio, setPrio] = useState('');
  const [q, setQ] = useState('');
  const [entries, setEntries] = useState<any[]>([]);
  const [live, setLive] = useState(false);
  const [liveText, setLiveText] = useState('');
  const wsRef = useRef<WebSocket | null>(null);

  useEffect(() => {
    api('/api/logs/units').then((u) => setUnits(Array.isArray(u) ? u : [])).catch(() => {});
  }, []);

  const load = () => {
    const params = new URLSearchParams({ lines: '200' });
    if (unit) params.set('unit', unit);
    if (prio) params.set('priority', prio);
    if (q) params.set('q', q);
    api(`/api/logs/journal?${params}`).then((d) => setEntries(d.entries || [])).catch((e) => toast(e.message, 'err'));
  };

  useEffect(() => { if (!live) load(); }, [unit, prio, live]);

  useEffect(() => {
    if (!live) { wsRef.current?.close(); return; }
    setLiveText('');
    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
    const ws = new WebSocket(`${proto}//${location.host}/api/logs/journal/ws?unit=${encodeURIComponent(unit)}`);
    wsRef.current = ws;
    ws.onmessage = (ev) => setLiveText((prev) => (prev + ev.data).slice(-60000));
    return () => ws.close();
  }, [live, unit]);

  const prioTone = (p: number) => p <= 3 ? 'err' : p === 4 ? 'warn' : 'neutral';

  return (
    <div>
      <PageHeader
        title="System Logs"
        subtitle="Real-time systemd journald viewer with unit filtering, severity levels, and live streaming."
        actions={
          <div className="flex flex-wrap items-center gap-2">
            <select value={unit} onChange={(e) => setUnit(e.target.value)} className="h-8 max-w-[200px] rounded-[6px] border border-[#ebebeb] bg-white px-2.5 text-[12.5px]">
              <option value="">All units</option>
              {units.map((u) => <option key={u} value={u}>{u}</option>)}
            </select>
            {!live && (
              <>
                <select value={prio} onChange={(e) => setPrio(e.target.value)} className="h-8 rounded-[6px] border border-[#ebebeb] bg-white px-2.5 text-[12.5px]">
                  <option value="">All levels</option>
                  <option value="3">Error &amp; higher</option>
                  <option value="4">Warning &amp; higher</option>
                  <option value="6">Info &amp; higher</option>
                </select>
                <input value={q} onChange={(e) => setQ(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && load()} placeholder="Search message…" className="h-8 w-44 rounded-[6px] border border-[#ebebeb] bg-white px-3 text-[12.5px]" />
                <Button size="sm" onClick={load}><RefreshCw className="h-3.5 w-3.5" /></Button>
              </>
            )}
            <Button size="sm" variant={live ? 'primary' : 'secondary'} onClick={() => setLive(!live)}>
              {live ? 'Stop Live Tail' : 'Live Tail'}
            </Button>
          </div>
        }
      />

      {live ? (
        <pre className="h-[calc(100vh-220px)] overflow-auto rounded-[10px] border border-[#ebebeb] bg-[#171717] p-4 font-mono text-[11.5px] leading-relaxed text-[#ededed] whitespace-pre-wrap">
          {liveText || 'Streaming journalctl -f…'}
        </pre>
      ) : (
        <Panel bodyClass="p-0">
          <div className="max-h-[calc(100vh-220px)] overflow-auto">
            <table className="w-full text-left text-[12px]">
              <thead className="sticky top-0 border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
                <tr><th className="px-4 py-2">Time</th><th className="px-4 py-2">Unit</th><th className="px-4 py-2">Lvl</th><th className="px-4 py-2">Message</th></tr>
              </thead>
              <tbody className="divide-y divide-[#ebebeb]">
                {entries.map((e, i) => (
                  <tr key={i} className="hover:bg-[#fafafa]">
                    <td className="whitespace-nowrap px-4 py-1.5 font-mono text-[#8f8f8f]">{e.ts_ms ? new Date(e.ts_ms).toLocaleTimeString() : '—'}</td>
                    <td className="whitespace-nowrap px-4 py-1.5 font-mono font-medium text-[#171717]">{e.unit}</td>
                    <td className="px-4 py-1.5"><Badge tone={prioTone(e.priority)}>{e.priority}</Badge></td>
                    <td className="px-4 py-1.5 font-mono text-[#333] break-all">{e.message}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </Panel>
      )}
    </div>
  );
}

// ---- FIREWALL & PORTS ----
export function FirewallPage({ toast }: { toast?: (m: string, k?: 'ok' | 'err') => void }) {
  const say = toast || (() => {});
  const [ports, setPorts] = useState<any[]>([]);
  const [fw, setFw] = useState<any>(null);
  const [proto, setProto] = useState('tcp');
  const [port, setPort] = useState('8080');
  const [source, setSource] = useState('');
  const [direction, setDirection] = useState('in');
  const [target, setTarget] = useState<'ACCEPT' | 'DROP' | 'REJECT'>('ACCEPT');
  const [presets, setPresets] = useState<any[]>([]);
  const [preview, setPreview] = useState('');
  const [busy, setBusy] = useState(false);
  const [confirmFw, setConfirmFw] = useState<{ action: string; body: any; msg: string } | null>(null);
  const load = () => {
    api('/api/network/ports').then((d) => setPorts(Array.isArray(d) ? d : [])).catch(() => {});
    api('/api/network/firewall').then(setFw).catch(() => {});
    api('/api/network/firewall/presets').then((d: any) => setPresets(Array.isArray(d?.presets) ? d.presets : [])).catch(() => {});
  };
  useEffect(() => { load(); }, []);

  const submitRule = async (action: string, dryRun: boolean) => {
    const body = { action, protocol: proto, port: Number(port), source: source.trim() || undefined, direction, target, dry_run: dryRun };
    if (!dryRun) {
      setConfirmFw({
        action,
        body,
        msg: `${action === 'add' ? target : `Remove ${target} for`} ${proto}/${port}${source ? ` from ${source}` : ''} (${direction})?`,
      });
      return;
    }
    setBusy(true);
    try {
      const res: any = await api('/api/network/firewall/rule', { method: 'POST', body: body as any });
      setPreview((res.command || []).join(' '));
    } catch (e: any) {
      say(e.message || 'Firewall rule failed', 'err');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div>
      <PageHeader
        title="Firewall & Ports"
        subtitle="Inspect listening TCP/UDP sockets and active iptables rules protecting this host."
        actions={
          <div className="flex items-center gap-2">
            <Badge tone={fw?.service_status === 'active' ? 'ok' : 'err'}>
              {fw?.service_status === 'active' ? <ShieldCheck className="h-3 w-3" /> : <Shield className="h-3 w-3" />}
              carbon-firewall: {fw?.service_status || '—'}
            </Badge>
            <Button size="sm" onClick={load}><RefreshCw className="h-3.5 w-3.5" /></Button>
          </div>
        }
      />

      <div className="space-y-4">
        <Panel title={`Listening Ports (${ports.length})`} bodyClass="p-0">
          <div className="overflow-x-auto">
            <table className="w-full text-left text-[12.5px]">
              <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
                <tr><th className="px-4 py-2">Proto</th><th className="px-4 py-2">Port</th><th className="px-4 py-2">Local Address</th><th className="px-4 py-2">State</th><th className="px-4 py-2">Process</th></tr>
              </thead>
              <tbody className="divide-y divide-[#ebebeb]">
                {ports.map((p, i) => (
                  <tr key={i} className="hover:bg-[#fafafa]">
                    <td className="px-4 py-2 font-mono uppercase text-[#666]">{p.proto}</td>
                    <td className="px-4 py-2 font-mono font-semibold text-[#171717]">{p.port}</td>
                    <td className="px-4 py-2 font-mono text-[#4d4d4d]">{p.local}</td>
                    <td className="px-4 py-2"><Badge tone="ok">{p.state}</Badge></td>
                    <td className="px-4 py-2 font-mono text-[11.5px] text-[#666]">{p.process || '—'}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </Panel>

        <Panel title="Firewall Rule Editor" subtitle="Single-rule ACCEPT/DROP/REJECT via iptables. Dry-run previews the exact command; unrestricted SSH/panel lockouts are refused server-side.">
          {presets.length > 0 && (
            <div className="mb-3 flex flex-wrap items-center gap-1.5">
              <span className="mr-1 font-mono text-[10.5px] uppercase text-[#8f8f8f]">Presets:</span>
              {presets.map((pr) => (
                <button
                  key={pr.id}
                  type="button"
                  onClick={() => {
                    setDirection(pr.direction || 'in');
                    setProto(pr.protocol || 'tcp');
                    setPort(String(pr.port));
                    setTarget(pr.target || 'ACCEPT');
                    setSource('');
                  }}
                  className="rounded-full border border-[#ebebeb] bg-[#fafafa] px-2.5 py-0.5 text-[11.5px] font-medium text-[#4d4d4d] hover:border-[#171717] hover:text-[#171717]"
                >
                  {pr.label} ({pr.port}/{pr.protocol})
                </button>
              ))}
            </div>
          )}
          <div className="flex flex-wrap items-end gap-2">
            <label className="text-[11px] font-medium text-[#555]">Action
              <select value={target} onChange={(e) => setTarget(e.target.value as 'ACCEPT' | 'DROP' | 'REJECT')} className="mt-1 block rounded-[6px] border border-[#ebebeb] px-2 py-1.5 text-[13px]">
                <option value="ACCEPT">ACCEPT</option>
                <option value="DROP">DROP</option>
                <option value="REJECT">REJECT</option>
              </select>
            </label>
            <label className="text-[11px] font-medium text-[#555]">Direction
              <select value={direction} onChange={(e) => setDirection(e.target.value)} className="mt-1 block rounded-[6px] border border-[#ebebeb] px-2 py-1.5 text-[13px]">
                <option value="in">Inbound</option>
                <option value="out">Outbound</option>
              </select>
            </label>
            <label className="text-[11px] font-medium text-[#555]">Protocol
              <select value={proto} onChange={(e) => setProto(e.target.value)} className="mt-1 block rounded-[6px] border border-[#ebebeb] px-2 py-1.5 text-[13px]">
                <option value="tcp">TCP</option>
                <option value="udp">UDP</option>
              </select>
            </label>
            <label className="text-[11px] font-medium text-[#555]">Port
              <input type="number" min={1} max={65535} value={port} onChange={(e) => setPort(e.target.value)} className="mt-1 block w-24 rounded-[6px] border border-[#ebebeb] px-2 py-1.5 text-[13px]" />
            </label>
            <label className="flex-1 text-[11px] font-medium text-[#555]">Source (optional IP/CIDR)
              <input value={source} onChange={(e) => setSource(e.target.value)} placeholder="203.0.113.0/24" className="mt-1 block w-full rounded-[6px] border border-[#ebebeb] px-2 py-1.5 font-mono text-[13px]" />
            </label>
            <Button size="sm" disabled={busy} onClick={() => submitRule('add', true)}>Dry run</Button>
            <Button size="sm" variant="primary" disabled={busy} onClick={() => submitRule('add', false)}>Allow</Button>
            <Button size="sm" disabled={busy} onClick={() => submitRule('delete', false)}>Remove allow</Button>
          </div>
          {preview && (
            <pre className="mt-3 overflow-auto rounded-[8px] bg-[#171717] p-3 font-mono text-[11.5px] text-[#ededed]">{preview}</pre>
          )}
        </Panel>

        <Panel title="Active iptables Rules">
          {fw?.rules ? (
            <pre className="max-h-96 overflow-auto rounded-[8px] bg-[#171717] p-3.5 font-mono text-[11.5px] leading-relaxed text-[#ededed]">
              {fw.rules}
            </pre>
          ) : (
            <p className="text-[13px] text-[#8f8f8f]">{fw?.note || 'No iptables rules returned.'}</p>
          )}
        </Panel>
      </div>
      <ConfirmDialog
        open={!!confirmFw}
        title="Apply firewall rule"
        message={confirmFw?.msg || ''}
        confirmLabel="Apply"
        onConfirm={async () => {
          if (!confirmFw) return;
          setBusy(true);
          try {
            await api('/api/network/firewall/rule', { method: 'POST', body: confirmFw.body });
            say(`Firewall rule ${confirmFw.action} applied`);
            setPreview('');
            load();
          } catch (e: any) { say(e.message || 'Firewall rule failed', 'err'); }
          finally { setBusy(false); }
        }}
        onClose={() => setConfirmFw(null)}
      />
    </div>
  );
}

// ---- SERVICES ----
export function ServicesPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [list, setList] = useState<any[]>([]);
  const load = () => api('/api/services').then((d) => setList(Array.isArray(d) ? d : [])).catch(() => {});
  useEffect(() => { load(); }, []);

  const act = async (name: string, action: string) => {
    try { await api(`/api/services/${name}/${action}`, { method: 'POST' }); toast(`${name}: ${action}`); load(); } catch (e: any) { toast(e.message, 'err'); }
  };

  return (
    <div>
      <PageHeader title="Services" subtitle="Start, stop, and restart core systemd units." actions={<Button size="sm" onClick={load}><RefreshCw className="h-3.5 w-3.5" /> Refresh</Button>} />
      <Panel bodyClass="p-0">
        <table className="w-full text-left text-[13px]">
          <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
            <tr><th className="px-4 py-2.5">Service</th><th className="px-4 py-2.5">State</th><th className="px-4 py-2.5">Boot</th><th className="px-4 py-2.5 text-right">Actions</th></tr>
          </thead>
          <tbody className="divide-y divide-[#ebebeb]">
            {list.map((s) => (
              <tr key={s.name} className="hover:bg-[#fafafa]">
                <td className="px-4 py-2.5 font-mono font-medium">{s.name}</td>
                <td className="px-4 py-2.5"><Badge tone={s.active === 'active' ? 'ok' : 'err'}>{s.active}</Badge></td>
                <td className="px-4 py-2.5 font-mono text-[12px] text-[#666]">{s.enabled}</td>
                <td className="px-4 py-2.5 text-right">
                  <div className="inline-flex gap-1.5">
                    <Button size="sm" onClick={() => act(s.name, 'start')}>Start</Button>
                    <Button size="sm" onClick={() => act(s.name, 'stop')}>Stop</Button>
                    <Button size="sm" variant="primary" onClick={() => act(s.name, 'restart')}>Restart</Button>
                  </div>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </Panel>
    </div>
  );
}

// ---- PACKAGES & POWER ----
export function PackagesPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [updates, setUpdates] = useState<string[]>([]);
  const [pkgs, setPkgs] = useState<any[]>([]);
  const [total, setTotal] = useState(0);
  const [q, setQ] = useState('');
  const [refreshing, setRefreshing] = useState(false);
  const [pkgName, setPkgName] = useState('');
  const [pkgBusy, setPkgBusy] = useState(false);
  const [confirmPkg, setConfirmPkg] = useState<{ title: string; message: string; onConfirm: () => Promise<void> } | null>(null);

  const pkgAction = async (verb: 'install' | 'remove') => {
    const name = pkgName.trim();
    if (!name) return;
    if (verb === 'remove') {
      setConfirmPkg({
        title: 'Remove package',
        message: `Remove package "${name}" from this server?`,
        onConfirm: async () => {
          setPkgBusy(true);
          try {
            await api('/api/packages/remove', { method: 'POST', body: { name } as any });
            toast(`Package removed: ${name}`);
            loadInstalled(); loadUpdates();
          } catch (e: any) { toast(e.message, 'err'); }
          finally { setPkgBusy(false); }
        },
      });
      return;
    }
    setPkgBusy(true);
    try {
      await api('/api/packages/install', { method: 'POST', body: { name } as any });
      toast(`Package installed: ${name}`);
      loadInstalled(); loadUpdates();
    } catch (e: any) { toast(e.message, 'err'); }
    finally { setPkgBusy(false); }
  };

  const loadUpdates = () => api('/api/packages/updates').then((d) => setUpdates(d.updates || [])).catch(() => {});
  const loadInstalled = () => api(`/api/packages/installed?q=${encodeURIComponent(q)}&limit=100`).then((d) => { setPkgs(d.packages || []); setTotal(d.total || 0); }).catch(() => {});

  useEffect(() => { loadUpdates(); }, []);
  useEffect(() => { loadInstalled(); }, [q]);

  const refresh = async () => {
    setRefreshing(true);
    try { await api('/api/packages/refresh', { method: 'POST' }); toast('APT package index refreshed'); loadUpdates(); } catch (e: any) { toast(e.message, 'err'); } finally { setRefreshing(false); }
  };

  const power = (action: 'reboot' | 'poweroff') => {
    const label = action === 'reboot' ? 'REBOOT' : 'POWER OFF';
    setConfirmPkg({
      title: `Confirm ${label}`,
      message: `Are you sure you want to ${label} this server right now?`,
      onConfirm: async () => {
        try { await api('/api/system/power', { method: 'POST', body: { action } as any }); toast(`Server ${action} scheduled`); }
        catch (e: any) { toast(e.message, 'err'); }
      },
    });
  };

  return (
    <div>
      <PageHeader
        title="Packages & Power"
        subtitle="Check Debian APT updates, browse installed packages, and control system power."
        actions={
          <div className="flex items-center gap-2">
            <Button size="sm" onClick={refresh} disabled={refreshing}>{refreshing ? 'Refreshing…' : 'Check Updates'}</Button>
            <Button size="sm" onClick={() => power('reboot')}><Power className="h-3.5 w-3.5" /> Reboot</Button>
            <Button size="sm" variant="danger" onClick={() => power('poweroff')}>Power Off</Button>
          </div>
        }
      />

      <div className="space-y-4">
        <Panel title={`Available Updates (${updates.length})`}>
          {updates.length === 0 ? (
            <div className="text-[13px] text-[#065f46]">System packages are up to date.</div>
          ) : (
            <pre className="max-h-56 overflow-auto rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[11.5px]">
              {updates.join('\n')}
            </pre>
          )}
        </Panel>

        <Panel title="Install / Remove Package">
          <div className="flex flex-wrap items-center gap-2">
            <input value={pkgName} onChange={(e) => setPkgName(e.target.value)} placeholder="Package name e.g. htop" className="h-8 w-64 rounded-[6px] border border-[#ebebeb] px-2.5 font-mono text-[12.5px]" />
            <Button size="sm" variant="primary" disabled={pkgBusy || !pkgName.trim()} onClick={() => pkgAction('install')}>{pkgBusy ? 'Working…' : 'Install'}</Button>
            <Button size="sm" variant="danger" disabled={pkgBusy || !pkgName.trim()} onClick={() => pkgAction('remove')}>Remove</Button>
            <span className="text-[11.5px] text-[#8f8f8f]">Runs apt-get on this host (panel runs as root via its systemd unit).</span>
          </div>
        </Panel>

        <Panel
          title={`Installed Packages (${total})`}
          actions={<input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Search package…" className="h-7 w-48 rounded-[6px] border border-[#ebebeb] px-2.5 text-[12px]" />}
          bodyClass="p-0"
        >
          <div className="max-h-[420px] overflow-auto">
            <table className="w-full text-left text-[12.5px]">
              <thead className="sticky top-0 border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
                <tr><th className="px-4 py-2">Package</th><th className="px-4 py-2">Version</th><th className="px-4 py-2">Arch</th></tr>
              </thead>
              <tbody className="divide-y divide-[#ebebeb]">
                {pkgs.map((p) => (
                  <tr key={p.name} className="hover:bg-[#fafafa]">
                    <td className="px-4 py-1.5 font-mono font-medium">{p.name}</td>
                    <td className="px-4 py-1.5 font-mono text-[#666]">{p.version}</td>
                    <td className="px-4 py-1.5 font-mono text-[#8f8f8f]">{p.arch}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </Panel>
      </div>
      <ConfirmDialog
        open={!!confirmPkg}
        title={confirmPkg?.title || ''}
        message={confirmPkg?.message || ''}
        confirmLabel="Confirm"
        onConfirm={async () => { if (confirmPkg) await confirmPkg.onConfirm(); }}
        onClose={() => setConfirmPkg(null)}
      />
    </div>
  );
}
