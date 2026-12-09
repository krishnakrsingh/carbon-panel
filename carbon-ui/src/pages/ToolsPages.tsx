import React, { useEffect, useRef, useState } from 'react';
import {
  Archive, Copy, Download, Folder, FolderPlus, Globe, HardDrive, Plus, RefreshCw, Trash2, Upload, Wifi,
} from 'lucide-react';
import { api, fmtBytes, fmtTime } from '../lib/api';
import { Badge, Button, EmptyState, Modal, PageHeader, Panel } from '../components/UI';

// ---- FILES ----
export function FilesPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [cwd, setCwd] = useState('/home/arduino');
  const [entries, setEntries] = useState<any[]>([]);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [search, setSearch] = useState('');
  const [uploadPct, setUploadPct] = useState<number | null>(null);
  const [editFile, setEditFile] = useState<{ path: string; name: string; content: string } | null>(null);
  const [previewImg, setPreviewImg] = useState<{ path: string; name: string } | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);

  const load = (dir = cwd, q = search) => {
    setSelected(new Set());
    if (q.trim()) {
      api(`/api/files/search?path=${encodeURIComponent(dir)}&q=${encodeURIComponent(q)}`)
        .then((d) => setEntries((d.results || d || []).map((x: any) => typeof x === 'string' ? { name: x, full: x, is_dir: false, size_bytes: 0 } : x)))
        .catch(() => {});
    } else {
      api(`/api/files/list?path=${encodeURIComponent(dir)}`).then((d) => setEntries(d.entries || [])).catch((e) => toast(e.message, 'err'));
    }
  };

  useEffect(() => { load(cwd, ''); setSearch(''); }, [cwd]);

  const upload = async (files: FileList | null) => {
    if (!files || !files.length) return;
    for (const f of Array.from(files)) {
      await new Promise<void>((resolve, reject) => {
        const xhr = new XMLHttpRequest();
        xhr.open('POST', `/api/files/upload?dir=${encodeURIComponent(cwd)}&name=${encodeURIComponent(f.name)}`);
        xhr.withCredentials = true;
        xhr.upload.onprogress = (ev) => { if (ev.lengthComputable) setUploadPct(Math.round((ev.loaded / ev.total) * 100)); };
        xhr.onload = () => xhr.status < 300 ? resolve() : reject(new Error(xhr.responseText));
        xhr.onerror = () => reject(new Error('Network error'));
        xhr.send(f);
      }).then(() => toast(`Uploaded ${f.name}`)).catch((e) => toast(e.message, 'err'));
    }
    setUploadPct(null);
    load();
  };

  const parts = cwd.split('/').filter(Boolean);
  const joinPath = (name: string) => (cwd === '/' ? '' : cwd) + '/' + name;

  return (
    <div>
      <PageHeader
        title="Files"
        subtitle="Browse, upload, edit, compress, extract, and manage permissions on the server."
        actions={
          <div className="flex flex-wrap items-center gap-2">
            <input value={search} onChange={(e) => setSearch(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && load(cwd, search)} placeholder="Search…" className="h-8 w-40 rounded-[6px] border border-[#ebebeb] bg-white px-2.5 text-[12.5px]" />
            <Button size="sm" onClick={async () => {
              const name = prompt('New folder name:');
              if (!name?.trim()) return;
              await api('/api/files/mkdir', { method: 'POST', body: { path: joinPath(name.trim()) } as any });
              toast('Folder created'); load();
            }}><FolderPlus className="h-3.5 w-3.5" /> New Folder</Button>
            <input ref={fileInput} type="file" multiple className="hidden" onChange={(e) => upload(e.target.files)} />
            <Button size="sm" variant="primary" onClick={() => fileInput.current?.click()}><Upload className="h-3.5 w-3.5" /> Upload</Button>
            <Button size="sm" onClick={() => load()}><RefreshCw className="h-3.5 w-3.5" /></Button>
          </div>
        }
      />

      <Panel
        title={
          <div className="flex flex-wrap items-center gap-1 font-mono text-[12px]">
            <button onClick={() => setCwd('/')} className="rounded px-1.5 py-0.5 hover:bg-[#f2f2f2]">/</button>
            {parts.map((p, i) => {
              const full = '/' + parts.slice(0, i + 1).join('/');
              return <React.Fragment key={full}><span className="text-[#a1a1a1]">/</span><button onClick={() => setCwd(full)} className="rounded px-1.5 py-0.5 hover:bg-[#f2f2f2]">{p}</button></React.Fragment>;
            })}
          </div>
        }
        actions={
          <div className="flex items-center gap-2">
            {selected.size > 0 && (
              <>
                <span className="text-[12px] font-medium text-[#171717]">{selected.size} selected</span>
                <Button size="sm" onClick={async () => {
                  const out = prompt('Archive output path:', joinPath('archive.tar.gz'));
                  if (!out) return;
                  await api('/api/files/compress', { method: 'POST', body: { paths: Array.from(selected), output: out } as any });
                  toast('Archive created'); load();
                }}><Archive className="h-3 w-3" /> Compress</Button>
                <Button size="sm" variant="danger" onClick={async () => {
                  if (!confirm(`Delete ${selected.size} item(s)?`)) return;
                  await api('/api/files/bulk-delete', { method: 'POST', body: { paths: Array.from(selected) } as any });
                  toast('Deleted'); load();
                }}><Trash2 className="h-3 w-3" /> Delete</Button>
              </>
            )}
            <Button size="sm" onClick={() => { navigator.clipboard.writeText(cwd); toast('Path copied'); }}><Copy className="h-3 w-3" /></Button>
          </div>
        }
        bodyClass="p-0"
      >
        {uploadPct != null && (
          <div className="flex items-center gap-3 border-b border-[#ebebeb] bg-[#fafafa] px-4 py-2 text-[12px]">
            <span>Uploading… {uploadPct}%</span>
            <div className="h-1.5 flex-1 overflow-hidden rounded-full bg-[#ebebeb]"><div className="h-full bg-[#0070f3]" style={{ width: `${uploadPct}%` }} /></div>
          </div>
        )}
        <div
          className="overflow-x-auto"
          onDragOver={(e) => e.preventDefault()}
          onDrop={(e) => { e.preventDefault(); upload(e.dataTransfer.files); }}
        >
          <table className="w-full text-left text-[12.5px]">
            <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
              <tr><th className="w-8 px-4 py-2"></th><th className="px-4 py-2">Name</th><th className="px-4 py-2">Size</th><th className="px-4 py-2">Modified</th><th className="px-4 py-2 text-right">Actions</th></tr>
            </thead>
            <tbody className="divide-y divide-[#ebebeb]">
              {entries.map((e) => {
                const full = e.full || joinPath(e.name);
                const isImg = /\.(png|jpe?g|webp|svg|gif)$/i.test(e.name);
                const isArc = /\.(tar\.gz|tgz|zip)$/i.test(e.name);
                return (
                  <tr key={full} className="hover:bg-[#fafafa]">
                    <td className="px-4 py-2">
                      <input type="checkbox" checked={selected.has(full)} onChange={(ev) => {
                        const next = new Set(selected);
                        ev.target.checked ? next.add(full) : next.delete(full);
                        setSelected(next);
                      }} className="h-3.5 w-3.5 accent-[#171717]" />
                    </td>
                    <td className="px-4 py-2 font-mono">
                      {e.is_dir ? (
                        <button onClick={() => setCwd(full)} className="inline-flex items-center gap-2 font-medium text-[#171717] hover:text-[#0070f3]">
                          <Folder className="h-3.5 w-3.5 text-[#0070f3]" /> {e.name}
                        </button>
                      ) : <span className="text-[#333]">{e.name}</span>}
                    </td>
                    <td className="px-4 py-2 font-mono text-[#666]">{e.is_dir ? '—' : fmtBytes(e.size_bytes)}</td>
                    <td className="px-4 py-2 font-mono text-[11.5px] text-[#8f8f8f]">{e.modified_epoch ? fmtTime(e.modified_epoch) : '—'}</td>
                    <td className="px-4 py-2 text-right">
                      <div className="inline-flex flex-wrap justify-end gap-1">
                        {isImg && <Button size="sm" onClick={() => setPreviewImg({ path: full, name: e.name })}>View</Button>}
                        {!e.is_dir && !isImg && <Button size="sm" onClick={async () => {
                          const d = await api(`/api/files/read?path=${encodeURIComponent(full)}`);
                          setEditFile({ path: full, name: e.name, content: d.content || '' });
                        }}>Edit</Button>}
                        {!e.is_dir && <a href={`/api/files/download?path=${encodeURIComponent(full)}`} download className="inline-flex h-7 items-center rounded-[6px] border border-[#ebebeb] bg-white px-2 text-xs hover:bg-[#f2f2f2]"><Download className="h-3 w-3" /></a>}
                        <Button size="sm" onClick={async () => {
                          const mode = prompt(`Set octal permissions for ${e.name}:`, '0644');
                          if (!mode) return;
                          try { await api('/api/files/chmod', { method: 'POST', body: { path: full, mode } as any }); toast(`chmod ${mode}`); } catch (err: any) { toast(err.message, 'err'); }
                        }}>chmod</Button>
                        {isArc && <Button size="sm" onClick={async () => {
                          await api('/api/files/extract', { method: 'POST', body: { path: full, dest: cwd } as any });
                          toast('Extracted'); load();
                        }}>Extract</Button>}
                        <Button size="sm" variant="danger" onClick={async () => {
                          if (!confirm(`Delete ${e.name}?`)) return;
                          await api(`/api/files/delete?path=${encodeURIComponent(full)}`, { method: 'DELETE' });
                          toast('Deleted'); load();
                        }}><Trash2 className="h-3 w-3" /></Button>
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      </Panel>

      <Modal open={!!editFile} title={editFile ? `Edit ${editFile.name}` : ''} onClose={() => setEditFile(null)} wide footer={
        <>
          <Button onClick={() => setEditFile(null)}>Close</Button>
          <Button variant="primary" onClick={async () => {
            if (!editFile) return;
            try { await api('/api/files/write', { method: 'POST', body: { path: editFile.path, content: editFile.content } as any }); toast('Saved'); } catch (e: any) { toast(e.message, 'err'); }
          }}>Save (Ctrl+S)</Button>
        </>
      }>
        <textarea
          rows={20}
          value={editFile?.content || ''}
          onChange={(e) => editFile && setEditFile({ ...editFile, content: e.target.value })}
          onKeyDown={async (e) => {
            if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's' && editFile) {
              e.preventDefault();
              await api('/api/files/write', { method: 'POST', body: { path: editFile.path, content: editFile.content } as any });
              toast('Saved');
            }
          }}
          className="w-full rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[12px] leading-relaxed outline-none"
        />
      </Modal>

      <Modal open={!!previewImg} title={previewImg?.name || ''} onClose={() => setPreviewImg(null)} wide>
        {previewImg && <img src={`/api/files/download?path=${encodeURIComponent(previewImg.path)}`} className="mx-auto max-h-[65vh] rounded-[8px] border border-[#ebebeb]" />}
      </Modal>
    </div>
  );
}

// ---- BACKUPS ----
export function BackupsPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [list, setList] = useState<any[]>([]);
  const [creating, setCreating] = useState(false);
  const load = () => api('/api/backups').then((d) => setList(Array.isArray(d) ? d : [])).catch(() => {});
  useEffect(() => { load(); }, []);

  const create = async (target: string, label: string) => {
    setCreating(true);
    try { await api('/api/backups/create', { method: 'POST', body: { target, label } as any }); toast('Backup snapshot created'); load(); } catch (e: any) { toast(e.message, 'err'); } finally { setCreating(false); }
  };

  return (
    <div>
      <PageHeader
        title="Backups & Snapshots"
        subtitle="Create downloadable tar.gz snapshots of Carbon configuration and Compose stacks."
        actions={
          <div className="flex gap-2">
            <Button size="sm" disabled={creating} onClick={() => create('config', 'config')}>Snapshot Config</Button>
            <Button size="sm" variant="primary" disabled={creating} onClick={() => create('compose', 'stacks')}>Snapshot Compose Stacks</Button>
          </div>
        }
      />
      <Panel bodyClass="p-0">
        {list.length === 0 ? (
          <EmptyState icon={<Archive className="h-5 w-5" />} title="No snapshots yet" desc="Create a snapshot of /etc/carbon-panel or your Compose stacks." />
        ) : (
          <table className="w-full text-left text-[13px]">
            <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
              <tr><th className="px-4 py-2">Archive</th><th className="px-4 py-2">Size</th><th className="px-4 py-2">Created</th><th className="px-4 py-2 text-right">Actions</th></tr>
            </thead>
            <tbody className="divide-y divide-[#ebebeb]">
              {list.map((b) => (
                <tr key={b.name} className="hover:bg-[#fafafa]">
                  <td className="px-4 py-2.5 font-mono font-medium">{b.name}</td>
                  <td className="px-4 py-2.5 font-mono text-[#666]">{fmtBytes(b.size_bytes)}</td>
                  <td className="px-4 py-2.5 font-mono text-[12px] text-[#8f8f8f]">{fmtTime(b.modified_epoch)}</td>
                  <td className="px-4 py-2.5 text-right">
                    <div className="inline-flex gap-1.5">
                      <a href={`/api/backups/${encodeURIComponent(b.name)}/download`} className="inline-flex h-7 items-center gap-1 rounded-[6px] border border-[#ebebeb] bg-white px-2.5 text-xs hover:bg-[#f2f2f2]"><Download className="h-3 w-3" /> Download</a>
                      <Button size="sm" variant="danger" onClick={async () => {
                        if (!confirm(`Delete ${b.name}?`)) return;
                        await api(`/api/backups/${encodeURIComponent(b.name)}`, { method: 'DELETE' }); toast('Deleted'); load();
                      }}><Trash2 className="h-3 w-3" /></Button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>
    </div>
  );
}

// ---- TERMINAL ----
declare global { interface Window { Terminal: any; FitAddon: any; } }
const QUICK_CMDS = ['docker ps', 'free -h', 'df -h', 'ip addr', 'journalctl -n 40 --no-pager'];

export function TerminalPage() {
  const [ready, setReady] = useState(false);
  const [tabs, setTabs] = useState<{ id: string; label: string }[]>([]);
  const [active, setActive] = useState('');
  const holderRef = useRef<HTMLDivElement>(null);
  const termMap = useRef<Record<string, { term: any; fit: any; ws: WebSocket; el: HTMLDivElement }>>({});

  useEffect(() => {
    let alive = true;
    const loadScript = (src: string) => new Promise((res, rej) => {
      if (document.querySelector(`script[src="${src}"]`)) return res(true);
      const s = document.createElement('script'); s.src = src; s.onload = res; s.onerror = rej; document.head.appendChild(s);
    });
    if (!document.querySelector('link[href="/vendor/xterm.css"]')) {
      const l = document.createElement('link'); l.rel = 'stylesheet'; l.href = '/vendor/xterm.css'; document.head.appendChild(l);
    }
    Promise.all([loadScript('/vendor/xterm.js'), loadScript('/vendor/addon-fit.js')]).then(() => { if (alive) setReady(true); });
    return () => {
      alive = false;
      Object.values(termMap.current).forEach((t) => { try { t.ws.close(); t.term.dispose(); } catch {} });
    };
  }, []);

  const addTab = () => {
    if (!holderRef.current || !window.Terminal) return;
    const id = 't' + Date.now();
    const label = `Shell ${tabs.length + 1}`;
    const el = document.createElement('div');
    el.style.width = '100%'; el.style.height = '100%';
    holderRef.current.appendChild(el);
    const term = new window.Terminal({ fontSize: 13, cursorBlink: true, fontFamily: 'Geist Mono, monospace', theme: { background: '#171717', foreground: '#ededed', cursor: '#0070f3' } });
    const fit = new window.FitAddon.FitAddon();
    term.loadAddon(fit); term.open(el); fit.fit();
    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
    const ws = new WebSocket(`${proto}//${location.host}/api/terminal/ws`);
    ws.binaryType = 'arraybuffer';
    const resize = () => { if (ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify({ type: 'resize', cols: term.cols, rows: term.rows })); };
    ws.onopen = () => { resize(); term.focus(); };
    ws.onmessage = (ev) => term.write(ev.data instanceof ArrayBuffer ? new Uint8Array(ev.data) : ev.data);
    ws.onclose = () => term.write('\r\n\x1b[90m[session closed]\x1b[0m\r\n');
    term.onData((d: string) => { if (ws.readyState === WebSocket.OPEN) ws.send(d); });
    termMap.current[id] = { term, fit, ws, el };
    setTabs((p) => [...p, { id, label }]);
    setActive(id);
  };

  useEffect(() => { if (ready && tabs.length === 0) addTab(); }, [ready]);

  useEffect(() => {
    Object.entries(termMap.current).forEach(([id, t]) => {
      t.el.style.display = id === active ? 'block' : 'none';
      if (id === active) setTimeout(() => { t.fit.fit(); t.term.focus(); }, 20);
    });
  }, [active, tabs]);

  return (
    <div>
      <PageHeader
        title="Terminal"
        subtitle="Multi-tab interactive Linux shell over WebSocket PTY."
        actions={<Button size="sm" variant="primary" onClick={addTab}><Plus className="h-3.5 w-3.5" /> New Tab</Button>}
      />
      <div className="overflow-hidden rounded-[10px] border border-[#ebebeb] bg-white">
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[#ebebeb] px-3 py-2">
          <div className="flex gap-1.5">
            {tabs.map((t) => (
              <button key={t.id} onClick={() => setActive(t.id)} className={`rounded-[6px] border px-2.5 py-1 text-[12px] font-medium ${active === t.id ? 'border-[#171717] bg-[#171717] text-white' : 'border-[#ebebeb] bg-[#fafafa] text-[#4d4d4d]'}`}>
                {t.label}
              </button>
            ))}
          </div>
          <div className="flex flex-wrap gap-1.5">
            {QUICK_CMDS.map((cmd) => (
              <button key={cmd} onClick={() => {
                const cur = termMap.current[active];
                if (cur && cur.ws.readyState === WebSocket.OPEN) { cur.ws.send(cmd + '\n'); cur.term.focus(); }
              }} className="rounded-full border border-[#ebebeb] bg-[#fafafa] px-2.5 py-0.5 font-mono text-[11px] text-[#4d4d4d] hover:border-[#171717]">
                {cmd}
              </button>
            ))}
          </div>
        </div>
        <div ref={holderRef} className="h-[calc(100vh-250px)] min-h-[380px] bg-[#171717] p-3" />
      </div>
    </div>
  );
}

// ---- DEPLOYMENTS ----
export function DeploysPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [list, setList] = useState<any[]>([]);
  const [open, setOpen] = useState(false);
  const [form, setForm] = useState({ name: '', repo_url: '', branch: 'main', compose_file: 'docker-compose.yml' });
  const load = () => api('/api/deploys').then((d) => setList(Array.isArray(d) ? d : [])).catch(() => {});
  useEffect(() => { load(); }, []);

  return (
    <div>
      <PageHeader title="Deployments" subtitle="Git webhook auto-deploy pipelines with HMAC-SHA256 verification." actions={<Button size="sm" variant="primary" onClick={() => setOpen(true)}><Plus className="h-3.5 w-3.5" /> New Pipeline</Button>} />
      <Panel bodyClass="p-0">
        {list.length === 0 ? <EmptyState icon={<RefreshCw className="h-5 w-5" />} title="No deploy pipelines" desc="Connect a Git repository to pull and redeploy Docker Compose on every push." /> : (
          <table className="w-full text-left text-[13px]">
            <tbody className="divide-y divide-[#ebebeb]">
              {list.map((p) => (
                <tr key={p.id}>
                  <td className="px-4 py-2.5 font-mono font-medium">{p.name}</td>
                  <td className="px-4 py-2.5 font-mono text-[12px] text-[#666]">{p.repo_url}</td>
                  <td className="px-4 py-2.5"><Badge tone={p.last_status === 'ok' ? 'ok' : 'neutral'}>{p.last_status || 'idle'}</Badge></td>
                  <td className="px-4 py-2.5 text-right">
                    <div className="inline-flex gap-1.5">
                      <Button size="sm" onClick={() => { navigator.clipboard.writeText(`${location.origin}/api/hooks/deploy/${p.id}`); toast('Webhook URL copied'); }}>URL</Button>
                      <Button size="sm" variant="primary" onClick={async () => { await api(`/api/deploys/${p.id}/trigger`, { method: 'POST' }); toast('Triggered'); load(); }}>Deploy</Button>
                      <Button size="sm" variant="danger" onClick={async () => { await api(`/api/deploys/${p.id}`, { method: 'DELETE' }); toast('Deleted'); load(); }}><Trash2 className="h-3 w-3" /></Button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>
      <Modal open={open} title="New Deploy Pipeline" onClose={() => setOpen(false)} footer={
        <>
          <Button onClick={() => setOpen(false)}>Cancel</Button>
          <Button variant="primary" onClick={async () => {
            await api('/api/deploys', { method: 'POST', body: form as any }); toast('Created'); setOpen(false); load();
          }}>Create</Button>
        </>
      }>
        <div className="space-y-3">
          <input value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} placeholder="Pipeline name" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]" />
          <input value={form.repo_url} onChange={(e) => setForm({ ...form, repo_url: e.target.value })} placeholder="https://github.com/user/repo.git" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
          <div className="grid grid-cols-2 gap-3">
            <input value={form.branch} onChange={(e) => setForm({ ...form, branch: e.target.value })} placeholder="main" className="rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
            <input value={form.compose_file} onChange={(e) => setForm({ ...form, compose_file: e.target.value })} placeholder="docker-compose.yml" className="rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
          </div>
        </div>
      </Modal>
    </div>
  );
}

// ---- DOMAINS & TUNNELS ----
export function TunnelsPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [data, setData] = useState<any>({ routes: [] });
  const [sub, setSub] = useState('');
  const [svc, setSvc] = useState('http://127.0.0.1:8080');
  const load = () => api('/api/tunnels/routes').then(setData).catch(() => {});
  useEffect(() => { load(); }, []);

  return (
    <div>
      <PageHeader
        title="Domains & Tunnels"
        subtitle="Publish local apps to your domain over Cloudflare Tunnel with zero open inbound ports."
        actions={
          <div className="flex items-center gap-2">
            <Badge tone={data.cloudflared === 'active' ? 'ok' : 'err'}>cloudflared: {data.cloudflared || '—'}</Badge>
            <Button size="sm" onClick={async () => {
              try { const r = await api('/api/tunnels/test', { method: 'POST' }); toast(`Connected: ${r.tunnel_name || 'tunnel'}`); } catch (e: any) { toast(e.message, 'err'); }
            }}>Test Connection</Button>
          </div>
        }
      />
      {data.configured && (
        <Panel title="Publish New Route" className="mb-4">
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
            <input value={sub} onChange={(e) => setSub(e.target.value)} placeholder="subdomain (e.g. app)" className="rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
            <input value={svc} onChange={(e) => setSvc(e.target.value)} placeholder="http://127.0.0.1:8080" className="rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
            <Button variant="primary" onClick={async () => {
              try { await api('/api/tunnels/publish', { method: 'POST', body: { subdomain: sub, service: svc, protect_access: true } as any }); toast('Route published'); setSub(''); load(); } catch (e: any) { toast(e.message, 'err'); }
            }}>Publish Route</Button>
          </div>
        </Panel>
      )}
      <Panel title="Published Routes" bodyClass="p-0">
        {(data.routes || []).length === 0 ? (
          <EmptyState icon={<Globe className="h-5 w-5" />} title={data.configured ? 'No routes yet' : 'Cloudflare API token not configured'} desc="Add a scoped Cloudflare API token in Settings to manage public tunnel routes from this panel." />
        ) : (
          <table className="w-full text-left text-[13px]">
            <tbody className="divide-y divide-[#ebebeb]">
              {(data.routes || []).map((r: any) => (
                <tr key={r.hostname}>
                  <td className="px-4 py-2.5 font-mono text-[#0070f3]"><a href={`https://${r.hostname}`} target="_blank" rel="noreferrer">{r.hostname}</a></td>
                  <td className="px-4 py-2.5 font-mono text-[#666]">{r.service}</td>
                  <td className="px-4 py-2.5 text-right"><Button size="sm" variant="danger" onClick={async () => {
                    await api(`/api/tunnels/route?hostname=${encodeURIComponent(r.hostname)}`, { method: 'DELETE' }); toast('Removed'); load();
                  }}>Remove</Button></td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>
    </div>
  );
}

// ---- CRON JOBS ----
export function CronPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [list, setList] = useState<any[]>([]);
  const [open, setOpen] = useState(false);
  const [form, setForm] = useState({ name: '', command: '', interval_mins: 60 });
  const load = () => api('/api/crons').then((d) => setList(Array.isArray(d) ? d : [])).catch(() => {});
  useEffect(() => { load(); }, []);

  return (
    <div>
      <PageHeader title="Cron Jobs" subtitle="Schedule recurring maintenance scripts and health checks." actions={<Button size="sm" variant="primary" onClick={() => setOpen(true)}><Plus className="h-3.5 w-3.5" /> New Job</Button>} />
      <Panel bodyClass="p-0">
        {list.length === 0 ? <div className="p-8 text-center text-[13px] text-[#8f8f8f]">No scheduled jobs yet.</div> : (
          <table className="w-full text-left text-[13px]">
            <tbody className="divide-y divide-[#ebebeb]">
              {list.map((j) => (
                <tr key={j.id}>
                  <td className="px-4 py-2.5 font-medium">{j.name}</td>
                  <td className="px-4 py-2.5 font-mono text-[12px] text-[#666]">{j.command}</td>
                  <td className="px-4 py-2.5 font-mono">{j.interval_mins}m</td>
                  <td className="px-4 py-2.5 text-right">
                    <div className="inline-flex gap-1.5">
                      <Button size="sm" onClick={async () => { await api(`/api/crons/${j.id}/run`, { method: 'POST' }); toast('Executed'); load(); }}>Run</Button>
                      <Button size="sm" variant="danger" onClick={async () => { await api(`/api/crons/${j.id}`, { method: 'DELETE' }); toast('Deleted'); load(); }}><Trash2 className="h-3 w-3" /></Button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>
      <Modal open={open} title="New Cron Job" onClose={() => setOpen(false)} footer={<><Button onClick={() => setOpen(false)}>Cancel</Button><Button variant="primary" onClick={async () => { await api('/api/crons', { method: 'POST', body: form as any }); toast('Created'); setOpen(false); load(); }}>Create</Button></>}>
        <div className="space-y-3">
          <input value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} placeholder="Job name" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]" />
          <input value={form.command} onChange={(e) => setForm({ ...form, command: e.target.value })} placeholder="Shell command" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
          <input type="number" min={1} value={form.interval_mins} onChange={(e) => setForm({ ...form, interval_mins: Number(e.target.value) || 60 })} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
        </div>
      </Modal>
    </div>
  );
}

// ---- HARDWARE & WI-FI ----
export function HardwarePage() {
  const [info, setInfo] = useState<any>(null);
  useEffect(() => { api('/api/network/wifi').then(setInfo).catch(() => {}); }, []);

  return (
    <div>
      <PageHeader title="Hardware & Wi-Fi" subtitle="Network interfaces, wireless signal scan, USB devices, and Arduino tooling." />
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <Panel title="Network Interfaces" bodyClass="p-0">
          <table className="w-full text-left text-[12.5px]">
            <tbody className="divide-y divide-[#ebebeb]">
              {(info?.interfaces || []).map((i: any) => (
                <tr key={i.name}>
                  <td className="px-4 py-2 font-mono font-medium">{i.name}</td>
                  <td className="px-4 py-2"><Badge tone={i.state === 'UP' ? 'ok' : 'neutral'}>{i.state}</Badge></td>
                  <td className="px-4 py-2 font-mono text-[11.5px] text-[#666]">{i.addrs || '—'}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </Panel>

        <Panel title="Wi-Fi Networks" bodyClass="p-0">
          {(info?.networks || []).length === 0 ? <div className="p-6 text-[13px] text-[#8f8f8f]">No cached Wi-Fi scan results.</div> : (
            <table className="w-full text-left text-[12.5px]">
              <tbody className="divide-y divide-[#ebebeb]">
                {(info?.networks || []).map((n: any, idx: number) => (
                  <tr key={idx}>
                    <td className="px-4 py-2 font-medium"><Wifi className="mr-1.5 inline h-3.5 w-3.5 text-[#0070f3]" />{n.ssid} {n.active && <Badge tone="ok" className="ml-1">connected</Badge>}</td>
                    <td className="px-4 py-2 font-mono text-[#666]">{n.signal}%</td>
                    <td className="px-4 py-2 font-mono text-[11.5px] text-[#8f8f8f]">{n.security}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </Panel>

        <Panel title="Arduino Tooling">
          <div className="flex items-center gap-2 font-mono text-[12.5px]">
            <HardDrive className="h-4 w-4 text-[#0070f3]" />
            <span>{info?.arduino_cli || 'arduino-cli not detected'}</span>
          </div>
        </Panel>

        <Panel title="USB Devices">
          <pre className="max-h-48 overflow-auto font-mono text-[11.5px] leading-relaxed text-[#4d4d4d]">
            {(info?.usb_devices || []).join('\n') || 'lsusb output unavailable.'}
          </pre>
        </Panel>
      </div>
    </div>
  );
}

// ---- ACTIVITY ----
export function ActivityPage() {
  const [list, setList] = useState<any[]>([]);
  const load = () => api('/api/activity').then((d) => setList(Array.isArray(d) ? d : [])).catch(() => {});
  useEffect(() => { load(); }, []);

  return (
    <div>
      <PageHeader title="Activity" subtitle="Audit trail of recent actions performed in Carbon Panel." actions={<Button size="sm" onClick={load}><RefreshCw className="h-3.5 w-3.5" /></Button>} />
      <Panel bodyClass="p-0">
        {list.length === 0 ? <div className="p-8 text-center text-[13px] text-[#8f8f8f]">No activity recorded yet.</div> : (
          <table className="w-full text-left text-[12.5px]">
            <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
              <tr><th className="px-4 py-2">Time</th><th className="px-4 py-2">Area</th><th className="px-4 py-2">Detail</th></tr>
            </thead>
            <tbody className="divide-y divide-[#ebebeb]">
              {list.map((a, i) => (
                <tr key={i}>
                  <td className="px-4 py-2 font-mono text-[#8f8f8f]">{fmtTime(a.ts)}</td>
                  <td className="px-4 py-2"><Badge tone={a.status === 'ok' ? 'ok' : 'err'}>{a.action}</Badge></td>
                  <td className="px-4 py-2 font-mono">{a.detail}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>
    </div>
  );
}

// ---- SETTINGS ----
export function SettingsPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [pwOld, setPwOld] = useState('');
  const [pwNew, setPwNew] = useState('');
  const [cf, setCf] = useState({ account_id: '', zone_id: '', zone_name: '', tunnel_id: '', api_token: '', has_token: false });

  useEffect(() => {
    api('/api/tunnels/config').then((d) => setCf((p) => ({ ...p, ...d, api_token: '' }))).catch(() => {});
  }, []);

  return (
    <div>
      <PageHeader title="Settings" subtitle="Manage panel credentials and Cloudflare API integration." />
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <Panel title="Account Password">
          <div className="space-y-3">
            <input type="password" value={pwOld} onChange={(e) => setPwOld(e.target.value)} placeholder="Current password" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]" />
            <input type="password" value={pwNew} onChange={(e) => setPwNew(e.target.value)} placeholder="New password" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]" />
            <Button variant="primary" onClick={async () => {
              try { await api('/api/auth/password', { method: 'POST', body: { current_password: pwOld, new_password: pwNew } as any }); toast('Password updated'); setPwOld(''); setPwNew(''); } catch (e: any) { toast(e.message, 'err'); }
            }}>Update Password</Button>
          </div>
        </Panel>
        <Panel title="Cloudflare API" actions={<Button size="sm" onClick={async () => {
          try { const r = await api('/api/tunnels/test', { method: 'POST' }); toast(`Connected: ${r.tunnel_name || 'tunnel'}`); } catch (e: any) { toast(e.message, 'err'); }
        }}>Test Connection</Button>}>
          <div className="space-y-3">
            <input value={cf.account_id} onChange={(e) => setCf({ ...cf, account_id: e.target.value })} placeholder="Account ID" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <input value={cf.zone_id} onChange={(e) => setCf({ ...cf, zone_id: e.target.value })} placeholder="Zone ID" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <input value={cf.zone_name} onChange={(e) => setCf({ ...cf, zone_name: e.target.value })} placeholder="Zone Name (e.g. example.com)" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <input value={cf.tunnel_id} onChange={(e) => setCf({ ...cf, tunnel_id: e.target.value })} placeholder="Tunnel ID" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <input type="password" value={cf.api_token} onChange={(e) => setCf({ ...cf, api_token: e.target.value })} placeholder={cf.has_token ? 'Token saved (paste to replace)' : 'Scoped API Token'} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <Button variant="primary" onClick={async () => {
              try { await api('/api/tunnels/config', { method: 'POST', body: cf as any }); toast('Cloudflare settings saved'); } catch (e: any) { toast(e.message, 'err'); }
            }}>Save Cloudflare Config</Button>
          </div>
        </Panel>
      </div>
    </div>
  );
}
