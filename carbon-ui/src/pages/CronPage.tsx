import React, { useEffect, useState } from 'react';
import { Clock, History, Pause, Play, Plus, RefreshCw, Trash2 } from 'lucide-react';
import {api, fmtTime, errMsg } from '../lib/api';
import { Badge, Button, ConfirmDialog, Drawer, EmptyState, Modal, PageHeader, Panel } from '../components/UI';

const SCHEDULE_PRESETS = [
  { label: 'Every 5 min', mins: 5 },
  { label: 'Every 15 min', mins: 15 },
  { label: 'Hourly', mins: 60 },
  { label: 'Every 6 hours', mins: 360 },
  { label: 'Daily', mins: 1440 },
  { label: 'Weekly', mins: 10080 },
];

const JOB_TEMPLATES = [
  { kind: 'shell', label: 'Shell Command', cmd: '' },
  { kind: 'http', label: 'HTTP Health Ping', cmd: 'curl -fsS https://example.com/healthz' },
  { kind: 'docker', label: 'Docker Prune Unused', cmd: 'docker system prune -af --filter "until=168h"' },
  { kind: 'logs', label: 'Vacuum Journal Logs', cmd: 'journalctl --vacuum-time=14d' },
];

export function CronPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [list, setList] = useState<any[]>([]);
  const [open, setOpen] = useState(false);
  const [editId, setEditId] = useState<string | null>(null);
  const [form, setForm] = useState({ name: '', kind: 'shell', command: '', interval_mins: 60, schedule_label: 'Hourly' });
  const [historyJob, setHistoryJob] = useState<any>(null);
  const [confirmDelete, setConfirmDelete] = useState<any>(null);
  const [runningId, setRunningId] = useState('');

  const load = () => api<any[]>('/api/crons').then((d) => setList(Array.isArray(d) ? d : [])).catch(() => {});
  useEffect(() => { load(); }, []);

  const openCreate = () => {
    setEditId(null);
    setForm({ name: '', kind: 'shell', command: '', interval_mins: 60, schedule_label: 'Hourly' });
    setOpen(true);
  };

  const openEdit = (j: any) => {
    setEditId(j.id);
    setForm({
      name: j.name || '',
      kind: j.kind || 'shell',
      command: j.command || '',
      interval_mins: j.interval_mins || 60,
      schedule_label: j.schedule_label || `${j.interval_mins}m`,
    });
    setOpen(true);
  };

  const save = async () => {
    if (!form.name.trim() || !form.command.trim()) {
      toast('Name and command are required', 'err');
      return;
    }
    try {
      if (editId) {
        await api(`/api/crons/${editId}`, { method: 'PUT', body: form as any });
        toast('Job updated');
      } else {
        await api('/api/crons', { method: 'POST', body: form as any });
        toast('Job created');
      }
      setOpen(false);
      load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    }
  };

  const runNow = async (j: any) => {
    setRunningId(j.id);
    try {
      const updated = await api<any>(`/api/crons/${j.id}/run`, { method: 'POST' });
      toast(updated.last_exit_code === 0 ? 'Job succeeded' : `Exited with code ${updated.last_exit_code}`, updated.last_exit_code === 0 ? 'ok' : 'err');
      load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    } finally {
      setRunningId('');
    }
  };

  const toggle = async (j: any) => {
    try {
      await api(`/api/crons/${j.id}/toggle`, { method: 'POST' });
      toast(j.enabled ? 'Job paused' : 'Job enabled');
      load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    }
  };

  return (
    <div>
      <PageHeader
        title="Cron Jobs"
        subtitle="Schedule recurring maintenance scripts, HTTP health pings, and cleanup tasks with run history."
        actions={
          <>
            <Button size="sm" onClick={load}><RefreshCw className="h-3.5 w-3.5" /></Button>
            <Button size="sm" variant="primary" onClick={openCreate}><Plus className="h-3.5 w-3.5" /> New Job</Button>
          </>
        }
      />

      <Panel bodyClass="p-0">
        {list.length === 0 ? (
          <EmptyState
            icon={<Clock className="h-5 w-5" />}
            title="No scheduled jobs yet"
            desc="Create a job using schedule presets like Hourly, Daily, or Weekly with built-in output logs."
            action={<Button size="sm" variant="primary" onClick={openCreate}><Plus className="h-3.5 w-3.5" /> Create first job</Button>}
          />
        ) : (
          <table className="w-full text-left text-[13px]">
            <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
              <tr>
                <th className="px-4 py-2">Job</th>
                <th className="px-4 py-2">Schedule</th>
                <th className="px-4 py-2">Last Run</th>
                <th className="px-4 py-2">Status</th>
                <th className="px-4 py-2 text-right">Actions</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-[#ebebeb]">
              {list.map((j) => (
                <tr key={j.id} className="hover:bg-[#fafafa]">
                  <td className="px-4 py-2.5">
                    <div className="flex items-center gap-2 font-medium text-[#171717]">
                      <span>{j.name}</span>
                      {j.kind && j.kind !== 'shell' && <Badge tone="blue">{j.kind}</Badge>}
                    </div>
                    <div className="max-w-md truncate font-mono text-[11.5px] text-[#8f8f8f]">{j.command}</div>
                  </td>
                  <td className="px-4 py-2.5 font-mono text-[12px] text-[#4d4d4d]">
                    {j.schedule_label || `Every ${j.interval_mins}m`}
                  </td>
                  <td className="px-4 py-2.5 font-mono text-[11.5px] text-[#666]">
                    {j.last_run_epoch ? fmtTime(j.last_run_epoch) : 'Never'}
                  </td>
                  <td className="px-4 py-2.5">
                    {!j.enabled ? (
                      <Badge tone="neutral">Paused</Badge>
                    ) : j.last_exit_code == null ? (
                      <Badge tone="neutral">Pending</Badge>
                    ) : j.last_exit_code === 0 ? (
                      <Badge tone="ok">OK</Badge>
                    ) : (
                      <Badge tone="err">Exit {j.last_exit_code}</Badge>
                    )}
                  </td>
                  <td className="px-4 py-2.5 text-right">
                    <div className="inline-flex items-center gap-1.5">
                      <Button size="sm" onClick={() => setHistoryJob(j)} title="Run history"><History className="h-3.5 w-3.5" /></Button>
                      <Button size="sm" onClick={() => toggle(j)} title={j.enabled ? 'Pause' : 'Enable'}>
                        {j.enabled ? <Pause className="h-3.5 w-3.5" /> : <Play className="h-3.5 w-3.5" />}
                      </Button>
                      <Button size="sm" onClick={() => openEdit(j)}>Edit</Button>
                      <Button size="sm" variant="primary" disabled={runningId === j.id} onClick={() => runNow(j)}>
                        {runningId === j.id ? 'Running…' : 'Run'}
                      </Button>
                      <Button size="sm" variant="danger" onClick={() => setConfirmDelete(j)}><Trash2 className="h-3 w-3" /></Button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>

      <Modal
        open={open}
        title={editId ? 'Edit Cron Job' : 'New Cron Job'}
        onClose={() => setOpen(false)}
        footer={
          <>
            <Button onClick={() => setOpen(false)}>Cancel</Button>
            <Button variant="primary" onClick={save}>{editId ? 'Save Changes' : 'Create Job'}</Button>
          </>
        }
      >
        <div className="space-y-3.5">
          {!editId && (
            <div>
              <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">Template</span>
              <div className="flex flex-wrap gap-1.5">
                {JOB_TEMPLATES.map((t) => (
                  <button
                    key={t.kind}
                    type="button"
                    onClick={() => setForm((p) => ({ ...p, kind: t.kind, name: p.name || t.label, command: t.cmd || p.command }))}
                    className={`rounded-full border px-2.5 py-1 text-[11.5px] font-medium transition-colors ${
                      form.kind === t.kind ? 'border-[#171717] bg-[#171717] text-white' : 'border-[#ebebeb] bg-white text-[#4d4d4d] hover:bg-[#fafafa]'
                    }`}
                  >
                    {t.label}
                  </button>
                ))}
              </div>
            </div>
          )}
          <label className="block">
            <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Job name</span>
            <input value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} placeholder="Nightly cleanup" className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px]" />
          </label>
          <label className="block">
            <span className="mb-1 block text-[12px] font-medium text-[#4d4d4d]">Command</span>
            <input value={form.command} onChange={(e) => setForm({ ...form, command: e.target.value })} placeholder="curl -fsS https://..." className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px]" />
          </label>
          <div>
            <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">Schedule preset</span>
            <div className="mb-2 flex flex-wrap gap-1.5">
              {SCHEDULE_PRESETS.map((p) => (
                <button
                  key={p.mins}
                  type="button"
                  onClick={() => setForm((prev) => ({ ...prev, interval_mins: p.mins, schedule_label: p.label }))}
                  className={`rounded-[6px] border px-2.5 py-1 text-[11.5px] font-medium transition-colors ${
                    form.interval_mins === p.mins ? 'border-[#171717] bg-[#f2f2f2] text-[#171717]' : 'border-[#ebebeb] bg-white text-[#666] hover:bg-[#fafafa]'
                  }`}
                >
                  {p.label}
                </button>
              ))}
            </div>
            <div className="flex items-center gap-2 text-[12px] text-[#666]">
              <span>Custom interval (minutes):</span>
              <input
                type="number"
                min={1}
                value={form.interval_mins}
                onChange={(e) => {
                  const m = Math.max(1, Number(e.target.value) || 60);
                  setForm({ ...form, interval_mins: m, schedule_label: `Every ${m}m` });
                }}
                className="w-24 rounded-[6px] border border-[#ebebeb] px-2.5 py-1 font-mono text-[12.5px] text-[#171717]"
              />
            </div>
          </div>
        </div>
      </Modal>

      <Drawer
        open={!!historyJob}
        title={historyJob ? `${historyJob.name} — Run History` : ''}
        subtitle={historyJob ? historyJob.command : undefined}
        onClose={() => setHistoryJob(null)}
      >
        {historyJob && (
          <div className="space-y-3">
            {(historyJob.history || []).length === 0 ? (
              historyJob.last_output ? (
                <pre className="overflow-auto rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[11.5px]">{historyJob.last_output}</pre>
              ) : (
                <div className="py-8 text-center text-[13px] text-[#8f8f8f]">No execution history recorded yet.</div>
              )
            ) : (
              (historyJob.history || []).map((run: any, idx: number) => (
                <div key={idx} className="overflow-hidden rounded-[8px] border border-[#ebebeb]">
                  <div className="flex items-center justify-between border-b border-[#ebebeb] bg-[#fafafa] px-3 py-2 text-[12px]">
                    <span className="font-mono text-[#4d4d4d]">{fmtTime(run.epoch)}</span>
                    <div className="flex items-center gap-2">
                      <span className="font-mono text-[11px] text-[#8f8f8f]">{run.duration_ms}ms</span>
                      <Badge tone={run.exit_code === 0 ? 'ok' : 'err'}>Exit {run.exit_code ?? '?'}</Badge>
                    </div>
                  </div>
                  <pre className="max-h-48 overflow-auto p-3 font-mono text-[11.5px] leading-relaxed text-[#333]">
                    {run.output || '(no output)'}
                  </pre>
                </div>
              ))
            )}
          </div>
        )}
      </Drawer>

      <ConfirmDialog
        open={!!confirmDelete}
        title="Delete cron job"
        message={`Delete "${confirmDelete?.name}"? Scheduled runs will stop immediately.`}
        confirmLabel="Delete"
        onConfirm={async () => {
          if (!confirmDelete) return;
          try {
            await api(`/api/crons/${confirmDelete.id}`, { method: 'DELETE' });
            toast('Deleted');
            load();
          } catch (e: unknown) {
            toast(errMsg(e), 'err');
          }
        }}
        onClose={() => setConfirmDelete(null)}
      />
    </div>
  );
}
