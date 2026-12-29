import { useEffect, useRef, useState } from 'react';
import { RefreshCw } from 'lucide-react';
import { errMsg } from '../lib/api';
import { hostApi, type JournalEntry } from '../features/host/api';
import { Badge, Button, PageHeader, Panel } from '../components/UI';

export function SystemLogsPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [units, setUnits] = useState<string[]>([]);
  const [unit, setUnit] = useState('');
  const [prio, setPrio] = useState('');
  const [q, setQ] = useState('');
  const [entries, setEntries] = useState<JournalEntry[]>([]);
  const [live, setLive] = useState(false);
  const [liveText, setLiveText] = useState('');
  const wsRef = useRef<WebSocket | null>(null);

  useEffect(() => {
    hostApi.listJournalUnits().then((u) => setUnits(Array.isArray(u) ? u : [])).catch(() => {});
  }, []);

  const load = () => {
    const params = new URLSearchParams({ lines: '200' });
    if (unit) params.set('unit', unit);
    if (prio) params.set('priority', prio);
    if (q) params.set('q', q);
    hostApi.getJournal(params).then((d) => setEntries(d.entries || [])).catch((e: unknown) => toast(errMsg(e), 'err'));
  };

  useEffect(() => { if (!live) load(); }, [unit, prio, live]);

  useEffect(() => {
    if (!live) { wsRef.current?.close(); return; }
    setLiveText('');
    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
    const ws = new WebSocket(`${proto}//${location.host}/api/logs/journal/ws?unit=${encodeURIComponent(unit)}`);
    wsRef.current = ws;
    ws.onmessage = (ev) => setLiveText((prev) => (prev + ev.data).slice(-60000));
    return () => ws.close();
  }, [live, unit]);

  const prioTone = (p: number) => p <= 3 ? 'err' : p === 4 ? 'warn' : 'neutral';

  return (
    <div>
      <PageHeader
        title="System Logs"
        subtitle="Real-time systemd journald viewer with unit filtering, severity levels, and live streaming."
        actions={
          <div className="flex flex-wrap items-center gap-2">
            <select value={unit} onChange={(e) => setUnit(e.target.value)} className="h-8 max-w-[200px] rounded-[6px] border border-[#ebebeb] bg-white px-2.5 text-[12.5px]">
              <option value="">All units</option>
              {units.map((u) => <option key={u} value={u}>{u}</option>)}
            </select>
            {!live && (
              <>
                <select value={prio} onChange={(e) => setPrio(e.target.value)} className="h-8 rounded-[6px] border border-[#ebebeb] bg-white px-2.5 text-[12.5px]">
                  <option value="">All levels</option>
                  <option value="3">Error &amp; higher</option>
                  <option value="4">Warning &amp; higher</option>
                  <option value="6">Info &amp; higher</option>
                </select>
                <input value={q} onChange={(e) => setQ(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && load()} placeholder="Search message…" className="h-8 w-44 rounded-[6px] border border-[#ebebeb] bg-white px-3 text-[12.5px]" />
                <Button size="sm" onClick={load}><RefreshCw className="h-3.5 w-3.5" /></Button>
              </>
            )}
            <Button size="sm" variant={live ? 'primary' : 'secondary'} onClick={() => setLive(!live)}>
              {live ? 'Stop Live Tail' : 'Live Tail'}
            </Button>
          </div>
        }
      />

      {live ? (
        <pre className="h-[calc(100vh-220px)] overflow-auto rounded-[10px] border border-[#ebebeb] bg-[#171717] p-4 font-mono text-[11.5px] leading-relaxed text-[#ededed] whitespace-pre-wrap">
          {liveText || 'Streaming journalctl -f…'}
        </pre>
      ) : (
        <Panel bodyClass="p-0">
          <div className="max-h-[calc(100vh-220px)] overflow-auto">
            <table className="w-full text-left text-[12px]">
              <thead className="sticky top-0 border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
                <tr><th className="px-4 py-2">Time</th><th className="px-4 py-2">Unit</th><th className="px-4 py-2">Lvl</th><th className="px-4 py-2">Message</th></tr>
              </thead>
              <tbody className="divide-y divide-[#ebebeb]">
                {entries.map((e, i) => (
                  <tr key={i} className="hover:bg-[#fafafa]">
                    <td className="whitespace-nowrap px-4 py-1.5 font-mono text-[#8f8f8f]">{e.ts_ms ? new Date(e.ts_ms).toLocaleTimeString() : '—'}</td>
                    <td className="whitespace-nowrap px-4 py-1.5 font-mono font-medium text-[#171717]">{e.unit}</td>
                    <td className="px-4 py-1.5"><Badge tone={prioTone(e.priority)}>{e.priority}</Badge></td>
                    <td className="px-4 py-1.5 font-mono text-[#333] break-all">{e.message}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </Panel>
      )}
    </div>
  );
}
