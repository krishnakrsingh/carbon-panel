import React, { useEffect, useRef, useState } from 'react';
import { Box, Play, Plus, RefreshCw, RotateCw, Square, Trash2 } from 'lucide-react';
import { api, fmtBytes, type PageId } from '../lib/api';
import { Badge, Button, Drawer, EmptyState, Modal, PageHeader, Panel } from '../components/UI';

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
  const [inspTab, setInspTab] = useState<'logs' | 'stats' | 'info'>('logs');
  const [inspInfo, setInspInfo] = useState<any>(null);
  const [inspStats, setInspStats] = useState<any>(null);
  const [logLines, setLogLines] = useState<string[]>([]);
  const [logFilter, setLogFilter] = useState('');
  const wsRef = useRef<WebSocket | null>(null);

  const load = () => {
    api('/api/docker/containers').then((d) => setContainers(Array.isArray(d) ? d : [])).catch(() => {});
    api('/api/docker/stacks').then((d) => setStacks(Array.isArray(d) ? d : [])).catch(() => {});
    api('/api/docker/images').then((d) => setImages(Array.isArray(d) ? d : [])).catch(() => {});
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
    if (action === 'remove' && !confirm('Remove this container?')) return;
    try {
      await api(`/api/docker/containers/${id}/${action}`, { method: 'POST' });
      toast(`Container ${action} completed`);
      load();
    } catch (e: any) {
      toast(e.message, 'err');
    }
  };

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
    } catch (e: any) {
      toast(e.message, 'err');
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
        <Panel bodyClass="p-0">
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
                  {containers.map((ct) => {
                    const id = (ct.Id || '').slice(0, 12);
                    const name = ((ct.Names || [])[0] || id).replace(/^\//, '');
                    const ports = (ct.Ports || []).filter((p: any) => p.PublicPort).map((p: any) => `${p.PublicPort}→${p.PrivatePort}`).join(', ') || '—';
                    return (
                      <tr key={id} className="hover:bg-[#fafafa]">
                        <td className="px-4 py-2.5 font-mono font-medium text-[#171717]">{name}</td>
                        <td className="max-w-[220px] truncate px-4 py-2.5 font-mono text-[12px] text-[#666]">{ct.Image}</td>
                        <td className="px-4 py-2.5"><Badge tone={ct.State === 'running' ? 'ok' : 'err'}>{ct.State}</Badge></td>
                        <td className="px-4 py-2.5 font-mono text-[12px]">{ports}</td>
                        <td className="px-4 py-2.5">
                          <div className="flex justify-end gap-1">
                            <Button size="sm" title="Start" onClick={() => act(id, 'start')}><Play className="h-3 w-3" /></Button>
                            <Button size="sm" title="Stop" onClick={() => act(id, 'stop')}><Square className="h-3 w-3" /></Button>
                            <Button size="sm" title="Restart" onClick={() => act(id, 'restart')}><RotateCw className="h-3 w-3" /></Button>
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
                        <div className="inline-flex gap-1.5">
                          <Button size="sm" onClick={() => { setCmpName(s.name); setCmpYaml(s.yaml); }}>Edit</Button>
                          <Button size="sm" onClick={() => { setEnvStack(envStack === s.name ? null : s.name); setEnvText(''); }}>Env / Publish</Button>
                          <Button size="sm" variant="danger" onClick={async () => {
                            if (!confirm(`Remove stack ${s.name}?`)) return;
                            await api(`/api/docker/stacks/${encodeURIComponent(s.name)}`, { method: 'DELETE' });
                            toast('Stack removed'); load();
                          }}>Remove</Button>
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
                    } catch (e: any) { toast(e.message, 'err'); }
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
                    } catch (e: any) { toast(e.message, 'err'); }
                  }}>Publish domain</Button>
                </div>
              </div>
            </Panel>
          )}
          <Panel title="Deploy / Update Stack">
            <div className="space-y-3">
              <input value={cmpName} onChange={(e) => setCmpName(e.target.value)} placeholder="stack-name" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
              <textarea rows={9} value={cmpYaml} onChange={(e) => setCmpYaml(e.target.value)} placeholder={"services:\n  web:\n    image: nginx:alpine\n    ports:\n      - \"8080:80\""} className="w-full rounded-[6px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[12px]" />
              <Button variant="primary" onClick={async () => {
                try {
                  await api('/api/docker/compose/deploy', { method: 'POST', body: { name: cmpName, yaml: cmpYaml } as any });
                  toast(`Deployed stack ${cmpName}`); load();
                } catch (e: any) { toast(e.message, 'err'); }
              }}>Deploy Stack</Button>
            </div>
          </Panel>
        </div>
      )}

      {tab === 'images' && (
        <Panel
          title="Docker Images"
          actions={
            <div className="flex gap-2">
              <input value={pullImg} onChange={(e) => setPullImg(e.target.value)} placeholder="nginx:alpine" className="h-7 w-44 rounded-[6px] border border-[#ebebeb] px-2.5 font-mono text-[12px]" />
              <Button size="sm" variant="primary" onClick={async () => {
                if (!pullImg.trim()) return;
                toast(`Pulling ${pullImg}…`);
                try { await api('/api/docker/images/pull', { method: 'POST', body: { image: pullImg } as any }); toast('Image pulled'); setPullImg(''); load(); } catch (e: any) { toast(e.message, 'err'); }
              }}>Pull</Button>
              <Button size="sm" variant="danger" onClick={async () => {
                if (!confirm('Prune all unused images?')) return;
                await api('/api/docker/images/prune', { method: 'POST' }); toast('Images pruned'); load();
              }}>Prune</Button>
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
            <div className="mb-2 flex gap-2">
              <input value={logFilter} onChange={(e) => setLogFilter(e.target.value)} placeholder="Filter logs…" className="flex-1 rounded-[6px] border border-[#ebebeb] px-3 py-1.5 text-[12.5px]" />
              <Button size="sm" onClick={() => { navigator.clipboard.writeText(filteredLogs.join('\n')); toast('Copied'); }}>Copy</Button>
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
    </div>
  );
}
