import React, { useEffect, useMemo, useState } from 'react';
import { Download, RefreshCw, Search } from 'lucide-react';
import { fmtTime } from '../lib/api';
import { observabilityApi, type ActivityEvent } from '../features/observability/api';
import { Badge, Button, EmptyState, PageHeader, Panel } from '../components/UI';

export function ActivityPage() {
  const [list, setList] = useState<ActivityEvent[]>([]);
  const [q, setQ] = useState('');
  const [statusFilter, setStatusFilter] = useState<'all' | 'ok' | 'err'>('all');

  const load = () => observabilityApi.listActivity().then((d) => setList(Array.isArray(d) ? d : [])).catch(() => {});
  useEffect(() => { load(); }, []);

  const filtered = useMemo(() => {
    const query = q.trim().toLowerCase();
    return list.filter((a) => {
      if (statusFilter === 'ok' && a.status !== 'ok') return false;
      if (statusFilter === 'err' && a.status === 'ok') return false;
      if (!query) return true;
      return `${a.action || ''} ${a.detail || ''} ${a.actor || ''}`.toLowerCase().includes(query);
    });
  }, [list, q, statusFilter]);

  const downloadFile = (name: string, content: string, type: string) => {
    const blob = new Blob([content], { type });
    const a = document.createElement('a');
    a.href = URL.createObjectURL(blob);
    a.download = name;
    a.click();
    URL.revokeObjectURL(a.href);
  };

  const exportJson = () => {
    downloadFile('carbon-activity.json', JSON.stringify(filtered, null, 2), 'application/json');
  };

  const exportCsv = () => {
    const esc = (v: unknown) => `"${String(v ?? '').replace(/"/g, '""')}"`;
    const rows = [
      ['timestamp', 'action', 'status', 'detail'].join(','),
      ...filtered.map((a) => [esc(fmtTime(a.ts)), esc(a.action), esc(a.status), esc(a.detail)].join(',')),
    ];
    downloadFile('carbon-activity.csv', rows.join('\n'), 'text/csv');
  };

  return (
    <div>
      <PageHeader
        title="Activity"
        subtitle="Audit trail of recent actions performed by operators and AI agents."
        actions={
          <div className="flex flex-wrap items-center gap-2">
            <div className="relative">
              <Search className="pointer-events-none absolute top-2 left-2.5 h-3.5 w-3.5 text-[#a1a1a1]" />
              <input
                value={q}
                onChange={(e) => setQ(e.target.value)}
                placeholder="Filter actions or details…"
                className="h-8 w-52 rounded-[6px] border border-[#ebebeb] bg-white pl-8 pr-3 text-[12.5px] outline-none focus:border-[#171717]"
              />
            </div>
            {(['all', 'ok', 'err'] as const).map((s) => (
              <button
                key={s}
                onClick={() => setStatusFilter(s)}
                className={`h-8 rounded-[6px] border px-2.5 text-[12px] font-medium uppercase ${
                  statusFilter === s ? 'border-[#171717] bg-[#171717] text-white' : 'border-[#ebebeb] bg-white text-[#666] hover:bg-[#fafafa]'
                }`}
              >
                {s}
              </button>
            ))}
            <Button size="sm" onClick={exportCsv} disabled={filtered.length === 0}><Download className="h-3.5 w-3.5" /> CSV</Button>
            <Button size="sm" onClick={exportJson} disabled={filtered.length === 0}><Download className="h-3.5 w-3.5" /> JSON</Button>
            <Button size="sm" onClick={load}><RefreshCw className="h-3.5 w-3.5" /></Button>
          </div>
        }
      />
      <Panel bodyClass="p-0">
        {filtered.length === 0 ? (
          <EmptyState
            icon={<Search className="h-5 w-5" />}
            title={list.length === 0 ? 'No activity recorded yet' : 'No matching events'}
            desc={list.length === 0 ? 'Actions across Carbon Panel and MCP agents will appear here.' : 'Try clearing your search or status filter.'}
          />
        ) : (
          <table className="w-full text-left text-[12.5px]">
            <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
              <tr><th className="px-4 py-2">Time</th><th className="px-4 py-2">Action</th><th className="px-4 py-2">Detail</th></tr>
            </thead>
            <tbody className="divide-y divide-[#ebebeb]">
              {filtered.map((a, i) => (
                <tr key={i} className="hover:bg-[#fafafa]">
                  <td className="whitespace-nowrap px-4 py-2 font-mono text-[#8f8f8f]">{fmtTime(a.ts)}</td>
                  <td className="whitespace-nowrap px-4 py-2"><Badge tone={a.status === 'ok' ? 'ok' : 'err'}>{a.action}</Badge></td>
                  <td className="px-4 py-2 font-mono text-[#333]">{a.detail}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>
    </div>
  );
}
