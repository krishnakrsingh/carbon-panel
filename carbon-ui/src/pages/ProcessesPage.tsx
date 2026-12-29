import { useEffect, useState } from 'react';
import { RefreshCw, Search, Skull } from 'lucide-react';
import { api, fmtBytes } from '../lib/api';
import { Badge, Button, ConfirmDialog, PageHeader, Panel } from '../components/UI';

export function ProcessesPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [procs, setProcs] = useState<any[]>([]);
  const [total, setTotal] = useState(0);
  const [q, setQ] = useState('');
  const [sort, setSort] = useState<'cpu' | 'mem' | 'pid' | 'name'>('cpu');
  const [confirmKill, setConfirmKill] = useState<{ pid: number; comm: string; sig: string } | null>(null);

  const load = () => {
    api(`/api/processes?q=${encodeURIComponent(q)}&sort=${sort}&limit=120`)
      .then((d) => { setProcs(d.processes || []); setTotal(d.total || 0); })
      .catch(() => {});
  };

  useEffect(() => {
    load();
    const id = setInterval(load, 4000);
    return () => clearInterval(id);
  }, [q, sort]);

  const kill = (pid: number, comm: string, sig: string) => {
    setConfirmKill({ pid, comm, sig });
  };

  return (
    <div>
      <PageHeader
        title="Processes"
        subtitle={`${total} active Linux processes · Auto-refreshes every 4s. Protected system daemons cannot be killed.`}
        actions={
          <div className="flex flex-wrap items-center gap-2">
            <div className="relative">
              <Search className="pointer-events-none absolute top-2 left-2.5 h-3.5 w-3.5 text-[#a1a1a1]" />
              <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Filter process, user, PID…" className="h-8 w-52 rounded-[6px] border border-[#ebebeb] bg-white pl-8 pr-3 text-[12.5px] outline-none focus:border-[#171717]" />
            </div>
            <select value={sort} onChange={(e) => setSort(e.target.value as any)} className="h-8 rounded-[6px] border border-[#ebebeb] bg-white px-2.5 text-[12.5px]">
              <option value="cpu">Sort: CPU</option>
              <option value="mem">Sort: Memory</option>
              <option value="pid">Sort: PID</option>
              <option value="name">Sort: Name</option>
            </select>
            <Button size="sm" onClick={load}><RefreshCw className="h-3.5 w-3.5" /></Button>
          </div>
        }
      />
      <Panel bodyClass="p-0">
        <div className="overflow-x-auto">
          <table className="w-full text-left text-[12.5px]">
            <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
              <tr>
                <th className="px-4 py-2.5">PID</th>
                <th className="px-4 py-2.5">Process</th>
                <th className="px-4 py-2.5">User</th>
                <th className="px-4 py-2.5 text-right">CPU</th>
                <th className="px-4 py-2.5 text-right">RAM</th>
                <th className="px-4 py-2.5">Uptime</th>
                <th className="px-4 py-2.5">Command</th>
                <th className="px-4 py-2.5 text-right">Signal</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-[#ebebeb]">
              {procs.map((p) => (
                <tr key={p.pid} className="hover:bg-[#fafafa]">
                  <td className="px-4 py-2 font-mono text-[#8f8f8f]">{p.pid}</td>
                  <td className="px-4 py-2 font-mono font-medium text-[#171717]">
                    {p.comm} {p.protected && <Badge tone="blue" className="ml-1">core</Badge>}
                  </td>
                  <td className="px-4 py-2 font-mono text-[#666]">{p.user}</td>
                  <td className="px-4 py-2 text-right font-mono tabular-nums">{p.cpu.toFixed(1)}%</td>
                  <td className="px-4 py-2 text-right font-mono tabular-nums">{fmtBytes(p.rss_kb * 1024)}</td>
                  <td className="px-4 py-2 font-mono text-[#8f8f8f]">{p.etime}</td>
                  <td className="max-w-[260px] truncate px-4 py-2 font-mono text-[11.5px] text-[#666]" title={p.args}>{p.args}</td>
                  <td className="px-4 py-2 text-right">
                    {!p.protected ? (
                      <Button size="sm" variant="danger" onClick={() => kill(p.pid, p.comm, 'TERM')}>
                        <Skull className="h-3 w-3" /> Stop
                      </Button>
                    ) : (
                      <span className="font-mono text-[11px] text-[#a1a1a1]">locked</span>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </Panel>
      <ConfirmDialog
        open={!!confirmKill}
        title={confirmKill ? `Send SIG${confirmKill.sig}` : 'Signal process'}
        message={confirmKill ? `Send SIG${confirmKill.sig} to PID ${confirmKill.pid} (${confirmKill.comm})?` : ''}
        confirmLabel="Send Signal"
        onConfirm={async () => {
          if (!confirmKill) return;
          try {
            await api(`/api/processes/${confirmKill.pid}/signal`, { method: 'POST', body: { signal: confirmKill.sig } as any });
            toast(`Sent SIG${confirmKill.sig} to ${confirmKill.comm}`);
            load();
          } catch (e: any) { toast(e.message, 'err'); }
        }}
        onClose={() => setConfirmKill(null)}
      />
    </div>
  );
}
