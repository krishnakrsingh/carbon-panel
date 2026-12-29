import React, { useEffect, useRef, useState } from 'react';
import { Archive, Download, FolderOpen, Lock, LockOpen, Plus, RefreshCw, Trash2, Upload } from 'lucide-react';
import {api, fmtBytes, fmtTime, errMsg } from '../lib/api';
import { Badge, Button, ConfirmDialog, EmptyState, Modal, PageHeader, Panel, TableSkeleton } from '../components/UI';
import { BrandLogo } from '../components/AppLogo';

export function BackupsPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [list, setList] = useState<any[]>([]);
  const [loadingList, setLoadingList] = useState(true);
  const [creating, setCreating] = useState(false);
  const [policies, setPolicies] = useState<any[]>([]);
  const [policyForm, setPolicyForm] = useState({ name: '', target: 'config', interval: 'daily', retention: '7', destination: '' });
  const [cloudDests, setCloudDests] = useState<any[]>([]);
  const [rcloneOk, setRcloneOk] = useState(false);
  const [cloudForm, setCloudForm] = useState({ name: '', provider: 'r2', bucket_or_path: '', endpoint: '', access_key: '', secret_key: '', region: '' });
  const [restoreModal, setRestoreModal] = useState<{ name: string; targetDir: string } | null>(null);
  const [passModal, setPassModal] = useState<{ name: string; mode: 'encrypt' | 'decrypt'; passphrase: string } | null>(null);
  const [confirmState, setConfirmState] = useState<{ title: string; message: string; onConfirm: () => Promise<void> } | null>(null);
  const [cloudBrowser, setCloudBrowser] = useState<{ id: string; name: string; files: any[]; loading: boolean } | null>(null);
  const importRef = useRef<HTMLInputElement>(null);
  const load = () => api('/api/backups').then((d) => setList(Array.isArray(d) ? d : [])).catch(() => {}).finally(() => setLoadingList(false));
  const loadPolicies = () => api('/api/backups/policies').then((d) => setPolicies(Array.isArray(d) ? d : [])).catch(() => {});
  const loadCloud = () => api('/api/backups/cloud').then((d: any) => { setCloudDests(d.destinations || []); setRcloneOk(!!d.rclone_installed); }).catch(() => {});
  useEffect(() => { load(); loadPolicies(); loadCloud(); }, []);

  const restore = (name: string) => {
    setRestoreModal({ name, targetDir: '/tmp/carbon-restore' });
  };

  const runRestore = async () => {
    if (!restoreModal || !restoreModal.targetDir.trim()) return;
    try {
      const r = await api<any>(`/api/backups/${encodeURIComponent(restoreModal.name)}/restore`, { method: 'POST', body: { target_dir: restoreModal.targetDir.trim() } as any });
      toast(`Restored ${r.entries ?? 0} entries into ${restoreModal.targetDir.trim()}`);
      setRestoreModal(null);
    } catch (e: unknown) { toast(errMsg(e), 'err'); }
  };

  const create = async (target: string, label: string) => {
    setCreating(true);
    try { await api('/api/backups/create', { method: 'POST', body: { target, label } as any }); toast('Backup snapshot created'); load(); } catch (e: unknown) { toast(errMsg(e), 'err'); } finally { setCreating(false); }
  };

  return (
    <div>
      <PageHeader
        title="Backups & Snapshots"
        subtitle="Create downloadable tar.gz snapshots of Carbon configuration and Compose stacks."
        actions={
          <div className="flex flex-wrap gap-2">
            <input
              ref={importRef}
              type="file"
              accept=".tar.gz,.tgz"
              className="hidden"
              onChange={async (e) => {
                const f = e.target.files?.[0];
                e.target.value = '';
                if (!f) return;
                try {
                  const res = await fetch('/api/backups/migration/import', {
                    method: 'POST',
                    credentials: 'same-origin',
                    headers: { 'X-Carbon-Request': '1' },
                    body: f,
                  });
                  const d = await res.json().catch(() => ({}));
                  if (!res.ok) throw new Error(d.error || `HTTP ${res.status}`);
                  toast(`Imported ${(d.imported || []).length} config file(s) from migration bundle`);
                  load(); loadPolicies(); loadCloud();
                } catch (err: unknown) { toast(errMsg(err), 'err'); }
              }}
            />
            <Button size="sm" onClick={() => importRef.current?.click()}><Upload className="h-3.5 w-3.5" /> Import Migration</Button>
            <Button size="sm" onClick={async () => {
              try { const r: any = await api('/api/backups/migration/export', { method: 'POST' }); toast(`Migration bundle ready: ${r.name}`); load(); } catch (e: unknown) { toast(errMsg(e), 'err'); }
            }}>Export Migration</Button>
            <Button size="sm" disabled={creating} onClick={() => create('config', 'config')}>Snapshot Config</Button>
            <Button size="sm" variant="primary" disabled={creating} onClick={() => create('compose', 'stacks')}>Snapshot Compose Stacks</Button>
          </div>
        }
      />
      <Panel bodyClass="p-0">
        {loadingList ? (
          <TableSkeleton rows={4} cols={4} />
        ) : list.length === 0 ? (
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
                      {b.name.endsWith('.enc') ? (
                        <Button size="sm" title="Decrypt backup" onClick={() => setPassModal({ name: b.name, mode: 'decrypt', passphrase: '' })}><LockOpen className="h-3 w-3" /></Button>
                      ) : (
                        <Button size="sm" title="Encrypt backup (AES-256)" onClick={() => setPassModal({ name: b.name, mode: 'encrypt', passphrase: '' })}><Lock className="h-3 w-3" /></Button>
                      )}
                      <Button size="sm" variant="danger" onClick={() => setConfirmState({
                        title: 'Delete backup snapshot',
                        message: `Delete backup "${b.name}" permanently?`,
                        onConfirm: async () => {
                          await api(`/api/backups/${encodeURIComponent(b.name)}`, { method: 'DELETE' });
                          toast('Deleted'); load();
                        },
                      })}><Trash2 className="h-3 w-3" /></Button>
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
            <input value={policyForm.destination} onChange={(e) => setPolicyForm({ ...policyForm, destination: e.target.value })} placeholder="Remote copy (optional) user@host:/backups/ or cloud destination name" className="h-8 w-64 rounded-[6px] border border-[#ebebeb] px-2.5 font-mono text-[12px]" />
            <Button size="sm" variant="primary" onClick={async () => {
              try {
                await api('/api/backups/policies', { method: 'POST', body: { name: policyForm.name, target: policyForm.target, interval: policyForm.interval, retention: parseInt(policyForm.retention || '7', 10), destination: policyForm.destination } as any });
                toast('Backup policy created'); setPolicyForm({ name: '', target: 'config', interval: 'daily', retention: '7', destination: '' }); loadPolicies();
              } catch (e: unknown) { toast(errMsg(e), 'err'); }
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
                        catch (e: unknown) { toast(errMsg(e), 'err'); }
                      }}>Run now</Button>
                      <Button size="sm" variant="danger" onClick={() => setConfirmState({
                        title: 'Delete backup policy',
                        message: `Delete policy "${p.name}"? Existing snapshots are kept.`,
                        onConfirm: async () => {
                          try { await api(`/api/backups/policies/${encodeURIComponent(p.id)}`, { method: 'DELETE' }); toast('Policy deleted'); loadPolicies(); }
                          catch (e: unknown) { toast(errMsg(e), 'err'); }
                        },
                      })}><Trash2 className="h-3.5 w-3.5" /></Button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>
      <Panel title="Cloud Destinations (rclone)" subtitle={`S3, Cloudflare R2, MinIO, Backblaze B2, WebDAV & SFTP · rclone: ${rcloneOk ? 'installed' : 'not installed (apt install -y rclone)'}`} className="mt-5">
        <div className="mb-3 flex flex-wrap gap-1.5">
          {[
            { id: 'r2', label: 'Cloudflare R2' },
            { id: 's3', label: 'AWS S3' },
            { id: 'b2', label: 'Backblaze B2' },
            { id: 'minio', label: 'MinIO' },
            { id: 'webdav', label: 'WebDAV' },
            { id: 'sftp', label: 'SFTP' },
          ].map((p) => (
            <button
              key={p.id}
              type="button"
              onClick={() => setCloudForm({ ...cloudForm, provider: p.id })}
              className={`inline-flex items-center gap-2 rounded-[7px] border px-2.5 py-1.5 text-[12px] font-medium transition-colors ${
                cloudForm.provider === p.id
                  ? 'border-[#171717] bg-[#fafafa] text-[#171717]'
                  : 'border-[#ebebeb] bg-white text-[#666] hover:border-[#d4d4d4]'
              }`}
            >
              <BrandLogo name={p.id} label={p.label} size="xs" />
              {p.label}
            </button>
          ))}
        </div>
        <div className="mb-3 flex flex-wrap gap-2">
          <input value={cloudForm.name} onChange={(e) => setCloudForm({ ...cloudForm, name: e.target.value })} placeholder="remote-name" className="h-8 w-32 rounded-[6px] border border-[#ebebeb] px-2.5 font-mono text-[12px]" />
          <select value={cloudForm.provider} onChange={(e) => setCloudForm({ ...cloudForm, provider: e.target.value })} className="h-8 rounded-[6px] border border-[#ebebeb] px-2 text-[12px]">
            <option value="r2">Cloudflare R2</option>
            <option value="s3">AWS S3</option>
            <option value="minio">MinIO</option>
            <option value="b2">Backblaze B2</option>
            <option value="webdav">WebDAV</option>
            <option value="sftp">SFTP</option>
          </select>
          <input value={cloudForm.bucket_or_path} onChange={(e) => setCloudForm({ ...cloudForm, bucket_or_path: e.target.value })} placeholder="bucket/prefix" className="h-8 w-40 rounded-[6px] border border-[#ebebeb] px-2.5 font-mono text-[12px]" />
          <input value={cloudForm.endpoint} onChange={(e) => setCloudForm({ ...cloudForm, endpoint: e.target.value })} placeholder="endpoint / host" className="h-8 w-48 rounded-[6px] border border-[#ebebeb] px-2.5 font-mono text-[12px]" />
          <input value={cloudForm.access_key} onChange={(e) => setCloudForm({ ...cloudForm, access_key: e.target.value })} placeholder="access key / user" className="h-8 w-36 rounded-[6px] border border-[#ebebeb] px-2.5 font-mono text-[12px]" />
          <input type="password" value={cloudForm.secret_key} onChange={(e) => setCloudForm({ ...cloudForm, secret_key: e.target.value })} placeholder="secret key" className="h-8 w-36 rounded-[6px] border border-[#ebebeb] px-2.5 font-mono text-[12px]" />
          <Button size="sm" variant="primary" onClick={async () => {
            try { await api('/api/backups/cloud', { method: 'POST', body: cloudForm as any }); toast('Cloud destination added'); setCloudForm({ name: '', provider: 'r2', bucket_or_path: '', endpoint: '', access_key: '', secret_key: '', region: '' }); loadCloud(); } catch (e: unknown) { toast(errMsg(e), 'err'); }
          }}>Add Remote</Button>
        </div>
        {cloudDests.length > 0 && (
          <div className="divide-y divide-[#ebebeb]">
            {cloudDests.map((d) => (
              <div key={d.id} className="flex items-center justify-between py-2 text-[13px]">
                <span className="inline-flex items-center gap-2 font-mono"><BrandLogo name={d.provider} size="xs" />{d.name} <Badge tone="blue">{d.provider}</Badge> <span className="text-[#8f8f8f]">{d.bucket_or_path}</span></span>
                <div className="inline-flex gap-1.5">
                  <Button size="sm" onClick={async () => {
                    setCloudBrowser({ id: d.id, name: d.name, files: [], loading: true });
                    try {
                      const r = await api<any>(`/api/backups/cloud/${encodeURIComponent(d.id)}/files`);
                      setCloudBrowser({ id: d.id, name: d.name, files: Array.isArray(r.files) ? r.files : [], loading: false });
                    } catch (e: unknown) {
                      toast(errMsg(e), 'err');
                      setCloudBrowser(null);
                    }
                  }}><FolderOpen className="h-3 w-3" /> Browse</Button>
                  <Button size="sm" onClick={async () => { try { await api(`/api/backups/cloud/${d.id}/test`, { method: 'POST' }); toast('Connection OK'); } catch (e: unknown) { toast(errMsg(e), 'err'); } }}>Test</Button>
                  <Button size="sm" disabled={list.length === 0} title={list.length === 0 ? 'Create a local backup first' : 'Upload the most recent local backup'} onClick={async () => {
                    const latest = [...list].sort((a, b) => (b.modified_epoch || 0) - (a.modified_epoch || 0))[0];
                    if (!latest) { toast('No local backups to upload', 'err'); return; }
                    try {
                      await api(`/api/backups/cloud/${encodeURIComponent(d.id)}/upload`, { method: 'POST', body: { name: latest.name } as any });
                      toast(`Uploaded ${latest.name} to ${d.name}`);
                    } catch (e: unknown) { toast(errMsg(e), 'err'); }
                  }}><Upload className="h-3 w-3" /> Upload latest</Button>
                  <Button size="sm" variant="danger" onClick={async () => { await api(`/api/backups/cloud/${d.id}`, { method: 'DELETE' }); loadCloud(); }}><Trash2 className="h-3 w-3" /></Button>
                </div>
              </div>
            ))}
          </div>
        )}
      </Panel>

      <Modal
        open={!!restoreModal}
        title={restoreModal ? `Restore ${restoreModal.name}` : 'Restore Backup'}
        onClose={() => setRestoreModal(null)}
        footer={
          <>
            <Button onClick={() => setRestoreModal(null)}>Cancel</Button>
            <Button variant="primary" onClick={runRestore}>Restore Snapshot</Button>
          </>
        }
      >
        {restoreModal && (
          <label className="block">
            <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">Target directory</span>
            <input
              autoFocus
              value={restoreModal.targetDir}
              onChange={(e) => setRestoreModal({ ...restoreModal, targetDir: e.target.value })}
              className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px] outline-none focus:border-[#171717]"
            />
            <span className="mt-1.5 block text-[11.5px] text-[#8f8f8f]">Archive entries are safety-validated against path traversal before extraction.</span>
          </label>
        )}
      </Modal>

      <Modal
        open={!!passModal}
        title={passModal ? `${passModal.mode === 'encrypt' ? 'Encrypt' : 'Decrypt'} ${passModal.name}` : ''}
        onClose={() => setPassModal(null)}
        footer={
          <>
            <Button onClick={() => setPassModal(null)}>Cancel</Button>
            <Button variant="primary" disabled={!passModal?.passphrase || passModal.passphrase.length < 8} onClick={async () => {
              if (!passModal) return;
              try {
                const r = await api<any>(`/api/backups/${encodeURIComponent(passModal.name)}/${passModal.mode}`, { method: 'POST', body: { passphrase: passModal.passphrase } as any });
                toast(passModal.mode === 'encrypt' ? `Encrypted backup created: ${r.name}` : `Decrypted backup ready: ${r.name}`);
                setPassModal(null);
                load();
              } catch (e: unknown) { toast(errMsg(e), 'err'); }
            }}>{passModal?.mode === 'encrypt' ? 'Encrypt' : 'Decrypt'}</Button>
          </>
        }
      >
        {passModal && (
          <label className="block">
            <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">
              {passModal.mode === 'encrypt'
                ? 'Passphrase (min 8 chars; encrypts a `.enc` copy with AES-256-CBC + PBKDF2 — the original is kept)'
                : 'Passphrase used at encryption time (the decrypted archive is verified before it is kept)'}
            </span>
            <input
              autoFocus
              type="password"
              value={passModal.passphrase}
              onChange={(e) => setPassModal({ ...passModal, passphrase: e.target.value })}
              className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px] outline-none focus:border-[#171717]"
            />
          </label>
        )}
      </Modal>

      <Modal
        open={!!cloudBrowser}
        title={cloudBrowser ? `Remote Files · ${cloudBrowser.name}` : 'Remote Files'}
        onClose={() => setCloudBrowser(null)}
        wide
        footer={<Button onClick={() => setCloudBrowser(null)}>Close</Button>}
      >
        {cloudBrowser && (
          cloudBrowser.loading ? (
            <div className="py-8 text-center text-[13px] text-[#8f8f8f]">Listing remote snapshots…</div>
          ) : cloudBrowser.files.length === 0 ? (
            <div className="py-8 text-center text-[13px] text-[#8f8f8f]">No files found in this remote path.</div>
          ) : (
            <div className="max-h-80 divide-y divide-[#ebebeb] overflow-auto rounded-[8px] border border-[#ebebeb]">
              {cloudBrowser.files.map((f: any) => (
                <div key={f.Path || f.Name} className="flex items-center justify-between gap-3 px-3 py-2 text-[12.5px]">
                  <div className="min-w-0">
                    <div className="truncate font-mono font-medium text-[#171717]">{f.Name || f.Path}</div>
                    <div className="font-mono text-[11px] text-[#8f8f8f]">{fmtBytes(Number(f.Size) || 0)}</div>
                  </div>
                  <Button
                    size="sm"
                    variant="primary"
                    onClick={async () => {
                      try {
                        await api(`/api/backups/cloud/${encodeURIComponent(cloudBrowser.id)}/download`, {
                          method: 'POST',
                          body: { file: f.Name || f.Path } as any,
                        });
                        toast(`Downloaded ${f.Name || f.Path} into local backups`);
                        load();
                      } catch (e: unknown) { toast(errMsg(e), 'err'); }
                    }}
                  >
                    <Download className="h-3 w-3" /> Pull to Local
                  </Button>
                </div>
              ))}
            </div>
          )
        )}
      </Modal>

      <ConfirmDialog
        open={!!confirmState}
        title={confirmState?.title || ''}
        message={confirmState?.message || ''}
        confirmLabel="Delete"
        onConfirm={async () => { if (confirmState) await confirmState.onConfirm(); }}
        onClose={() => setConfirmState(null)}
      />
    </div>
  );
}

// ---- TERMINAL ----
declare global { interface Window { Terminal: any; FitAddon: any; } }
const QUICK_CMDS = ['docker ps', 'free -h', 'df -h', 'ip addr', 'journalctl -n 40 --no-pager'];

