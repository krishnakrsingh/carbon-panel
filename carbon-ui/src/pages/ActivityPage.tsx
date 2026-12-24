import React, { useEffect, useState } from 'react';
import { RefreshCw } from 'lucide-react';
import { api, fmtTime } from '../lib/api';
import { Badge, Button, PageHeader, Panel } from '../components/UI';

export function ActivityPage() {
  const [list, setList] = useState<any[]>([]);
  const load = () => api('/api/activity').then((d) => setList(Array.isArray(d) ? d : [])).catch(() => {});
  useEffect(() => { load(); }, []);

  return (
    <div>
      <PageHeader title="Activity" subtitle="Audit trail of recent actions performed in Carbon Panel." actions={<Button size="sm" onClick={load}><RefreshCw className="h-3.5 w-3.5" /></Button>} />
      <Panel bodyClass="p-0">
        {list.length === 0 ? <div className="p-8 text-center text-[13px] text-[#8f8f8f]">No activity recorded yet.</div> : (
          <table className="w-full text-left text-[12.5px]">
            <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
              <tr><th className="px-4 py-2">Time</th><th className="px-4 py-2">Area</th><th className="px-4 py-2">Detail</th></tr>
            </thead>
            <tbody className="divide-y divide-[#ebebeb]">
              {list.map((a, i) => (
                <tr key={i}>
                  <td className="px-4 py-2 font-mono text-[#8f8f8f]">{fmtTime(a.ts)}</td>
                  <td className="px-4 py-2"><Badge tone={a.status === 'ok' ? 'ok' : 'err'}>{a.action}</Badge></td>
                  <td className="px-4 py-2 font-mono">{a.detail}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>
    </div>
  );
}

// ---- SETTINGS ----
