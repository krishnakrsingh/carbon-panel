import React, { useEffect, useState } from 'react';
import { Activity, ExternalLink, RefreshCw, Trash2 } from 'lucide-react';
import {api, fmtTime, errMsg } from '../lib/api';
import { Badge, Button, ConfirmDialog, EmptyState, Modal, PageHeader, Panel, TableSkeleton } from '../components/UI';

function latencyColor(ms?: number): string {
  if (!ms || ms <= 0) return 'text-[#8f8f8f]';
  if (ms < 150) return 'text-emerald-600';
  if (ms < 500) return 'text-amber-600';
  return 'text-[#c50000]';
}

export function MonitorsPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [list, setList] = useState<any[]>([]);
  const [loading, setLoading] = useState(true);
  const [form, setForm] = useState({ name: '', kind: 'http', target: 'https://', interval_secs: 60, public: false });
  const [confirmDelete, setConfirmDelete] = useState<any>(null);
  const [editItem, setEditItem] = useState<any>(null);
  const [statusCfg, setStatusCfg] = useState({ title: 'Service Status', accent_color: '#171717', banner: '' });

  const load = () => {
    api('/api/monitors').then((d: any) => setList(d.monitors || [])).catch(() => {}).finally(() => setLoading(false));
    api('/api/monitors/status-config').then((c: any) => { if (c?.title) setStatusCfg(c); }).catch(() => {});
  };
  useEffect(() => { load(); }, []);

  return (
    <div>
      <PageHeader
        title="Uptime Monitors"
        subtitle="Built-in HTTP/HTTPS & TCP probes with uptime %, latency color coding, and public /status page."
        actions={
          <div className="flex items-center gap-2">
            <a
              href="/status.xml"
              target="_blank"
              rel="noreferrer"
              className="inline-flex h-8 items-center gap-1.5 rounded-[6px] border border-[#ebebeb] bg-white px-2.5 text-[12.5px] font-medium text-[#4d4d4d] hover:bg-[#f2f2f2]"
            >
              RSS Feed
            </a>
            <a
              href="/status"
              target="_blank"
              rel="noreferrer"
              className="inline-flex h-8 items-center gap-1.5 rounded-[6px] border border-[#ebebeb] bg-white px-2.5 text-[12.5px] font-medium text-[#171717] hover:bg-[#f2f2f2]"
            >
              <ExternalLink className="h-3.5 w-3.5" /> Public /status
            </a>
            <Button size="sm" onClick={load}><RefreshCw className="h-3.5 w-3.5" /> Refresh</Button>
          </div>
        }
      />
      <Panel title="Add Monitor" className="mb-5">
        <div className="flex flex-wrap items-center gap-2">
          <input value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} placeholder="Service name" className="h-8 w-44 rounded-[6px] border border-[#ebebeb] px-2.5 text-[12.5px]" />
          <select value={form.kind} onChange={(e) => setForm({ ...form, kind: e.target.value })} className="h-8 rounded-[6px] border border-[#ebebeb] px-2 text-[12.5px]">
            <option value="http">HTTP(S)</option>
            <option value="tcp">TCP</option>
          </select>
          <input value={form.target} onChange={(e) => setForm({ ...form, target: e.target.value })} placeholder="https://app.example.com/healthz" className="h-8 w-72 rounded-[6px] border border-[#ebebeb] px-2.5 font-mono text-[12.5px]" />
          <label className="flex items-center gap-1.5 text-[12px]"><input type="checkbox" checked={form.public} onChange={(e) => setForm({ ...form, public: e.target.checked })} /> Public /status</label>
          <Button size="sm" variant="primary" onClick={async () => {
            try { await api('/api/monitors', { method: 'POST', body: form as any }); toast('Monitor added'); setForm({ name: '', kind: 'http', target: 'https://', interval_secs: 60, public: false }); load(); } catch (e: unknown) { toast(errMsg(e), 'err'); }
          }}>Add</Button>
        </div>
      </Panel>
      <Panel title="Active Checks" bodyClass="p-0">
        {loading ? (
          <TableSkeleton rows={4} cols={6} />
        ) : list.length === 0 ? (
          <EmptyState
            icon={<Activity className="h-5 w-5" />}
            title="No monitors configured yet"
            desc="Add an HTTP(S) or TCP check above to track uptime and expose selected services on /status."
          />
        ) : (
          <table className="w-full text-left text-[13px]">
            <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
              <tr><th className="px-4 py-2">Service</th><th className="px-4 py-2">Target</th><th className="px-4 py-2">Status</th><th className="px-4 py-2">Uptime</th><th className="px-4 py-2">Latency</th><th className="px-4 py-2 text-right">Actions</th></tr>
            </thead>
            <tbody className="divide-y divide-[#ebebeb]">
              {list.map((m) => (
                <tr key={m.id} className="hover:bg-[#fafafa]">
                  <td className="px-4 py-2.5 font-medium">{m.name} {m.public && <Badge tone="blue">public</Badge>}</td>
                  <td className="px-4 py-2.5 font-mono text-[12px] text-[#666]">{m.target}</td>
                  <td className="px-4 py-2.5"><Badge tone={m.last_status === 'up' ? 'ok' : m.last_status === 'down' ? 'err' : 'neutral'}>{m.last_status || 'pending'}</Badge></td>
                  <td className="px-4 py-2.5 font-mono">
                    <div>{m.uptime_pct}%</div>
                    {Array.isArray(m.recent_ok) && m.recent_ok.length > 0 && (
                      <div className="mt-1 flex items-center gap-[2px]" title="Recent check history">
                        {m.recent_ok.slice(-16).map((ok: boolean, i: number) => (
                          <span key={i} className={`h-2.5 w-1.5 rounded-[1px] ${ok ? 'bg-emerald-500' : 'bg-[#c50000]'}`} />
                        ))}
                      </div>
                    )}
                  </td>
                  <td className="px-4 py-2.5 font-mono">
                    <span className={latencyColor(m.last_latency_ms)}>{m.last_latency_ms}ms</span>
                    <span className="ml-1.5 text-[11px] text-[#8f8f8f]">· {fmtTime(m.last_checked_epoch)}</span>
                  </td>
                  <td className="px-4 py-2.5 text-right">
                    <div className="inline-flex gap-1.5">
                      <Button size="sm" onClick={async () => { await api(`/api/monitors/${m.id}/check`, { method: 'POST' }); load(); }}>Check</Button>
                      <Button size="sm" onClick={() => setEditItem({ ...m })}>Edit</Button>
                      <Button size="sm" variant="danger" onClick={() => setConfirmDelete(m)}><Trash2 className="h-3 w-3" /></Button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>
      <Panel title="Customize Public /status Page" subtitle="Title, accent color, and incident banner returned on /status (JSON) and /status.xml (RSS)." className="mt-5">
        <div className="flex flex-wrap items-center gap-2">
          <input
            value={statusCfg.title}
            onChange={(e) => setStatusCfg({ ...statusCfg, title: e.target.value })}
            placeholder="Status page title"
            className="h-8 w-52 rounded-[6px] border border-[#ebebeb] px-2.5 text-[12.5px]"
          />
          <input
            type="color"
            value={statusCfg.accent_color || '#171717'}
            onChange={(e) => setStatusCfg({ ...statusCfg, accent_color: e.target.value })}
            className="h-8 w-10 cursor-pointer rounded-[6px] border border-[#ebebeb] bg-white p-0.5"
            title="Accent color"
          />
          <input
            value={statusCfg.banner}
            onChange={(e) => setStatusCfg({ ...statusCfg, banner: e.target.value })}
            placeholder="Optional incident banner message"
            className="h-8 flex-1 min-w-[220px] rounded-[6px] border border-[#ebebeb] px-2.5 text-[12.5px]"
          />
          <Button
            size="sm"
            variant="primary"
            onClick={async () => {
              try {
                await api('/api/monitors/status-config', { method: 'PUT', body: statusCfg as any });
                toast('Status page settings saved');
              } catch (e: unknown) { toast(errMsg(e), 'err'); }
            }}
          >
            Save Branding
          </Button>
        </div>
      </Panel>
      <Modal
        open={!!editItem}
        title={editItem ? `Edit ${editItem.name}` : 'Edit Monitor'}
        onClose={() => setEditItem(null)}
        footer={
          <>
            <Button onClick={() => setEditItem(null)}>Cancel</Button>
            <Button
              variant="primary"
              onClick={async () => {
                if (!editItem) return;
                try {
                  await api(`/api/monitors/${editItem.id}`, {
                    method: 'PUT',
                    body: {
                      name: editItem.name,
                      kind: editItem.kind,
                      target: editItem.target,
                      interval_secs: Number(editItem.interval_secs) || 60,
                      public: !!editItem.public,
                    } as any,
                  });
                  toast('Monitor updated');
                  setEditItem(null);
                  load();
                } catch (e: unknown) { toast(errMsg(e), 'err'); }
              }}
            >
              Save Changes
            </Button>
          </>
        }
      >
        {editItem && (
          <div className="space-y-3">
            <input value={editItem.name || ''} onChange={(e) => setEditItem({ ...editItem, name: e.target.value })} placeholder="Name" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]" />
            <div className="grid grid-cols-2 gap-2">
              <select value={editItem.kind || 'http'} onChange={(e) => setEditItem({ ...editItem, kind: e.target.value })} className="rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]">
                <option value="http">HTTP(S)</option>
                <option value="tcp">TCP</option>
              </select>
              <input type="number" value={editItem.interval_secs || 60} onChange={(e) => setEditItem({ ...editItem, interval_secs: e.target.value })} placeholder="Interval (s)" className="rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[13px]" />
            </div>
            <input value={editItem.target || ''} onChange={(e) => setEditItem({ ...editItem, target: e.target.value })} placeholder="https://example.com" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
            <label className="flex items-center gap-2 text-[12.5px]">
              <input type="checkbox" checked={!!editItem.public} onChange={(e) => setEditItem({ ...editItem, public: e.target.checked })} />
              Show on public /status page
            </label>
          </div>
        )}
      </Modal>
      <ConfirmDialog
        open={!!confirmDelete}
        title="Delete monitor"
        message={`Delete uptime monitor "${confirmDelete?.name}"?`}
        confirmLabel="Delete"
        onConfirm={async () => {
          if (!confirmDelete) return;
          await api(`/api/monitors/${confirmDelete.id}`, { method: 'DELETE' });
          toast('Monitor removed');
          load();
        }}
        onClose={() => setConfirmDelete(null)}
      />
    </div>
  );
}
