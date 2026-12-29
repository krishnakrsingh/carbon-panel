import { useEffect, useState } from 'react';
import { RefreshCw } from 'lucide-react';
import { errMsg } from '../lib/api';
import { hostApi, type ServiceItem } from '../features/host/api';
import { Badge, Button, PageHeader, Panel } from '../components/UI';

export function ServicesPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [list, setList] = useState<ServiceItem[]>([]);
  const load = () => hostApi.listServices().then((d) => setList(Array.isArray(d) ? d : [])).catch(() => {});
  useEffect(() => { load(); }, []);

  const act = async (name: string, action: string) => {
    try { await hostApi.serviceAction(name, action); toast(`${name}: ${action}`); load(); } catch (e: unknown) { toast(errMsg(e), 'err'); }
  };

  return (
    <div>
      <PageHeader title="Services" subtitle="Start, stop, and restart core systemd units." actions={<Button size="sm" onClick={load}><RefreshCw className="h-3.5 w-3.5" /> Refresh</Button>} />
      <Panel bodyClass="p-0">
        <table className="w-full text-left text-[13px]">
          <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
            <tr><th className="px-4 py-2.5">Service</th><th className="px-4 py-2.5">State</th><th className="px-4 py-2.5">Boot</th><th className="px-4 py-2.5 text-right">Actions</th></tr>
          </thead>
          <tbody className="divide-y divide-[#ebebeb]">
            {list.map((s) => (
              <tr key={s.name} className="hover:bg-[#fafafa]">
                <td className="px-4 py-2.5 font-mono font-medium">{s.name}</td>
                <td className="px-4 py-2.5"><Badge tone={s.active === 'active' ? 'ok' : 'err'}>{s.active}</Badge></td>
                <td className="px-4 py-2.5 font-mono text-[12px] text-[#666]">{s.enabled}</td>
                <td className="px-4 py-2.5 text-right">
                  <div className="inline-flex gap-1.5">
                    <Button size="sm" onClick={() => act(s.name, 'start')}>Start</Button>
                    <Button size="sm" onClick={() => act(s.name, 'stop')}>Stop</Button>
                    <Button size="sm" variant="primary" onClick={() => act(s.name, 'restart')}>Restart</Button>
                  </div>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </Panel>
    </div>
  );
}
