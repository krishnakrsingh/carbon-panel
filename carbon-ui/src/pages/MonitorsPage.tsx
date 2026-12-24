import React, { useEffect, useState } from 'react';
import { Activity, RefreshCw, Trash2 } from 'lucide-react';
import { api, fmtTime } from '../lib/api';
import { Badge, Button, PageHeader, Panel } from '../components/UI';

export function MonitorsPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [list, setList] = useState<any[]>([]);
  const [form, setForm] = useState({ name: '', kind: 'http', target: 'https://', interval_secs: 60, public: false });

  const load = () => api('/api/monitors').then((d: any) => setList(d.monitors || [])).catch(() => {});
  useEffect(() => { load(); }, []);

  return (
    <div>
      <PageHeader
        title="Uptime Monitors"
        subtitle="Built-in HTTP/HTTPS & TCP probes with uptime % and optional read-only /status endpoint."
        actions={<Button size="sm" onClick={load}><RefreshCw className="h-3.5 w-3.5" /> Refresh</Button>}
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
            try { await api('/api/monitors', { method: 'POST', body: form as any }); toast('Monitor added'); setForm({ name: '', kind: 'http', target: 'https://', interval_secs: 60, public: false }); load(); } catch (e: any) { toast(e.message, 'err'); }
          }}>Add</Button>
        </div>
      </Panel>
      <Panel title="Active Checks" bodyClass="p-0">
        {list.length === 0 ? (
          <div className="flex flex-col items-center py-10 text-[#8f8f8f]"><Activity className="mb-2 h-6 w-6 opacity-40" /><div className="text-[13px]">No monitors configured yet.</div></div>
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
                  <td className="px-4 py-2.5 font-mono">{m.uptime_pct}%</td>
                  <td className="px-4 py-2.5 font-mono text-[#666]">{m.last_latency_ms}ms · {fmtTime(m.last_checked_epoch)}</td>
                  <td className="px-4 py-2.5 text-right">
                    <div className="inline-flex gap-1.5">
                      <Button size="sm" onClick={async () => { await api(`/api/monitors/${m.id}/check`, { method: 'POST' }); load(); }}>Check</Button>
                      <Button size="sm" variant="danger" onClick={async () => { await api(`/api/monitors/${m.id}`, { method: 'DELETE' }); load(); }}><Trash2 className="h-3 w-3" /></Button>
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
