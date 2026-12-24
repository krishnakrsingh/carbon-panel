import React, { useEffect, useState } from 'react';
import { Archive, Download, Plus, RefreshCw, Trash2 } from 'lucide-react';
import { api, fmtBytes, fmtTime } from '../lib/api';
import { Badge, Button, EmptyState, Modal, PageHeader, Panel } from '../components/UI';

export function BackupsPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [list, setList] = useState<any[]>([]);
  const [creating, setCreating] = useState(false);
  const [policies, setPolicies] = useState<any[]>([]);
  const [policyForm, setPolicyForm] = useState({ name: '', target: 'config', interval: 'daily', retention: '7', destination: '' });
  const [cloudDests, setCloudDests] = useState<any[]>([]);
  const [rcloneOk, setRcloneOk] = useState(false);
  const [cloudForm, setCloudForm] = useState({ name: '', provider: 'r2', bucket_or_path: '', endpoint: '', access_key: '', secret_key: '', region: '' });
  const load = () => api('/api/backups').then((d) => setList(Array.isArray(d) ? d : [])).catch(() => {});
  const loadPolicies = () => api('/api/backups/policies').then((d) => setPolicies(Array.isArray(d) ? d : [])).catch(() => {});
  const loadCloud = () => api('/api/backups/cloud').then((d: any) => { setCloudDests(d.destinations || []); setRcloneOk(!!d.rclone_installed); }).catch(() => {});
  useEffect(() => { load(); loadPolicies(); loadCloud(); }, []);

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
            <Button size="sm" onClick={async () => {
              try { const r: any = await api('/api/backups/migration/export', { method: 'POST' }); toast(`Migration bundle ready: ${r.name}`); load(); } catch (e: any) { toast(e.message, 'err'); }
            }}>Export Migration</Button>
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
      <Panel title="Cloud Destinations (rclone)" subtitle={`S3, Cloudflare R2, MinIO, Backblaze B2, WebDAV & SFTP · rclone: ${rcloneOk ? 'installed' : 'not installed (apt install -y rclone)'}`} className="mt-5">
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
            try { await api('/api/backups/cloud', { method: 'POST', body: cloudForm as any }); toast('Cloud destination added'); setCloudForm({ name: '', provider: 'r2', bucket_or_path: '', endpoint: '', access_key: '', secret_key: '', region: '' }); loadCloud(); } catch (e: any) { toast(e.message, 'err'); }
          }}>Add Remote</Button>
        </div>
        {cloudDests.length > 0 && (
          <div className="divide-y divide-[#ebebeb]">
            {cloudDests.map((d) => (
              <div key={d.id} className="flex items-center justify-between py-2 text-[13px]">
                <span className="font-mono">{d.name} <Badge tone="blue">{d.provider}</Badge> <span className="text-[#8f8f8f]">{d.bucket_or_path}</span></span>
                <div className="inline-flex gap-1.5">
                  <Button size="sm" onClick={async () => { try { await api(`/api/backups/cloud/${d.id}/test`, { method: 'POST' }); toast('Connection OK'); } catch (e: any) { toast(e.message, 'err'); } }}>Test</Button>
                  <Button size="sm" variant="danger" onClick={async () => { await api(`/api/backups/cloud/${d.id}`, { method: 'DELETE' }); loadCloud(); }}><Trash2 className="h-3 w-3" /></Button>
                </div>
              </div>
            ))}
          </div>
        )}
      </Panel>
    </div>
  );
}

// ---- TERMINAL ----
declare global { interface Window { Terminal: any; FitAddon: any; } }
const QUICK_CMDS = ['docker ps', 'free -h', 'df -h', 'ip addr', 'journalctl -n 40 --no-pager'];

