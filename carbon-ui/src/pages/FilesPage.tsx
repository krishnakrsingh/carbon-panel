import React, { useEffect, useRef, useState } from 'react';
import { Archive, Copy, Download, Folder, FolderPlus, RefreshCw, Trash2, Upload } from 'lucide-react';
import { api, fmtBytes, fmtTime } from '../lib/api';
import { Badge, Button, EmptyState, Modal, PageHeader, Panel } from '../components/UI';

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
