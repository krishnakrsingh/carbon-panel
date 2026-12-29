import React, { useEffect, useRef, useState } from 'react';
import { Archive, Copy, Download, FilePlus, Folder, FolderPlus, Pencil, RefreshCw, Trash2, Upload } from 'lucide-react';
import {api, fmtBytes, fmtTime, errMsg } from '../lib/api';
import { Button, ConfirmDialog, Modal, PageHeader, Panel } from '../components/UI';
import { CodeEditor } from '../components/CodeEditor';

export function FilesPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [cwd, setCwd] = useState('/');
  const [entries, setEntries] = useState<any[]>([]);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [search, setSearch] = useState('');
  const [uploadPct, setUploadPct] = useState<number | null>(null);
  const [editFile, setEditFile] = useState<{ path: string; name: string; content: string; orig: string } | null>(null);
  const [previewImg, setPreviewImg] = useState<{ path: string; name: string } | null>(null);
  const [dragActive, setDragActive] = useState(false);
  const [trashOpen, setTrashOpen] = useState(false);
  const [trashItems, setTrashItems] = useState<any[]>([]);
  const [usageOpen, setUsageOpen] = useState(false);
  const [usageData, setUsageData] = useState<{ path: string; total_bytes: number; items: Array<{ name: string; path: string; is_dir: boolean; size_bytes: number }> } | null>(null);
  const [usageLoading, setUsageLoading] = useState(false);
  const [inputModal, setInputModal] = useState<{ title: string; label: string; value: string; placeholder?: string; onSubmit: (val: string) => Promise<void> } | null>(null);
  const [confirmState, setConfirmState] = useState<{ title: string; message: string; onConfirm: () => Promise<void> } | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);

  const load = (dir = cwd, q = search) => {
    setSelected(new Set());
    if (q.trim()) {
      api(`/api/files/search?path=${encodeURIComponent(dir)}&q=${encodeURIComponent(q)}`)
        .then((d) => setEntries((d.results || d || []).map((x: any) => typeof x === 'string' ? { name: x, full: x, is_dir: false, size_bytes: 0 } : x)))
        .catch(() => {});
    } else {
      api(`/api/files/list?path=${encodeURIComponent(dir)}`).then((d) => setEntries(d.entries || [])).catch((e) => toast(errMsg(e), 'err'));
    }
  };

  const loadTrash = () => api<any>('/api/files/trash').then((d) => setTrashItems(Array.isArray(d?.items) ? d.items : [])).catch(() => {});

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
      }).then(() => toast(`Uploaded ${f.name}`)).catch((e) => toast(errMsg(e), 'err'));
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
            <Button size="sm" onClick={() => setInputModal({
              title: 'New File',
              label: 'File name',
              value: '',
              placeholder: 'example.txt',
              onSubmit: async (name) => {
                const full = joinPath(name);
                await api('/api/files/write', { method: 'POST', body: { path: full, content: '' } as any });
                toast('File created'); load();
                setEditFile({ path: full, name, content: '', orig: '' });
              },
            })}><FilePlus className="h-3.5 w-3.5" /> New File</Button>
            <Button size="sm" onClick={() => setInputModal({
              title: 'New Folder',
              label: 'Folder name',
              value: '',
              placeholder: 'my-folder',
              onSubmit: async (name) => {
                await api('/api/files/mkdir', { method: 'POST', body: { path: joinPath(name) } as any });
                toast('Folder created'); load();
              },
            })}><FolderPlus className="h-3.5 w-3.5" /> New Folder</Button>
            <Button size="sm" onClick={async () => {
              setUsageOpen(true);
              setUsageLoading(true);
              try {
                const res = await api<any>(`/api/files/disk-usage?path=${encodeURIComponent(cwd)}`);
                setUsageData(res);
              } catch (e: unknown) { toast(errMsg(e), 'err'); }
              finally { setUsageLoading(false); }
            }}>Disk Usage</Button>
            <Button size="sm" onClick={() => { loadTrash(); setTrashOpen(true); }}><Trash2 className="h-3.5 w-3.5" /> Recycle Bin</Button>
            <input ref={fileInput} type="file" multiple className="hidden" onChange={(e) => upload(e.target.files)} />
            <Button size="sm" variant="primary" onClick={() => fileInput.current?.click()}><Upload className="h-3.5 w-3.5" /> Upload</Button>
            <Button size="sm" onClick={() => load()}><RefreshCw className="h-3.5 w-3.5" /></Button>
          </div>
        }
      />

      <Panel
        title={
          <div className="flex flex-wrap items-center gap-2">
            <div className="flex flex-wrap items-center gap-1 font-mono text-[12px]">
              <button onClick={() => setCwd('/')} className="rounded px-1.5 py-0.5 hover:bg-[#f2f2f2]">/</button>
              {parts.map((p, i) => {
                const full = '/' + parts.slice(0, i + 1).join('/');
                return <React.Fragment key={full}><span className="text-[#a1a1a1]">/</span><button onClick={() => setCwd(full)} className="rounded px-1.5 py-0.5 hover:bg-[#f2f2f2]">{p}</button></React.Fragment>;
              })}
            </div>
            <div className="hidden items-center gap-1 border-l border-[#ebebeb] pl-2 xl:flex">
              {['/var/www', '/etc/nginx', '/etc/carbon-panel', '/tmp'].map((bm) => (
                <button
                  key={bm}
                  onClick={() => setCwd(bm)}
                  className="rounded border border-[#ebebeb] bg-[#fafafa] px-1.5 py-0.5 font-mono text-[10.5px] text-[#666] hover:border-[#d4d4d4] hover:text-[#171717]"
                >
                  {bm}
                </button>
              ))}
            </div>
          </div>
        }
        actions={
          <div className="flex items-center gap-2">
            {selected.size > 0 && (
              <>
                <span className="text-[12px] font-medium text-[#171717]">{selected.size} selected</span>
                <Button size="sm" onClick={() => setInputModal({
                  title: 'Compress Selected',
                  label: 'Archive output path',
                  value: joinPath('archive.tar.gz'),
                  onSubmit: async (out) => {
                    await api('/api/files/compress', { method: 'POST', body: { paths: Array.from(selected), output: out } as any });
                    toast('Archive created'); load();
                  },
                })}><Archive className="h-3 w-3" /> Compress</Button>
                <Button size="sm" variant="danger" onClick={() => setConfirmState({
                  title: 'Delete selected items',
                  message: `Permanently delete ${selected.size} selected item(s)?`,
                  onConfirm: async () => {
                    await api('/api/files/bulk-delete', { method: 'POST', body: { paths: Array.from(selected) } as any });
                    toast('Deleted'); load();
                  },
                })}><Trash2 className="h-3 w-3" /> Delete</Button>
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
          className={`overflow-x-auto transition-colors ${dragActive ? 'bg-[#eff6ff] ring-2 ring-inset ring-[#0070f3]' : ''}`}
          onDragOver={(e) => { e.preventDefault(); setDragActive(true); }}
          onDragLeave={() => setDragActive(false)}
          onDrop={(e) => { e.preventDefault(); setDragActive(false); upload(e.dataTransfer.files); }}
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
                          const c = d.content || '';
                          setEditFile({ path: full, name: e.name, content: c, orig: c });
                        }}>Edit</Button>}
                        <Button size="sm" title="Rename" onClick={() => setInputModal({
                          title: `Rename ${e.name}`,
                          label: 'New name',
                          value: e.name,
                          onSubmit: async (newName) => {
                            await api('/api/files/rename', { method: 'POST', body: { from: full, to: joinPath(newName) } as any });
                            toast('Renamed'); load();
                          },
                        })}><Pencil className="h-3 w-3" /></Button>
                        {!e.is_dir && <a href={`/api/files/download?path=${encodeURIComponent(full)}`} download className="inline-flex h-7 items-center rounded-[6px] border border-[#ebebeb] bg-white px-2 text-xs hover:bg-[#f2f2f2]"><Download className="h-3 w-3" /></a>}
                        <Button size="sm" onClick={() => setInputModal({
                          title: `Permissions — ${e.name}`,
                          label: 'Octal mode (e.g. 0644, 0755)',
                          value: '0644',
                          onSubmit: async (mode) => {
                            await api('/api/files/chmod', { method: 'POST', body: { path: full, mode } as any });
                            toast(`chmod ${mode}`);
                          },
                        })}>chmod</Button>
                        {isArc && <Button size="sm" onClick={async () => {
                          await api('/api/files/extract', { method: 'POST', body: { path: full, dest: cwd } as any });
                          toast('Extracted'); load();
                        }}>Extract</Button>}
                        <Button size="sm" variant="danger" onClick={() => setConfirmState({
                          title: 'Delete item',
                          message: `Delete "${e.name}"?`,
                          onConfirm: async () => {
                            await api(`/api/files/delete?path=${encodeURIComponent(full)}`, { method: 'DELETE' });
                            toast('Deleted'); load();
                          },
                        })}><Trash2 className="h-3 w-3" /></Button>
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      </Panel>

      <Modal
        open={!!editFile}
        title={editFile ? `Edit ${editFile.name}${editFile.content !== editFile.orig ? ' •' : ''}` : ''}
        onClose={() => {
          if (editFile && editFile.content !== editFile.orig) {
            setConfirmState({
              title: 'Discard unsaved changes?',
              message: `You have unsaved changes in ${editFile.name}. Close without saving?`,
              onConfirm: async () => setEditFile(null),
            });
            return;
          }
          setEditFile(null);
        }}
        wide
        footer={
          <>
            <Button onClick={() => setEditFile(null)}>Close</Button>
            <Button variant="primary" onClick={async () => {
              if (!editFile) return;
              try {
                await api('/api/files/write', { method: 'POST', body: { path: editFile.path, content: editFile.content } as any });
                setEditFile({ ...editFile, orig: editFile.content });
                toast('Saved');
              } catch (e: unknown) { toast(errMsg(e), 'err'); }
            }}>Save (Ctrl+S)</Button>
          </>
        }
      >
        {editFile && (
          <CodeEditor
            value={editFile.content}
            filename={editFile.name}
            height="460px"
            onChange={(val) => setEditFile((p) => (p ? { ...p, content: val } : p))}
            onSave={async () => {
              try {
                await api('/api/files/write', { method: 'POST', body: { path: editFile.path, content: editFile.content } as any });
                setEditFile((p) => (p ? { ...p, orig: p.content } : p));
                toast('Saved');
              } catch (e: unknown) { toast(errMsg(e), 'err'); }
            }}
          />
        )}
        {editFile && (
          <div className="mt-2 flex items-center justify-between font-mono text-[11px] text-[#8f8f8f]">
            <span>{editFile.content.split('\n').length} lines · {fmtBytes(editFile.content.length)}</span>
            <span>{editFile.content !== editFile.orig ? 'Unsaved changes' : 'Saved'} · Ctrl+F find · Ctrl+S save</span>
          </div>
        )}
      </Modal>

      <Modal open={!!previewImg} title={previewImg?.name || ''} onClose={() => setPreviewImg(null)} wide>
        {previewImg && <img src={`/api/files/download?path=${encodeURIComponent(previewImg.path)}`} className="mx-auto max-h-[65vh] rounded-[8px] border border-[#ebebeb]" />}
      </Modal>

      <Modal
        open={!!inputModal}
        title={inputModal?.title || ''}
        onClose={() => setInputModal(null)}
        footer={
          <>
            <Button onClick={() => setInputModal(null)}>Cancel</Button>
            <Button variant="primary" onClick={async () => {
              if (!inputModal || !inputModal.value.trim()) return;
              try { await inputModal.onSubmit(inputModal.value.trim()); setInputModal(null); }
              catch (err: unknown) { toast(errMsg(err), 'err'); }
            }}>Confirm</Button>
          </>
        }
      >
        {inputModal && (
          <label className="block">
            <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">{inputModal.label}</span>
            <input
              autoFocus
              value={inputModal.value}
              placeholder={inputModal.placeholder}
              onChange={(e) => setInputModal({ ...inputModal, value: e.target.value })}
              className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px] outline-none focus:border-[#171717]"
            />
          </label>
        )}
      </Modal>

      <Modal
        open={usageOpen}
        title={`Disk Usage — ${cwd}`}
        onClose={() => setUsageOpen(false)}
        wide
        footer={<Button onClick={() => setUsageOpen(false)}>Close</Button>}
      >
        {usageLoading ? (
          <div className="py-8 text-center text-[13px] text-[#8f8f8f]">Scanning directory sizes…</div>
        ) : !usageData || usageData.items.length === 0 ? (
          <div className="py-8 text-center text-[13px] text-[#8f8f8f]">No items found in this directory.</div>
        ) : (
          <div className="space-y-2">
            <div className="flex items-center justify-between text-[12px] text-[#666]">
              <span>Top {usageData.items.length} entries (capped scan for safety)</span>
              <span className="font-mono">{fmtBytes(usageData.total_bytes)} total</span>
            </div>
            <div className="max-h-96 space-y-2 overflow-y-auto pr-1">
              {usageData.items.map((item) => {
                const pct = usageData.total_bytes > 0 ? Math.max(1, Math.round((item.size_bytes / usageData.total_bytes) * 100)) : 0;
                return (
                  <div key={item.path} className="space-y-1">
                    <div className="flex items-center justify-between gap-2 text-[12.5px]">
                      <button
                        type="button"
                        onClick={() => { if (item.is_dir) { setCwd(item.path); setUsageOpen(false); } }}
                        className={`flex min-w-0 items-center gap-1.5 truncate font-mono ${item.is_dir ? 'text-[#171717] hover:underline' : 'text-[#4d4d4d]'}`}
                      >
                        {item.is_dir && <Folder className="h-3.5 w-3.5 shrink-0 text-[#666]" />}
                        <span className="truncate">{item.name}</span>
                      </button>
                      <span className="shrink-0 font-mono text-[11.5px] text-[#666]">
                        {fmtBytes(item.size_bytes)} ({pct}%)
                      </span>
                    </div>
                    <div className="h-1.5 w-full overflow-hidden rounded-full bg-[#f0f0f0]">
                      <div className="h-full rounded-full bg-[#171717]" style={{ width: `${pct}%` }} />
                    </div>
                  </div>
                );
              })}
            </div>
          </div>
        )}
      </Modal>

      <Modal
        open={trashOpen}
        title={`Recycle Bin (${trashItems.length})`}
        onClose={() => setTrashOpen(false)}
        wide
        footer={
          <>
            {trashItems.length > 0 && (
              <Button
                variant="danger"
                onClick={async () => {
                  await api('/api/files/trash', { method: 'DELETE' });
                  toast('Recycle bin emptied');
                  loadTrash();
                }}
              >
                Empty Bin
              </Button>
            )}
            <Button onClick={() => setTrashOpen(false)}>Close</Button>
          </>
        }
      >
        {trashItems.length === 0 ? (
          <div className="py-8 text-center text-[13px] text-[#8f8f8f]">Recycle bin is empty.</div>
        ) : (
          <div className="divide-y divide-[#ebebeb]">
            {trashItems.map((item) => (
              <div key={item.id} className="flex items-center justify-between gap-3 py-2.5 text-[12.5px]">
                <div className="min-w-0">
                  <div className="truncate font-mono font-medium text-[#171717]">{item.name}</div>
                  <div className="truncate font-mono text-[11px] text-[#8f8f8f]">{item.original_path} · deleted {fmtTime(item.deleted_epoch)}</div>
                </div>
                <div className="flex shrink-0 items-center gap-1.5">
                  <Button
                    size="sm"
                    variant="primary"
                    onClick={async () => {
                      try {
                        await api(`/api/files/trash/${encodeURIComponent(item.id)}/restore`, { method: 'POST' });
                        toast(`Restored ${item.name}`);
                        loadTrash();
                        load();
                      } catch (err: unknown) { toast(errMsg(err), 'err'); }
                    }}
                  >
                    Restore
                  </Button>
                  <Button
                    size="sm"
                    variant="danger"
                    onClick={async () => {
                      await api(`/api/files/trash/${encodeURIComponent(item.id)}`, { method: 'DELETE' });
                      toast('Permanently deleted');
                      loadTrash();
                    }}
                  >
                    <Trash2 className="h-3 w-3" />
                  </Button>
                </div>
              </div>
            ))}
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

// ---- BACKUPS ----
