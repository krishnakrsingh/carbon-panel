import React, { useEffect, useRef, useState } from 'react';
import { Box, Play, Plus, RefreshCw, RotateCw, Search, Square, Trash2 } from 'lucide-react';
import {api, fmtBytes, type PageId, errMsg } from '../lib/api';
import { Badge, Button, ConfirmDialog, Drawer, EmptyState, Modal, PageHeader, Panel } from '../components/UI';
import { APP_LOGOS, AppLogo } from '../components/AppLogo';
import { CodeEditor } from '../components/CodeEditor';

function guessLogoId(image: string, name: string): string {
  const s = `${image} ${name}`.toLowerCase();
  for (const key of Object.keys(APP_LOGOS)) {
    if (s.includes(key)) return key;
  }
  return '';
}

type DTab = 'containers' | 'stacks' | 'images' | 'volumes' | 'networks';

export function ContainersPage({
  toast,
  onJump,
}: {
  toast: (msg: string, kind?: 'ok' | 'err') => void;
  onJump: (p: PageId) => void;
}) {
  const [tab, setTab] = useState<DTab>('containers');
  const [containers, setContainers] = useState<any[]>([]);
  const [stacks, setStacks] = useState<any[]>([]);
  const [images, setImages] = useState<any[]>([]);
  const [registries, setRegistries] = useState<any[]>([]);
  const [regForm, setRegForm] = useState({ name: '', server: 'ghcr.io', username: '', password: '' });
  const [diskDf, setDiskDf] = useState<any>(null);
  const [volumes, setVolumes] = useState<any[]>([]);
  const [networks, setNetworks] = useState<any[]>([]);
  const [pullImg, setPullImg] = useState('');
  const [cmpName, setCmpName] = useState('');
  const [cmpYaml, setCmpYaml] = useState('');
  const [envStack, setEnvStack] = useState<string | null>(null);
  const [envText, setEnvText] = useState('');
  const [pubDomain, setPubDomain] = useState('');
  const [pubPort, setPubPort] = useState('3000');
  const [createOpen, setCreateOpen] = useState(false);
  const [newCt, setNewCt] = useState({ name: '', image: '', ports: '', env: '', volumes: '', restart: 'unless-stopped' });

  const [insp, setInsp] = useState<{ id: string; name: string } | null>(null);
  const [ctQuery, setCtQuery] = useState('');
  const [ctStateFilter, setCtStateFilter] = useState<'all' | 'running' | 'stopped'>('all');
  const [stackBusy, setStackBusy] = useState('');
  const [updateMap, setUpdateMap] = useState<Record<string, boolean>>({});
  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [upgradingId, setUpgradingId] = useState('');
  const [limitCt, setLimitCt] = useState<{ id: string; name: string; cpus: string; memory_mb: string; restart: string } | null>(null);
  const [confirmState, setConfirmState] = useState<{ title: string; message: string; onConfirm: () => Promise<void> } | null>(null);
  const [inspTab, setInspTab] = useState<'logs' | 'stats' | 'info'>('logs');
  const [inspInfo, setInspInfo] = useState<any>(null);
  const [inspStats, setInspStats] = useState<any>(null);
  const [logLines, setLogLines] = useState<string[]>([]);
  const [logFilter, setLogFilter] = useState('');
  const [logsPaused, setLogsPaused] = useState(false);
  const logsPausedRef = useRef(false);
  logsPausedRef.current = logsPaused;
  const wsRef = useRef<WebSocket | null>(null);

  const load = () => {
    api('/api/docker/containers').then((d) => setContainers(Array.isArray(d) ? d : [])).catch(() => {});
    api('/api/docker/stacks').then((d) => setStacks(Array.isArray(d) ? d : [])).catch(() => {});
    api('/api/docker/images').then((d) => setImages(Array.isArray(d) ? d : [])).catch(() => {});
    api('/api/docker/registries').then((d) => setRegistries(Array.isArray(d) ? d : [])).catch(() => {});
    api('/api/docker/system/df').then((d) => setDiskDf(d)).catch(() => {});
    api('/api/docker/volumes').then((d) => setVolumes(Array.isArray(d) ? d : d.Volumes || [])).catch(() => {});
    api('/api/docker/networks').then((d) => setNetworks(Array.isArray(d) ? d : [])).catch(() => {});
  };

  useEffect(load, []);

  useEffect(() => {
    if (!insp) return;
    setLogLines([]);
    setInspInfo(null);
    setInspStats(null);
    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
    const ws = new WebSocket(`${proto}//${location.host}/api/docker/containers/${insp.id}/logs/ws`);
    wsRef.current = ws;
    ws.onmessage = (ev) => {
      if (logsPausedRef.current) return;
      const next = String(ev.data).split('\n').filter(Boolean);
      setLogLines((prev) => [...prev.slice(-800), ...next]);
    };
    api(`/api/docker/containers/${insp.id}/inspect`).then(setInspInfo).catch(() => {});
    api(`/api/docker/containers/${insp.id}/stats`).then(setInspStats).catch(() => {});
    const iv = setInterval(() => {
      api(`/api/docker/containers/${insp.id}/stats`).then(setInspStats).catch(() => {});
    }, 3000);
    return () => {
      clearInterval(iv);
      ws.close();
    };
  }, [insp]);

  const act = async (id: string, action: string) => {
    if (action === 'remove') {
      setConfirmState({
        title: 'Remove container',
        message: `Remove container ${id}? Any data outside mounted volumes will be lost.`,
        onConfirm: async () => {
          try {
            await api(`/api/docker/containers/${id}/remove`, { method: 'POST' });
            toast('Container removed');
            load();
          } catch (e: unknown) { toast(errMsg(e), 'err'); }
        },
      });
      return;
    }
    try {
      await api(`/api/docker/containers/${id}/${action}`, { method: 'POST' });
      toast(`Container ${action} completed`);
      load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    }
  };

  const stackAct = async (name: string, action: string) => {
    setStackBusy(`${name}:${action}`);
    try {
      await api(`/api/docker/stacks/${encodeURIComponent(name)}/${action}`, { method: 'POST' });
      toast(`Stack ${name} ${action} complete`);
      load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    } finally {
      setStackBusy('');
    }
  };

  const filteredContainers = containers.filter((ct) => {
    const name = ((ct.Names || [])[0] || '').toLowerCase();
    const img = (ct.Image || '').toLowerCase();
    const q = ctQuery.trim().toLowerCase();
    if (q && !name.includes(q) && !img.includes(q)) return false;
    if (ctStateFilter === 'running' && ct.State !== 'running') return false;
    if (ctStateFilter === 'stopped' && ct.State === 'running') return false;
    return true;
  });

  const createContainer = async () => {
    try {
      await api('/api/docker/containers/create', {
        method: 'POST',
        body: {
          name: newCt.name,
          image: newCt.image,
          restart: newCt.restart,
          ports: newCt.ports.split('\n').filter(Boolean),
          env: newCt.env.split('\n').filter(Boolean),
          volumes: newCt.volumes.split('\n').filter(Boolean),
        } as any,
      });
      toast(`Created ${newCt.name}`);
      setCreateOpen(false);
      setNewCt({ name: '', image: '', ports: '', env: '', volumes: '', restart: 'unless-stopped' });
      load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    }
  };

  const filteredLogs = logFilter ? logLines.filter((l) => l.toLowerCase().includes(logFilter.toLowerCase())) : logLines;

  return (
    <div>
      <PageHeader
        title="Containers"
        subtitle="Manage Docker containers, Compose stacks, images, volumes, and networks."
        actions={
          <>
            <Button size="sm" onClick={load}><RefreshCw className="h-3.5 w-3.5" /> Refresh</Button>
            <Button size="sm" onClick={() => onJump('apps')}>App Store</Button>
            <Button size="sm" variant="primary" onClick={() => setCreateOpen(true)}>
              <Plus className="h-3.5 w-3.5" /> Create Container
            </Button>
          </>
        }
      />

      <div className="mb-4 flex flex-wrap gap-1 border-b border-[#ebebeb]">
        {([
          ['containers', `Containers (${containers.length})`],
          ['stacks', `Stacks (${stacks.length})`],
          ['images', `Images (${images.length})`],
          ['volumes', `Volumes (${volumes.length})`],
          ['networks', `Networks (${networks.length})`],
        ] as [DTab, string][]).map(([k, label]) => (
          <button
            key={k}
            onClick={() => setTab(k)}
            className={`-mb-px border-b-2 px-3.5 py-2 text-[13px] font-medium transition-colors ${
              tab === k ? 'border-[#171717] text-[#171717]' : 'border-transparent text-[#8f8f8f] hover:text-[#171717]'
            }`}
          >
            {label}
          </button>
        ))}
      </div>

      {tab === 'containers' && (
        <Panel
          title="Containers"
          actions={
            <div className="flex flex-wrap items-center gap-2">
              <div className="relative">
                <Search className="pointer-events-none absolute top-2 left-2.5 h-3 w-3 text-[#a1a1a1]" />
                <input
                  value={ctQuery}
                  onChange={(e) => setCtQuery(e.target.value)}
                  placeholder="Filter containers…"
                  className="h-7 w-44 rounded-[6px] border border-[#ebebeb] bg-white pl-7 pr-2.5 text-[12px] outline-none focus:border-[#171717]"
                />
              </div>
              {(['all', 'running', 'stopped'] as const).map((st) => (
                <button
                  key={st}
                  onClick={() => setCtStateFilter(st)}
                  className={`h-7 rounded-[6px] border px-2.5 text-[11.5px] font-medium capitalize ${
                    ctStateFilter === st ? 'border-[#171717] bg-[#171717] text-white' : 'border-[#ebebeb] bg-white text-[#666] hover:bg-[#fafafa]'
                  }`}
                >
                  {st}
                </button>
              ))}
              <Button
                size="sm"
                disabled={checkingUpdates}
                onClick={async () => {
                  setCheckingUpdates(true);
                  try {
                    const r = await api<any>('/api/docker/containers/updates');
                    const m: Record<string, boolean> = {};
                    let avail = 0;
                    (r.updates || []).forEach((u: any) => {
                      if (u.update_available) { m[u.id] = true; avail += 1; }
                    });
                    setUpdateMap(m);
                    toast(avail > 0 ? `${avail} container update(s) available` : 'All checked images are up to date');
                  } catch (e: unknown) { toast(errMsg(e), 'err'); }
                  finally { setCheckingUpdates(false); }
                }}
              >
                <RefreshCw className={`h-3 w-3 ${checkingUpdates ? 'animate-spin' : ''}`} /> Check Updates
              </Button>
            </div>
          }
          bodyClass="p-0"
        >
          {containers.length === 0 ? (
            <EmptyState
              icon={<Box className="h-5 w-5" />}
              title="No containers yet"
              desc="Install an app from the App Store or create a custom container to get started."
              action={<Button variant="primary" onClick={() => onJump('apps')}>Browse App Store</Button>}
            />
          ) : (
            <div className="overflow-x-auto">
              <table className="w-full text-left text-[13px]">
                <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
                  <tr>
                    <th className="px-4 py-2.5">Name</th>
                    <th className="px-4 py-2.5">Image</th>
                    <th className="px-4 py-2.5">State</th>
                    <th className="px-4 py-2.5">Ports</th>
                    <th className="px-4 py-2.5 text-right">Actions</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-[#ebebeb]">
                  {filteredContainers.map((ct) => {
                    const id = (ct.Id || '').slice(0, 12);
                    const name = ((ct.Names || [])[0] || id).replace(/^\//, '');
                    const logoId = guessLogoId(ct.Image || '', name);
                    const ports = (ct.Ports || []).filter((p: any) => p.PublicPort).map((p: any) => `${p.PublicPort}→${p.PrivatePort}`).join(', ') || '—';
                    return (
                      <tr key={id} className="hover:bg-[#fafafa]">
                        <td className="px-4 py-2.5">
                          <div className="flex items-center gap-2.5 font-mono font-medium text-[#171717]">
                            {logoId ? <AppLogo id={logoId} name={name} size="sm" /> : null}
                            <span>{name}</span>
                          </div>
                        </td>
                        <td className="max-w-[220px] truncate px-4 py-2.5 font-mono text-[12px] text-[#666]">
                          <div className="flex items-center gap-1.5">
                            <span className="truncate">{ct.Image}</span>
                            {updateMap[id] && <Badge tone="warn">Update</Badge>}
                          </div>
                        </td>
                        <td className="px-4 py-2.5"><Badge tone={ct.State === 'running' ? 'ok' : 'err'}>{ct.State}</Badge></td>
                        <td className="px-4 py-2.5 font-mono text-[12px]">{ports}</td>
                        <td className="px-4 py-2.5">
                          <div className="flex justify-end gap-1">
                            <Button size="sm" title="Start" onClick={() => act(id, 'start')}><Play className="h-3 w-3" /></Button>
                            <Button size="sm" title="Stop" onClick={() => act(id, 'stop')}><Square className="h-3 w-3" /></Button>
                            <Button size="sm" title="Restart" onClick={() => act(id, 'restart')}><RotateCw className="h-3 w-3" /></Button>
                            {ct.State === 'running' && (
                              <Button
                                size="sm"
                                title="Copy docker exec shell command and open Terminal"
                                onClick={() => {
                                  const cmd = `docker exec -it ${name} /bin/sh`;
                                  navigator.clipboard.writeText(cmd).catch(() => {});
                                  toast(`Copied: ${cmd}`);
                                  onJump('terminal');
                                }}
                              >
                                Shell
                              </Button>
                            )}
                            {updateMap[id] && (
                              <Button
                                size="sm"
                                variant="primary"
                                disabled={upgradingId === id}
                                onClick={async () => {
                                  setUpgradingId(id);
                                  try {
                                    const r = await api<any>(`/api/docker/containers/${id}/upgrade`, { method: 'POST' });
                                    toast(r.recreated ? `Upgraded & recreated ${name}` : (r.note || 'Image pulled'));
                                    setUpdateMap((prev) => { const n = { ...prev }; delete n[id]; return n; });
                                    load();
                                  } catch (e: unknown) { toast(errMsg(e), 'err'); }
                                  finally { setUpgradingId(''); }
                                }}
                              >
                                {upgradingId === id ? 'Upgrading…' : 'Upgrade'}
                              </Button>
                            )}
                            <Button
                              size="sm"
                              title="Edit CPU, memory & restart policy"
                              onClick={() => setLimitCt({ id, name, cpus: '', memory_mb: '', restart: 'unless-stopped' })}
                            >
                              Limits
                            </Button>
                            <Button size="sm" variant="primary" onClick={() => { setInsp({ id, name }); setInspTab('logs'); }}>Inspect</Button>
                            <Button size="sm" variant="danger" onClick={() => act(id, 'remove')}><Trash2 className="h-3 w-3" /></Button>
                          </div>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </Panel>
      )}

      {tab === 'stacks' && (
        <div className="space-y-4">
          <Panel title="Installed Compose Stacks" bodyClass="p-0">
            {stacks.length === 0 ? (
              <div className="p-8 text-center text-[13px] text-[#8f8f8f]">No Compose stacks deployed yet.</div>
            ) : (
              <table className="w-full text-left text-[13px]">
                <tbody className="divide-y divide-[#ebebeb]">
                  {stacks.map((s) => (
                    <tr key={s.name} className="hover:bg-[#fafafa]">
                      <td className="px-4 py-2.5 font-mono font-medium">{s.name}</td>
                      <td className="px-4 py-2.5 font-mono text-[12px] text-[#8f8f8f]">{s.path}</td>
                      <td className="px-4 py-2.5 text-right">
                        <div className="inline-flex flex-wrap justify-end gap-1.5">
                          <Button size="sm" title="Start" disabled={!!stackBusy} onClick={() => stackAct(s.name, 'start')}><Play className="h-3 w-3" /></Button>
                          <Button size="sm" title="Stop" disabled={!!stackBusy} onClick={() => stackAct(s.name, 'stop')}><Square className="h-3 w-3" /></Button>
                          <Button size="sm" title="Restart" disabled={!!stackBusy} onClick={() => stackAct(s.name, 'restart')}><RotateCw className="h-3 w-3" /></Button>
                          <Button size="sm" disabled={!!stackBusy} onClick={() => stackAct(s.name, 'update')}>
                            {stackBusy === `${s.name}:update` ? 'Updating…' : 'Update'}
                          </Button>
                          <Button size="sm" onClick={() => { setCmpName(s.name); setCmpYaml(s.yaml); }}>Edit YAML</Button>
                          <Button size="sm" onClick={() => { setEnvStack(envStack === s.name ? null : s.name); setEnvText(''); }}>Env / Publish</Button>
                          <Button size="sm" variant="danger" onClick={() => setConfirmState({
                            title: 'Remove stack',
                            message: `Stop and remove Compose stack "${s.name}"?`,
                            onConfirm: async () => {
                              await api(`/api/docker/stacks/${encodeURIComponent(s.name)}`, { method: 'DELETE' });
                              toast('Stack removed'); load();
                            },
                          })}>Remove</Button>
                        </div>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </Panel>
          {envStack && (
            <Panel title={`Env & Publish — ${envStack}`} subtitle="Env values are write-only (never shown back) and injected via --env-file on deploy. Publish puts the stack behind a domain via Nginx reverse proxy.">
              <div className="space-y-3">
                <div>
                  <div className="mb-1 text-[12px] font-medium text-[#4d4d4d]">Current env keys</div>
                  {(stacks.find((x) => x.name === envStack)?.env_keys || []).length === 0 ? (
                    <span className="text-[12px] text-[#8f8f8f]">none set</span>
                  ) : (
                    <div className="flex flex-wrap gap-1">
                      {(stacks.find((x) => x.name === envStack)?.env_keys || []).map((k: string) => (
                        <Badge key={k}>{k}</Badge>
                      ))}
                    </div>
                  )}
                </div>
                <textarea rows={5} value={envText} onChange={(e) => setEnvText(e.target.value)} placeholder={"KEY=value\nANOTHER_SECRET=..."} className="w-full rounded-[6px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[12px]" />
                <div className="flex flex-wrap items-center gap-2">
                  <Button size="sm" variant="primary" onClick={async () => {
                    try {
                      await api(`/api/docker/stacks/${encodeURIComponent(envStack)}/env`, { method: 'POST', body: { env: envText } as any });
                      toast('Env saved — redeploy the stack to apply'); setEnvText(''); load();
                    } catch (e: unknown) { toast(errMsg(e), 'err'); }
                  }}>Save env</Button>
                  <span className="text-[11.5px] text-[#8f8f8f]">Replaces the whole .env for this stack.</span>
                </div>
                <div className="flex flex-wrap items-end gap-2 border-t border-[#ebebeb] pt-3">
                  <label className="flex-1 text-[11px] font-medium text-[#555]">Public domain
                    <input value={pubDomain} onChange={(e) => setPubDomain(e.target.value)} placeholder="app.example.com" className="mt-1 block w-full rounded-[6px] border border-[#ebebeb] px-2.5 py-1.5 font-mono text-[13px]" />
                  </label>
                  <label className="text-[11px] font-medium text-[#555]">Host port
                    <input type="number" min={1} max={65535} value={pubPort} onChange={(e) => setPubPort(e.target.value)} className="mt-1 block w-24 rounded-[6px] border border-[#ebebeb] px-2.5 py-1.5 font-mono text-[13px]" />
                  </label>
                  <Button size="sm" onClick={async () => {
                    try {
                      await api(`/api/docker/stacks/${encodeURIComponent(envStack)}/publish`, { method: 'POST', body: { domain: pubDomain.trim(), port: Number(pubPort) } as any });
                      toast(`Published ${envStack} on ${pubDomain} — issue TLS from Sites`);
                    } catch (e: unknown) { toast(errMsg(e), 'err'); }
                  }}>Publish domain</Button>
                </div>
              </div>
            </Panel>
          )}
          <Panel title="Deploy / Update Stack">
            <div className="space-y-3">
              <input value={cmpName} onChange={(e) => setCmpName(e.target.value)} placeholder="stack-name" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
              <CodeEditor
                value={cmpYaml}
                filename="compose.yml"
                height="260px"
                onChange={setCmpYaml}
              />
              <Button variant="primary" onClick={async () => {
                try {
                  const exists = stacks.some((s) => s.name === cmpName.trim());
                  if (exists) {
                    await api(`/api/docker/stacks/${encodeURIComponent(cmpName.trim())}/yaml`, { method: 'PUT', body: { yaml: cmpYaml, redeploy: true } as any });
                    toast(`Updated & redeployed stack ${cmpName}`);
                  } else {
                    await api('/api/docker/compose/deploy', { method: 'POST', body: { name: cmpName, yaml: cmpYaml } as any });
                    toast(`Deployed stack ${cmpName}`);
                  }
                  load();
                } catch (e: unknown) { toast(errMsg(e), 'err'); }
              }}>{stacks.some((s) => s.name === cmpName.trim()) ? 'Save & Redeploy' : 'Deploy Stack'}</Button>
            </div>
          </Panel>
        </div>
      )}

      {tab === 'images' && (
        <div className="space-y-4">
          <Panel title="Private Container Registries" subtitle="Credentials use docker login --password-stdin and are stored write-only (0600).">
            <div className="mb-3 flex flex-wrap gap-2">
              <input value={regForm.name} onChange={(e) => setRegForm({ ...regForm, name: e.target.value })} placeholder="Label (e.g. GHCR)" className="h-8 w-32 rounded-[6px] border border-[#ebebeb] px-2.5 text-[12px]" />
              <input value={regForm.server} onChange={(e) => setRegForm({ ...regForm, server: e.target.value })} placeholder="ghcr.io" className="h-8 w-40 rounded-[6px] border border-[#ebebeb] px-2.5 font-mono text-[12px]" />
              <input value={regForm.username} onChange={(e) => setRegForm({ ...regForm, username: e.target.value })} placeholder="username" className="h-8 w-36 rounded-[6px] border border-[#ebebeb] px-2.5 font-mono text-[12px]" />
              <input type="password" value={regForm.password} onChange={(e) => setRegForm({ ...regForm, password: e.target.value })} placeholder="token / password" className="h-8 w-40 rounded-[6px] border border-[#ebebeb] px-2.5 font-mono text-[12px]" />
              <Button size="sm" variant="primary" onClick={async () => {
                try {
                  await api('/api/docker/registries', { method: 'POST', body: regForm as any });
                  toast(`Logged into ${regForm.server}`);
                  setRegForm({ name: '', server: 'ghcr.io', username: '', password: '' });
                  load();
                } catch (e: unknown) { toast(errMsg(e), 'err'); }
              }}>Login &amp; Save</Button>
            </div>
            {registries.length > 0 && (
              <div className="divide-y divide-[#ebebeb] rounded-[8px] border border-[#ebebeb]">
                {registries.map((r) => (
                  <div key={r.id} className="flex items-center justify-between px-3 py-2 text-[12.5px]">
                    <span className="font-mono"><strong className="font-sans font-medium text-[#171717]">{r.name}</strong> · {r.server} · {r.username}</span>
                    <Button size="sm" variant="danger" onClick={async () => {
                      await api(`/api/docker/registries/${encodeURIComponent(r.id)}`, { method: 'DELETE' });
                      toast(`Logged out of ${r.server}`);
                      load();
                    }}><Trash2 className="h-3 w-3" /></Button>
                  </div>
                ))}
              </div>
            )}
          </Panel>
          {diskDf && (
            <Panel title="Docker Disk Usage & Cleanup">
              <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
                <div className="rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3">
                  <div className="text-[11px] text-[#8f8f8f]">Images</div>
                  <div className="mt-1 font-mono text-[14px] font-semibold text-[#171717]">{(diskDf.Images || []).length}</div>
                </div>
                <div className="rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3">
                  <div className="text-[11px] text-[#8f8f8f]">Containers</div>
                  <div className="mt-1 font-mono text-[14px] font-semibold text-[#171717]">{(diskDf.Containers || []).length}</div>
                </div>
                <div className="rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3">
                  <div className="text-[11px] text-[#8f8f8f]">Volumes</div>
                  <div className="mt-1 font-mono text-[14px] font-semibold text-[#171717]">{(diskDf.Volumes || []).length}</div>
                </div>
                <div className="rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3">
                  <div className="text-[11px] text-[#8f8f8f]">Build Cache</div>
                  <div className="mt-1 font-mono text-[14px] font-semibold text-[#171717]">{(diskDf.BuildCache || []).length}</div>
                </div>
              </div>
            </Panel>
          )}
          <Panel
          title="Docker Images"
          actions={
            <div className="flex gap-2">
              <input value={pullImg} onChange={(e) => setPullImg(e.target.value)} placeholder="nginx:alpine" className="h-7 w-44 rounded-[6px] border border-[#ebebeb] px-2.5 font-mono text-[12px]" />
              <Button size="sm" variant="primary" onClick={async () => {
                if (!pullImg.trim()) return;
                toast(`Pulling ${pullImg}…`);
                try { await api('/api/docker/images/pull', { method: 'POST', body: { image: pullImg } as any }); toast('Image pulled'); setPullImg(''); load(); } catch (e: unknown) { toast(errMsg(e), 'err'); }
              }}>Pull</Button>
              <Button size="sm" variant="danger" onClick={() => setConfirmState({
                title: 'Prune unused images',
                message: 'Remove all dangling and unused Docker images to reclaim disk space?',
                onConfirm: async () => {
                  await api('/api/docker/images/prune', { method: 'POST' }); toast('Images pruned'); load();
                },
              })}>Prune</Button>
            </div>
          }
          bodyClass="p-0"
        >
          {images.length === 0 ? <div className="p-8 text-center text-[13px] text-[#8f8f8f]">No local images yet.</div> : (
            <table className="w-full text-left text-[13px]">
              <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
                <tr><th className="px-4 py-2">Tag</th><th className="px-4 py-2">ID</th><th className="px-4 py-2">Size</th><th className="px-4 py-2 text-right">Action</th></tr>
              </thead>
              <tbody className="divide-y divide-[#ebebeb]">
                {images.map((im) => (
                  <tr key={im.Id}>
                    <td className="px-4 py-2 font-mono">{(im.RepoTags || [])[0] || '<none>'}</td>
                    <td className="px-4 py-2 font-mono text-[#8f8f8f]">{(im.Id || '').replace(/^sha256:/, '').slice(0, 12)}</td>
                    <td className="px-4 py-2 font-mono">{fmtBytes(im.Size || 0)}</td>
                    <td className="px-4 py-2 text-right">
                      <Button size="sm" variant="danger" onClick={async () => {
                        await api(`/api/docker/images/${encodeURIComponent(im.Id)}`, { method: 'DELETE' });
                        toast('Deleted'); load();
                      }}>Delete</Button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </Panel>
        </div>
      )}

      {tab === 'volumes' && (
        <Panel bodyClass="p-0">
          {volumes.length === 0 ? <div className="p-8 text-center text-[13px] text-[#8f8f8f]">No Docker volumes.</div> : (
            <table className="w-full text-left text-[13px]">
              <tbody className="divide-y divide-[#ebebeb]">
                {volumes.map((v) => (
                  <tr key={v.Name}>
                    <td className="px-4 py-2.5 font-mono font-medium">{v.Name}</td>
                    <td className="px-4 py-2.5 font-mono text-[12px] text-[#8f8f8f]">{v.Driver}</td>
                    <td className="px-4 py-2.5 text-right">
                      <Button size="sm" variant="danger" onClick={async () => {
                        await api(`/api/docker/volumes/${encodeURIComponent(v.Name)}`, { method: 'DELETE' });
                        toast('Volume deleted'); load();
                      }}>Delete</Button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </Panel>
      )}

      {tab === 'networks' && (
        <Panel bodyClass="p-0">
          <table className="w-full text-left text-[13px]">
            <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
              <tr><th className="px-4 py-2">Name</th><th className="px-4 py-2">Driver</th><th className="px-4 py-2">Scope</th><th className="px-4 py-2 text-right">Action</th></tr>
            </thead>
            <tbody className="divide-y divide-[#ebebeb]">
              {networks.map((n) => (
                <tr key={n.Id}>
                  <td className="px-4 py-2 font-mono font-medium">{n.Name}</td>
                  <td className="px-4 py-2 font-mono text-[#666]">{n.Driver}</td>
                  <td className="px-4 py-2 font-mono text-[#666]">{n.Scope}</td>
                  <td className="px-4 py-2 text-right">
                    <Button size="sm" variant="danger" onClick={async () => {
                      await api(`/api/docker/networks/${encodeURIComponent(n.Id)}`, { method: 'DELETE' });
                      toast('Network deleted'); load();
                    }}>Delete</Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </Panel>
      )}

      {/* Container Inspector Drawer */}
      <Drawer open={!!insp} title={insp?.name || ''} subtitle={insp?.id} onClose={() => setInsp(null)}>
        <div className="mb-4 flex gap-1 border-b border-[#ebebeb]">
          {(['logs', 'stats', 'info'] as const).map((t) => (
            <button key={t} onClick={() => setInspTab(t)} className={`-mb-px border-b-2 px-3 py-1.5 text-[13px] font-medium capitalize ${inspTab === t ? 'border-[#171717] text-[#171717]' : 'border-transparent text-[#8f8f8f]'}`}>
              {t}
            </button>
          ))}
        </div>
        {inspTab === 'logs' && (
          <div>
            <div className="mb-2 flex flex-wrap gap-2">
              <input value={logFilter} onChange={(e) => setLogFilter(e.target.value)} placeholder="Filter logs (e.g. error, warn)…" className="flex-1 rounded-[6px] border border-[#ebebeb] px-3 py-1.5 text-[12.5px]" />
              <Button size="sm" onClick={() => setLogsPaused((v) => !v)}>{logsPaused ? 'Resume' : 'Pause'}</Button>
              <Button size="sm" onClick={() => setLogLines([])}>Clear</Button>
              <Button size="sm" onClick={() => { navigator.clipboard.writeText(filteredLogs.join('\n')); toast('Copied'); }}>Copy</Button>
              <Button size="sm" onClick={() => {
                const blob = new Blob([filteredLogs.join('\n')], { type: 'text/plain' });
                const a = document.createElement('a');
                a.href = URL.createObjectURL(blob);
                a.download = `${insp?.name || 'container'}-logs.txt`;
                a.click();
                URL.revokeObjectURL(a.href);
              }}>Download</Button>
            </div>
            <pre className="h-[460px] overflow-auto rounded-[8px] bg-[#171717] p-3.5 font-mono text-[11.5px] leading-relaxed text-[#ededed] whitespace-pre-wrap">
              {filteredLogs.join('\n') || 'Waiting for log output…'}
            </pre>
          </div>
        )}
        {inspTab === 'stats' && (
          <div className="grid grid-cols-2 gap-3">
            <div className="rounded-[8px] border border-[#ebebeb] p-4"><div className="text-[11px] uppercase text-[#8f8f8f]">CPU</div><div className="mt-1 text-[24px] font-semibold">{inspStats ? `${inspStats.cpu_percent}%` : '—'}</div></div>
            <div className="rounded-[8px] border border-[#ebebeb] p-4"><div className="text-[11px] uppercase text-[#8f8f8f]">Memory</div><div className="mt-1 text-[24px] font-semibold">{inspStats ? fmtBytes(inspStats.mem_usage_bytes) : '—'}</div></div>
            <div className="rounded-[8px] border border-[#ebebeb] p-4"><div className="text-[11px] uppercase text-[#8f8f8f]">PIDs</div><div className="mt-1 text-[24px] font-semibold">{inspStats?.pids ?? '—'}</div></div>
            <div className="rounded-[8px] border border-[#ebebeb] p-4"><div className="text-[11px] uppercase text-[#8f8f8f]">Limit</div><div className="mt-1 text-[24px] font-semibold">{inspStats ? fmtBytes(inspStats.mem_limit_bytes) : '—'}</div></div>
          </div>
        )}
        {inspTab === 'info' && inspInfo && (
          <div className="space-y-4 text-[12.5px]">
            <div className="divide-y divide-[#ebebeb] rounded-[8px] border border-[#ebebeb] px-3.5">
              <div className="flex justify-between py-2"><span className="text-[#8f8f8f]">Image</span><span className="font-mono">{inspInfo.image}</span></div>
              <div className="flex justify-between py-2"><span className="text-[#8f8f8f]">State</span><span className="font-mono">{inspInfo.state}</span></div>
              <div className="flex justify-between py-2"><span className="text-[#8f8f8f]">Restart Policy</span><span className="font-mono">{inspInfo.restart_policy}</span></div>
            </div>
            <div>
              <div className="mb-1.5 text-[12px] font-semibold text-[#4d4d4d]">Environment Variables</div>
              <pre className="max-h-56 overflow-auto rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[11.5px]">
                {(inspInfo.env || []).join('\n') || 'None'}
              </pre>
            </div>
          </div>
        )}
      </Drawer>

      {/* Create Container Wizard */}
      <Modal
        open={createOpen}
        title="Create Container"
        onClose={() => setCreateOpen(false)}
        footer={
          <>
            <Button onClick={() => setCreateOpen(false)}>Cancel</Button>
            <Button variant="primary" onClick={createContainer}>Create &amp; Start</Button>
          </>
        }
      >
        <div className="space-y-3">
          <div className="grid grid-cols-2 gap-3">
            <label className="block"><span className="mb-1 block text-[12px] text-[#4d4d4d]">Name</span><input value={newCt.name} onChange={(e) => setNewCt({ ...newCt, name: e.target.value })} placeholder="my-app" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[13px]" /></label>
            <label className="block"><span className="mb-1 block text-[12px] text-[#4d4d4d]">Image</span><input value={newCt.image} onChange={(e) => setNewCt({ ...newCt, image: e.target.value })} placeholder="nginx:alpine" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[13px]" /></label>
          </div>
          <label className="block"><span className="mb-1 block text-[12px] text-[#4d4d4d]">Ports (one per line, e.g. 8080:80)</span><textarea rows={2} value={newCt.ports} onChange={(e) => setNewCt({ ...newCt, ports: e.target.value })} className="w-full rounded-[6px] border border-[#ebebeb] p-2 font-mono text-[12px]" /></label>
          <label className="block"><span className="mb-1 block text-[12px] text-[#4d4d4d]">Environment (KEY=VAL per line)</span><textarea rows={2} value={newCt.env} onChange={(e) => setNewCt({ ...newCt, env: e.target.value })} className="w-full rounded-[6px] border border-[#ebebeb] p-2 font-mono text-[12px]" /></label>
          <label className="block"><span className="mb-1 block text-[12px] text-[#4d4d4d]">Volumes (host:container per line)</span><textarea rows={2} value={newCt.volumes} onChange={(e) => setNewCt({ ...newCt, volumes: e.target.value })} className="w-full rounded-[6px] border border-[#ebebeb] p-2 font-mono text-[12px]" /></label>
        </div>
      </Modal>

      <Modal
        open={!!limitCt}
        title={limitCt ? `Resource Limits · ${limitCt.name}` : 'Resource Limits'}
        onClose={() => setLimitCt(null)}
        footer={
          <>
            <Button onClick={() => setLimitCt(null)}>Cancel</Button>
            <Button
              variant="primary"
              onClick={async () => {
                if (!limitCt) return;
                const body: any = {};
                if (limitCt.cpus.trim()) body.cpus = Number(limitCt.cpus);
                if (limitCt.memory_mb.trim()) body.memory_mb = Number(limitCt.memory_mb);
                if (limitCt.restart) body.restart = limitCt.restart;
                try {
                  await api(`/api/docker/containers/${limitCt.id}/update`, { method: 'POST', body });
                  toast(`Updated limits on ${limitCt.name}`);
                  setLimitCt(null);
                  load();
                } catch (e: unknown) { toast(errMsg(e), 'err'); }
              }}
            >
              Apply Live
            </Button>
          </>
        }
      >
        {limitCt && (
          <div className="space-y-3">
            <p className="text-[12px] text-[#666]">Updates take effect immediately via <span className="font-mono">docker update</span> without recreating the container.</p>
            <div className="grid grid-cols-2 gap-3">
              <label className="block">
                <span className="mb-1 block text-[12px] text-[#4d4d4d]">CPU Limit (cores, optional)</span>
                <input value={limitCt.cpus} onChange={(e) => setLimitCt({ ...limitCt, cpus: e.target.value })} placeholder="e.g. 1.5" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[13px]" />
              </label>
              <label className="block">
                <span className="mb-1 block text-[12px] text-[#4d4d4d]">Memory Limit (MB, optional)</span>
                <input value={limitCt.memory_mb} onChange={(e) => setLimitCt({ ...limitCt, memory_mb: e.target.value })} placeholder="e.g. 512" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 font-mono text-[13px]" />
              </label>
            </div>
            <label className="block">
              <span className="mb-1 block text-[12px] text-[#4d4d4d]">Restart Policy</span>
              <select value={limitCt.restart} onChange={(e) => setLimitCt({ ...limitCt, restart: e.target.value })} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-1.5 text-[13px]">
                <option value="unless-stopped">unless-stopped</option>
                <option value="always">always</option>
                <option value="on-failure">on-failure</option>
                <option value="no">no</option>
              </select>
            </label>
          </div>
        )}
      </Modal>

      <ConfirmDialog
        open={!!confirmState}
        title={confirmState?.title || ''}
        message={confirmState?.message || ''}
        confirmLabel="Confirm"
        onConfirm={async () => { if (confirmState) await confirmState.onConfirm(); }}
        onClose={() => setConfirmState(null)}
      />
    </div>
  );
}
