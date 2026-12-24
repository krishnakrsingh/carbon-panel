import React, { useEffect, useState } from 'react';
import { Plus, RefreshCw, Trash2 } from 'lucide-react';
import { api } from '../lib/api';
import { Badge, Button, Modal, PageHeader, Panel } from '../components/UI';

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
