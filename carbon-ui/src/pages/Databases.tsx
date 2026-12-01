import React, { useEffect, useState } from 'react';
import { Copy, Database, Rocket } from 'lucide-react';
import { api, type PageId } from '../lib/api';
import { Badge, Button, PageHeader, Panel } from '../components/UI';

const DB_PRESETS = [
  { id: 'postgres', name: 'PostgreSQL 16', color: '#336791', port: '5432', desc: 'Relational SQL database with JSONB & extensions.' },
  { id: 'mariadb', name: 'MariaDB 11', color: '#003545', port: '3306', desc: 'MySQL-compatible server for WordPress & apps.' },
  { id: 'redis', name: 'Redis 7', color: '#dc2626', port: '6379', desc: 'In-memory cache, sessions & message queue.' },
  { id: 'sqlite-web', name: 'SQLite Web', color: '#0284c7', port: '8089', desc: 'Browser GUI for local SQLite database files.' },
];

export function DatabasesPage({
  toast,
  onJump,
}: {
  toast: (msg: string, kind?: 'ok' | 'err') => void;
  onJump: (p: PageId) => void;
}) {
  const [dbs, setDbs] = useState<any[]>([]);
  useEffect(() => {
    api('/api/databases').then((d) => setDbs(Array.isArray(d) ? d : [])).catch(() => {});
  }, []);

  return (
    <div>
      <PageHeader
        title="Databases"
        subtitle="Manage deployed database engines and inspect connection URIs."
        actions={<Button size="sm" variant="primary" onClick={() => onJump('apps')}><Rocket className="h-3.5 w-3.5" /> Open App Store</Button>}
      />

      {dbs.length > 0 && (
        <Panel title="Active Database Instances" className="mb-5" bodyClass="p-0">
          <table className="w-full text-left text-[13px]">
            <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
              <tr><th className="px-4 py-2">Name</th><th className="px-4 py-2">Engine</th><th className="px-4 py-2">Status</th><th className="px-4 py-2">Connection URI</th><th className="px-4 py-2 text-right">Copy</th></tr>
            </thead>
            <tbody className="divide-y divide-[#ebebeb]">
              {dbs.map((db) => (
                <tr key={db.id} className="hover:bg-[#fafafa]">
                  <td className="px-4 py-2.5 font-mono font-medium">{db.name}</td>
                  <td className="px-4 py-2.5">{db.engine}</td>
                  <td className="px-4 py-2.5"><Badge tone={db.state === 'running' ? 'ok' : 'err'}>{db.state}</Badge></td>
                  <td className="px-4 py-2.5 font-mono text-[12px] text-[#666]">{db.conn_template}</td>
                  <td className="px-4 py-2.5 text-right">
                    <Button size="sm" onClick={() => { navigator.clipboard.writeText(db.conn_template); toast('Copied URI template'); }}>
                      <Copy className="h-3 w-3" />
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </Panel>
      )}

      <Panel title="One-Click Database Engines" subtitle="Deploy isolated database containers bound to localhost by default.">
        <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2 lg:grid-cols-4">
          {DB_PRESETS.map((p) => (
            <div key={p.id} className="flex flex-col justify-between rounded-[10px] border border-[#ebebeb] bg-[#fafafa] p-4">
              <div>
                <div className="mb-2.5 flex items-center gap-2.5">
                  <div className="flex h-8 w-8 items-center justify-center rounded-[7px] text-white" style={{ backgroundColor: p.color }}>
                    <Database className="h-4 w-4" />
                  </div>
                  <div>
                    <div className="text-[13.5px] font-semibold text-[#171717]">{p.name}</div>
                    <div className="font-mono text-[11px] text-[#8f8f8f]">:{p.port}</div>
                  </div>
                </div>
                <p className="text-[12px] text-[#555]">{p.desc}</p>
              </div>
              <Button size="sm" className="mt-4 w-full" onClick={() => onJump('apps')}>Configure in App Store</Button>
            </div>
          ))}
        </div>
      </Panel>
    </div>
  );
}
