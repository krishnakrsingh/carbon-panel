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
  const [policies, setPolicies] = useState<any[]>([]);
  const [policyForm, setPolicyForm] = useState({ name: '', target: 'config', interval: 'daily', retention: '7', destination: '' });
  const load = () => api('/api/backups').then((d) => setList(Array.isArray(d) ? d : [])).catch(() => {});
  const loadPolicies = () => api('/api/backups/policies').then((d) => setPolicies(Array.isArray(d) ? d : [])).catch(() => {});
  useEffect(() => { load(); loadPolicies(); }, []);

  const restore = async (name: string) => {
    const targetDir = prompt(`Restore ${name} into which directory?`, '/home/arduino/restored');
    if (!targetDir) return;
    try {
      const r = await api<any>(`/api/backups/${encodeURIComponent(name)}/restore`, { method: 'POST', body: { target_dir: targetDir } as any });
      toast(`Restored ${r.entries ?? 0} entries into ${targetDir}`);
    } catch (e: any) { toast(e.message, 'err'); }
  };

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
                      <Button size="sm" onClick={() => restore(b.name)}>Restore</Button>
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

      <Panel title="Backup Policies" bodyClass="p-0">
        <div className="border-b border-[#ebebeb] p-3">
          <div className="flex flex-wrap items-center gap-2">
            <input value={policyForm.name} onChange={(e) => setPolicyForm({ ...policyForm, name: e.target.value })} placeholder="Policy name" className="h-8 w-40 rounded-[6px] border border-[#ebebeb] px-2.5 text-[12.5px]" />
            <select value={policyForm.target} onChange={(e) => setPolicyForm({ ...policyForm, target: e.target.value })} className="h-8 rounded-[6px] border border-[#ebebeb] px-2 text-[12.5px]">
              <option value="config">Config</option>
              <option value="compose">Compose stacks</option>
            </select>
            <select value={policyForm.interval} onChange={(e) => setPolicyForm({ ...policyForm, interval: e.target.value })} className="h-8 rounded-[6px] border border-[#ebebeb] px-2 text-[12.5px]">
              <option value="daily">Daily</option>
              <option value="weekly">Weekly</option>
            </select>
            <input value={policyForm.retention} onChange={(e) => setPolicyForm({ ...policyForm, retention: e.target.value })} placeholder="Keep" className="h-8 w-16 rounded-[6px] border border-[#ebebeb] px-2.5 text-[12.5px]" />
            <input value={policyForm.destination} onChange={(e) => setPolicyForm({ ...policyForm, destination: e.target.value })} placeholder="Remote copy (optional) user@host:/backups/" className="h-8 w-64 rounded-[6px] border border-[#ebebeb] px-2.5 font-mono text-[12px]" />
            <Button size="sm" variant="primary" onClick={async () => {
              try {
                await api('/api/backups/policies', { method: 'POST', body: { name: policyForm.name, target: policyForm.target, interval: policyForm.interval, retention: parseInt(policyForm.retention || '7', 10), destination: policyForm.destination } as any });
                toast('Backup policy created'); setPolicyForm({ name: '', target: 'config', interval: 'daily', retention: '7', destination: '' }); loadPolicies();
              } catch (e: any) { toast(e.message, 'err'); }
            }}>Add Policy</Button>
          </div>
          <p className="mt-2 text-[11.5px] text-[#8f8f8f]">Policies run automatically on schedule (and keep only the newest N snapshots per label). Remote copy uses scp with your SSH keys.</p>
        </div>
        {policies.length === 0 ? (
          <EmptyState icon={<Archive className="h-5 w-5" />} title="No policies yet" desc="Add a daily policy to keep automatic snapshots of your config." />
        ) : (
          <table className="w-full text-left text-[13px]">
            <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
              <tr><th className="px-4 py-2">Policy</th><th className="px-4 py-2">Target</th><th className="px-4 py-2">Schedule</th><th className="px-4 py-2">Last run</th><th className="px-4 py-2 text-right">Actions</th></tr>
            </thead>
            <tbody className="divide-y divide-[#ebebeb]">
              {policies.map((p) => (
                <tr key={p.id} className="hover:bg-[#fafafa]">
                  <td className="px-4 py-2.5 font-medium">{p.name}{p.destination ? <span className="ml-2 font-mono text-[11px] text-[#8f8f8f]">→ {p.destination}</span> : null}</td>
                  <td className="px-4 py-2.5 font-mono text-[#666]">{p.target}</td>
                  <td className="px-4 py-2.5 text-[#666]">{p.interval} · keep {p.retention}</td>
                  <td className="px-4 py-2.5 font-mono text-[12px] text-[#8f8f8f]">{p.last_run_epoch ? fmtTime(p.last_run_epoch) : 'never'}</td>
                  <td className="px-4 py-2.5 text-right">
                    <div className="inline-flex gap-1.5">
                      <Button size="sm" onClick={async () => {
                        try { const r = await api<any>(`/api/backups/policies/${encodeURIComponent(p.id)}/run`, { method: 'POST' }); toast(`Policy ran: ${r.name}`); load(); loadPolicies(); }
                        catch (e: any) { toast(e.message, 'err'); }
                      }}>Run now</Button>
                      <Button size="sm" variant="danger" onClick={async () => {
                        if (!confirm(`Delete policy ${p.name}?`)) return;
                        try { await api(`/api/backups/policies/${encodeURIComponent(p.id)}`, { method: 'DELETE' }); toast('Policy deleted'); loadPolicies(); }
                        catch (e: any) { toast(e.message, 'err'); }
                      }}><Trash2 className="h-3.5 w-3.5" /></Button>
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
  const [form, setForm] = useState({ name: '', repo_url: '', branch: 'main', compose_file: 'docker-compose.yml', target_type: 'compose', domain: '', app_port: '3000', build_command: '', env_vars: '', dockerfile: 'Dockerfile' });
  const [branches, setBranches] = useState<string[]>([]);
  const loadBranches = async () => {
    try {
      const res: any = await api(`/api/deploys/branches?url=${encodeURIComponent(form.repo_url)}`);
      setBranches(Array.isArray(res?.branches) ? res.branches : []);
      toast(`${res?.branches?.length || 0} branches loaded`);
    } catch (e: any) { toast(e.message, 'err'); }
  };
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
                  <td className="px-4 py-2.5 font-mono font-medium">{p.name} <Badge>{p.target_type || 'compose'}</Badge></td>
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
            try {
              await api('/api/deploys', { method: 'POST', body: { ...form, app_port: Number(form.app_port) || 80 } as any });
              toast('Created'); setOpen(false); load();
            } catch (e: any) { toast(e.message, 'err'); }
          }}>Create</Button>
        </>
      }>
        <div className="space-y-3">
          <input value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} placeholder="Pipeline name" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]" />
          <input value={form.repo_url} onChange={(e) => setForm({ ...form, repo_url: e.target.value })} placeholder="https://github.com/user/repo.git" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
          <div className="grid grid-cols-2 gap-3">
            <label className="text-[11px] font-medium text-[#555]">Target
              <select value={form.target_type} onChange={(e) => setForm({ ...form, target_type: e.target.value })} className="mt-1 w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]">
                <option value="compose">Docker Compose</option>
                <option value="dockerfile">Dockerfile</option>
                <option value="static">Static site</option>
              </select>
            </label>
            <div>
              <input value={form.branch} onChange={(e) => setForm({ ...form, branch: e.target.value })} placeholder="branch (main)" list="deploy-branches" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
              <datalist id="deploy-branches">{branches.map((b) => <option key={b} value={b} />)}</datalist>
              <button type="button" onClick={loadBranches} className="mt-1 text-[11.5px] font-medium text-[#0070f3] hover:underline">Load branches from repo</button>
            </div>
          </div>
          {form.target_type === 'compose' && (
            <input value={form.compose_file} onChange={(e) => setForm({ ...form, compose_file: e.target.value })} placeholder="docker-compose.yml" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
          )}
          {form.target_type === 'dockerfile' && (
            <div className="grid grid-cols-2 gap-3">
              <input value={form.dockerfile} onChange={(e) => setForm({ ...form, dockerfile: e.target.value })} placeholder="Dockerfile" className="rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
              <input type="number" value={form.app_port} onChange={(e) => setForm({ ...form, app_port: e.target.value })} placeholder="app port (container)" className="rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
            </div>
          )}
          {form.target_type === 'static' && (
            <input value={form.domain} onChange={(e) => setForm({ ...form, domain: e.target.value })} placeholder="public domain (app.example.com)" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
          )}
          {form.target_type !== 'compose' && (
            <input value={form.build_command} onChange={(e) => setForm({ ...form, build_command: e.target.value })} placeholder="build command (optional, e.g. npm ci && npm run build)" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
          )}
          <textarea rows={3} value={form.env_vars} onChange={(e) => setForm({ ...form, env_vars: e.target.value })} placeholder={"Env vars (KEY=value per line, optional)"} className="w-full rounded-[6px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[12px]" />
          <p className="text-[11px] text-[#8f8f8f]">Env is stored 0600, written to the checkout as .env at deploy time, and only key names are shown in listings.</p>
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
  const [totpEnabled, setTotpEnabled] = useState<boolean | null>(null);
  const [totpPending, setTotpPending] = useState<any>(null);
  const [totpCode, setTotpCode] = useState('');
  const [totpPw, setTotpPw] = useState('');
  const [totpOffCode, setTotpOffCode] = useState('');
  const [recoveryCodes, setRecoveryCodes] = useState<string[]>([]);
  const [doctor, setDoctor] = useState<any>(null);
  const [doctorBusy, setDoctorBusy] = useState(false);
  const [access, setAccess] = useState<any>(null);
  const [allowText, setAllowText] = useState('');
  const [bindText, setBindText] = useState('');
  const [notifCfg, setNotifCfg] = useState({ webhook_url: '', telegram_chat_id: '', has_telegram_token: false });
  const [tgToken, setTgToken] = useState('');
  const [notifList, setNotifList] = useState<any[]>([]);
  const [sshKeys, setSshKeys] = useState<any[]>([]);
  const [sshNew, setSshNew] = useState('');
  const [hostInfo, setHostInfo] = useState({ hostname: '', timezone: '' });
  const [hostName, setHostName] = useState('');
  const [hostTz, setHostTz] = useState('');

  const loadNotifs = () => api<any[]>('/api/notifications').then((d) => setNotifList(Array.isArray(d) ? d : [])).catch(() => {});
  const loadSshKeys = () => api<any[]>('/api/ssh-keys').then((d) => setSshKeys(Array.isArray(d) ? d : [])).catch(() => {});

  useEffect(() => {
    api<any>('/api/auth/access').then((d) => { setAccess(d); setAllowText((d.ip_allowlist || []).join('\n')); setBindText(d.bind || ''); }).catch(() => {});
    api<any>('/api/notifications/settings').then((d) => setNotifCfg((p) => ({ ...p, ...d }))).catch(() => {});
    loadNotifs();
    loadSshKeys();
    api<any>('/api/system/host').then((d) => { setHostInfo(d); setHostName(d.hostname || ''); setHostTz(d.timezone || ''); }).catch(() => {});
  }, []);

  useEffect(() => {
    api('/api/tunnels/config').then((d) => setCf((p) => ({ ...p, ...d, api_token: '' }))).catch(() => {});
    api<any>('/api/auth/totp').then((d) => setTotpEnabled(!!d.enabled)).catch(() => setTotpEnabled(false));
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
        <Panel title="Two-Factor Authentication" actions={
          totpEnabled !== null ? <Badge tone={totpEnabled ? 'ok' : 'warn'}>{totpEnabled ? 'Enabled' : 'Disabled'}</Badge> : undefined
        }>
          <div className="space-y-3">
            <p className="text-[12.5px] leading-relaxed text-[#666]">
              Require a 6-digit authenticator code (or a single-use recovery code) after the password at sign-in.
              Enabling 2FA signs out all other sessions.
            </p>
            {!totpEnabled && (
              <>
                {totpPending ? (
                  <>
                    <div className="rounded-[6px] border border-[#ebebeb] bg-[#fafafa] px-3 py-2">
                      <div className="text-[11px] font-medium text-[#666]">Add this secret to your authenticator app</div>
                      <div className="mt-1 break-all font-mono text-[13px] text-[#171717]">{totpPending.secret}</div>
                      <div className="mt-2 break-all font-mono text-[10.5px] text-[#8f8f8f]">{totpPending.otpauth_uri}</div>
                    </div>
                    <input value={totpCode} onChange={(e) => setTotpCode(e.target.value)} placeholder="Enter the 6-digit code to confirm" inputMode="numeric" autoComplete="one-time-code" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
                    <Button variant="primary" onClick={async () => {
                      try {
                        const r = await api<any>('/api/auth/totp/enable', { method: 'POST', body: { code: totpCode.trim() } as any });
                        setTotpEnabled(true); setTotpPending(null); setTotpCode('');
                        setRecoveryCodes(r.recovery_codes || []);
                        toast('2FA enabled — save your recovery codes');
                      } catch (e: any) { toast(e.message, 'err'); }
                    }}>Confirm & Enable 2FA</Button>
                  </>
                ) : (
                  <Button variant="primary" onClick={async () => {
                    try { setTotpPending(await api('/api/auth/totp/setup', { method: 'POST' })); }
                    catch (e: any) { toast(e.message, 'err'); }
                  }}>Set Up 2FA</Button>
                )}
              </>
            )}
            {totpEnabled && (
              <div className="space-y-3">
                <input type="password" value={totpPw} onChange={(e) => setTotpPw(e.target.value)} placeholder="Current password" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]" />
                <input value={totpOffCode} onChange={(e) => setTotpOffCode(e.target.value)} placeholder="Authenticator or recovery code" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
                <Button onClick={async () => {
                  try {
                    await api('/api/auth/totp/disable', { method: 'POST', body: { password: totpPw, code: totpOffCode.trim() } as any });
                    setTotpEnabled(false); setTotpPw(''); setTotpOffCode(''); setRecoveryCodes([]);
                    toast('2FA disabled');
                  } catch (e: any) { toast(e.message, 'err'); }
                }}>Disable 2FA</Button>
              </div>
            )}
            {recoveryCodes.length > 0 && (
              <div className="rounded-[6px] border border-[#f5d9a8] bg-[#fffbeb] px-3 py-2">
                <div className="text-[12px] font-medium text-[#92580a]">Save these recovery codes now — shown only once. Each works once.</div>
                <pre className="mt-2 font-mono text-[12.5px] leading-relaxed text-[#171717]">{recoveryCodes.join('\n')}</pre>
              </div>
            )}
          </div>
        </Panel>
        <Panel title="Panel Access" actions={access?.peer_ip ? <Badge tone="neutral">You: {access.peer_ip}</Badge> : undefined}>
          <div className="space-y-3">
            <p className="text-[12.5px] leading-relaxed text-[#666]">
              Bind address and an optional IP allowlist (one IP or CIDR per line, e.g. <span className="font-mono">192.168.1.0/24</span>).
              Empty allowlist = allow all. Loopback is always allowed (tunnel/local tools). Changing the bind needs a panel restart.
            </p>
            <input value={bindText} onChange={(e) => setBindText(e.target.value)} placeholder="Bind e.g. 0.0.0.0:18080 or 127.0.0.1:18080" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <textarea value={allowText} onChange={(e) => setAllowText(e.target.value)} rows={4} placeholder={"Allowlist (optional)\n192.168.1.0/24\n203.0.113.10"} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <Button variant="primary" onClick={async () => {
              try {
                const r = await api<any>('/api/auth/access', { method: 'POST', body: { ip_allowlist: allowText.split('\n').map((s) => s.trim()).filter(Boolean), bind: bindText.trim() } as any });
                toast(r.restart_required ? 'Access saved — restart the panel to apply the new bind' : 'Panel access updated');
              } catch (e: any) { toast(e.message, 'err'); }
            }}>Save Access Rules</Button>
          </div>
        </Panel>
        <Panel title="Notifications" actions={<>
          <Button size="sm" onClick={async () => {
            try { const r = await api<any>('/api/notifications/check', { method: 'POST' }); toast(`Alert check done (${r.created || 0} new)`); loadNotifs(); }
            catch (e: any) { toast(e.message, 'err'); }
          }}>Check Now</Button>{' '}
          <Button size="sm" onClick={async () => {
            try { const r = await api<any>('/api/notifications/test', { method: 'POST' }); toast(r.sent_via?.length ? `Test sent via ${r.sent_via.join(', ')}` : 'No channels configured or delivery failed'); }
            catch (e: any) { toast(e.message, 'err'); }
          }}>Send Test</Button>
        </>}>
          <div className="space-y-3">
            <input value={notifCfg.webhook_url} onChange={(e) => setNotifCfg({ ...notifCfg, webhook_url: e.target.value })} placeholder="Webhook URL (https://…)" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <input type="password" value={tgToken} onChange={(e) => setTgToken(e.target.value)} placeholder={notifCfg.has_telegram_token ? 'Telegram bot token saved (paste to replace)' : 'Telegram bot token'} className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <input value={notifCfg.telegram_chat_id} onChange={(e) => setNotifCfg({ ...notifCfg, telegram_chat_id: e.target.value })} placeholder="Telegram chat ID" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <Button variant="primary" onClick={async () => {
              try {
                await api('/api/notifications/settings', { method: 'POST', body: { webhook_url: notifCfg.webhook_url, telegram_chat_id: notifCfg.telegram_chat_id, telegram_bot_token: tgToken } as any });
                setTgToken(''); setNotifCfg({ ...notifCfg, has_telegram_token: notifCfg.has_telegram_token || !!tgToken });
                toast('Notification channels saved');
              } catch (e: any) { toast(e.message, 'err'); }
            }}>Save Channels</Button>
            {notifList.length > 0 && (
              <div className="space-y-1.5 pt-1">
                {notifList.slice(0, 8).map((n) => (
                  <div key={n.id} className="flex items-start justify-between gap-3 rounded-[6px] border border-[#ebebeb] px-3 py-2">
                    <div className="min-w-0">
                      <div className="text-[12.5px] font-medium text-[#171717]">{n.title} {!n.read && <Badge tone="warn">new</Badge>}</div>
                      <div className="text-[12px] text-[#666]">{n.detail}</div>
                    </div>
                    {!n.read && <Button size="sm" onClick={async () => { try { await api(`/api/notifications/${encodeURIComponent(n.id)}/read`, { method: 'POST' }); loadNotifs(); } catch (e: any) { toast(e.message, 'err'); } }}>Mark read</Button>}
                  </div>
                ))}
              </div>
            )}
          </div>
        </Panel>
        <Panel title="SSH Authorized Keys">
          <div className="space-y-3">
            <p className="text-[12.5px] text-[#666]">Keys for the current OS user ({'~/.ssh/authorized_keys'}). Removing a key takes effect on next login.</p>
            {sshKeys.length === 0 && <p className="text-[12.5px] text-[#8f8f8f]">No keys yet. Paste a public key below (from <span className="font-mono">cat ~/.ssh/id_ed25519.pub</span> on your machine).</p>}
            {sshKeys.map((k) => (
              <div key={k.fingerprint} className="flex items-center justify-between gap-3 rounded-[6px] border border-[#ebebeb] px-3 py-2">
                <div className="min-w-0">
                  <div className="font-mono text-[12px] text-[#171717]">{k.key_type} {k.comment}</div>
                  <div className="truncate font-mono text-[11px] text-[#8f8f8f]">{k.fingerprint}</div>
                </div>
                <Button size="sm" variant="danger" onClick={async () => {
                  if (!confirm(`Remove key ${k.comment || k.fingerprint}?`)) return;
                  try { const r = await api<any>('/api/ssh-keys/remove', { method: 'POST', body: { key_blob: k.key } as any }); setSshKeys(r.keys || []); toast('Key removed'); }
                  catch (e: any) { toast(e.message, 'err'); }
                }}>Remove</Button>
              </div>
            ))}
            <textarea value={sshNew} onChange={(e) => setSshNew(e.target.value)} rows={2} placeholder="ssh-ed25519 AAAA… comment" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12px]" />
            <Button variant="primary" onClick={async () => {
              try { const r = await api<any>('/api/ssh-keys', { method: 'POST', body: { key_line: sshNew.trim() } as any }); setSshKeys(r.keys || []); setSshNew(''); toast('SSH key added'); }
              catch (e: any) { toast(e.message, 'err'); }
            }}>Add Key</Button>
          </div>
        </Panel>
        <Panel title="Host">
          <div className="space-y-3">
            <div className="grid grid-cols-2 gap-3">
              <div><div className="text-[11px] font-medium text-[#8f8f8f]">Hostname</div><div className="font-mono text-[13px] text-[#171717]">{hostInfo.hostname || '—'}</div></div>
              <div><div className="text-[11px] font-medium text-[#8f8f8f]">Timezone</div><div className="font-mono text-[13px] text-[#171717]">{hostInfo.timezone || '—'}</div></div>
            </div>
            <input value={hostName} onChange={(e) => setHostName(e.target.value)} placeholder="New hostname" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <Button size="sm" onClick={async () => {
              try { await api('/api/system/hostname', { method: 'POST', body: { hostname: hostName.trim() } as any }); setHostInfo({ ...hostInfo, hostname: hostName.trim() }); toast('Hostname updated'); }
              catch (e: any) { toast(e.message, 'err'); }
            }}>Set Hostname</Button>
            <input value={hostTz} onChange={(e) => setHostTz(e.target.value)} placeholder="Timezone e.g. Asia/Kolkata" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <Button size="sm" onClick={async () => {
              try { await api('/api/system/timezone', { method: 'POST', body: { timezone: hostTz.trim() } as any }); setHostInfo({ ...hostInfo, timezone: hostTz.trim() }); toast('Timezone updated'); }
              catch (e: any) { toast(e.message, 'err'); }
            }}>Set Timezone</Button>
          </div>
        </Panel>
        <Panel title="System Doctor" actions={<Button size="sm" disabled={doctorBusy} onClick={async () => {
          setDoctorBusy(true);
          try { setDoctor(await api('/api/system/doctor')); }
          catch (e: any) { toast(e.message, 'err'); }
          finally { setDoctorBusy(false); }
        }}>{doctorBusy ? 'Checking…' : 'Run Checks'}</Button>}>
          <div className="space-y-2">
            {!doctor && <p className="text-[12.5px] text-[#666]">Read-only health checks: disk, memory, load, Docker, failed services, firewall, backup recency, panel exposure, config permissions.</p>}
            {doctor?.checks?.map((c: any) => (
              <div key={c.id} className="flex items-start justify-between gap-3 rounded-[6px] border border-[#ebebeb] px-3 py-2">
                <div className="min-w-0">
                  <div className="text-[12.5px] font-medium text-[#171717]">{c.label}</div>
                  <div className="text-[12px] text-[#666]">{c.detail}</div>
                  {c.hint && <div className="mt-0.5 text-[11.5px] text-[#8f8f8f]">{c.hint}</div>}
                </div>
                <Badge tone={c.status === 'ok' ? 'ok' : c.status === 'warn' ? 'warn' : c.status === 'err' ? 'err' : 'neutral'}>{c.status}</Badge>
              </div>
            ))}
            {doctor && (
              <p className="pt-1 font-mono text-[11px] text-[#8f8f8f]">
                {doctor.summary?.ok ?? 0} ok · {doctor.summary?.warn ?? 0} warn · {doctor.summary?.err ?? 0} err · {doctor.summary?.info ?? 0} info
              </p>
            )}
          </div>
        </Panel>
      </div>
    </div>
  );
}
