import React, { useEffect, useRef, useState } from 'react';
import { Copy, Database, Download, Rocket, Trash2, Upload } from 'lucide-react';
import { api, type PageId } from '../lib/api';
import { Badge, Button, PageHeader, Panel } from '../components/UI';

const DB_PRESETS = [
  { id: 'postgres', name: 'PostgreSQL 16', color: '#336791', port: '5432', desc: 'Relational SQL database with JSONB & extensions.' },
  { id: 'mariadb', name: 'MariaDB 11', color: '#003545', port: '3306', desc: 'MySQL-compatible server for WordPress & apps.' },
  { id: 'redis', name: 'Redis 7', color: '#dc2626', port: '6379', desc: 'In-memory cache, sessions & message queue.' },
  { id: 'sqlite-web', name: 'SQLite Web', color: '#0284c7', port: '8089', desc: 'Browser GUI for local SQLite database files.' },
];

const SQL_ENGINES = ['PostgreSQL', 'MariaDB', 'MySQL'];

export function DatabasesPage({
  toast,
  onJump,
}: {
  toast: (msg: string, kind?: 'ok' | 'err') => void;
  onJump: (p: PageId) => void;
}) {
  const [dbs, setDbs] = useState<any[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [names, setNames] = useState<string[]>([]);
  const [newName, setNewName] = useState('');
  const [busy, setBusy] = useState(false);
  const restoreRef = useRef<HTMLInputElement>(null);
  const [restoreTarget, setRestoreTarget] = useState('');

  const load = () => {
    api('/api/databases').then((d) => setDbs(Array.isArray(d) ? d : [])).catch(() => {});
  };
  useEffect(() => { load(); }, []);

  const loadNames = async (id: string) => {
    setSelected(id);
    setNames([]);
    try {
      const res: any = await api(`/api/databases/${id}/names`);
      setNames(Array.isArray(res?.databases) ? res.databases : []);
    } catch (e: any) {
      toast(e.message || 'Failed to list databases', 'err');
    }
  };

  const createDb = async () => {
    if (!selected || !newName.trim()) return;
    setBusy(true);
    try {
      await api(`/api/databases/${selected}/databases`, { method: 'POST', body: { name: newName.trim() } as any });
      toast(`Database ${newName.trim()} created`);
      setNewName('');
      loadNames(selected);
    } catch (e: any) {
      toast(e.message || 'Create failed', 'err');
    } finally {
      setBusy(false);
    }
  };

  const dropDb = async (name: string) => {
    if (!selected) return;
    if (!window.confirm(`Drop database "${name}"? This permanently deletes all its data.`)) return;
    setBusy(true);
    try {
      await api(`/api/databases/${selected}/databases/${encodeURIComponent(name)}`, { method: 'DELETE' });
      toast(`Database ${name} dropped`);
      loadNames(selected);
    } catch (e: any) {
      toast(e.message || 'Drop failed', 'err');
    } finally {
      setBusy(false);
    }
  };

  const dumpDb = async (name: string) => {
    if (!selected) return;
    setBusy(true);
    try {
      const sql = await api(`/api/databases/${selected}/dump`, { method: 'POST', body: { name } as any });
      const blob = new Blob([String(sql)], { type: 'application/sql' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = `${name}.sql`;
      a.click();
      URL.revokeObjectURL(url);
      toast(`Dumped ${name}`);
    } catch (e: any) {
      toast(e.message || 'Dump failed', 'err');
    } finally {
      setBusy(false);
    }
  };

  const restoreFile = async (f: File) => {
    if (!selected || !restoreTarget) return;
    setBusy(true);
    try {
      const text = await f.text();
      const res = await fetch(`/api/databases/${selected}/restore?database=${encodeURIComponent(restoreTarget)}`, {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'X-Carbon-Request': '1', 'Content-Type': 'application/sql' },
        body: text,
      });
      if (!res.ok) {
        const data: any = await res.json().catch(() => ({}));
        throw new Error(data.error || `Restore failed (HTTP ${res.status})`);
      }
      toast(`Restored into ${restoreTarget}`);
    } catch (e: any) {
      toast(e.message || 'Restore failed', 'err');
    } finally {
      setBusy(false);
    }
  };

  const selectedDb = dbs.find((d) => d.id === selected);

  return (
    <div>
      <PageHeader
        title="Databases"
        subtitle="Manage deployed database engines, databases, dumps and restores."
        actions={<Button size="sm" variant="primary" onClick={() => onJump('apps')}><Rocket className="h-3.5 w-3.5" /> Open App Store</Button>}
      />

      {dbs.length > 0 && (
        <Panel title="Active Database Instances" className="mb-5" bodyClass="p-0">
          <table className="w-full text-left text-[13px]">
            <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
              <tr><th className="px-4 py-2">Name</th><th className="px-4 py-2">Engine</th><th className="px-4 py-2">Status</th><th className="px-4 py-2">Connection URI</th><th className="px-4 py-2 text-right">Actions</th></tr>
            </thead>
            <tbody className="divide-y divide-[#ebebeb]">
              {dbs.map((db) => (
                <tr key={db.id} className="hover:bg-[#fafafa]">
                  <td className="px-4 py-2.5 font-mono font-medium">{db.name}</td>
                  <td className="px-4 py-2.5">{db.engine}</td>
                  <td className="px-4 py-2.5"><Badge tone={db.state === 'running' ? 'ok' : 'err'}>{db.state}</Badge></td>
                  <td className="px-4 py-2.5 font-mono text-[12px] text-[#666]">{db.conn_template}</td>
                  <td className="px-4 py-2.5">
                    <div className="flex items-center justify-end gap-1.5">
                      {SQL_ENGINES.includes(db.engine) && db.state === 'running' && (
                        <Button size="sm" onClick={() => (selected === db.id ? setSelected(null) : loadNames(db.id))}>
                          {selected === db.id ? 'Close' : 'Manage'}
                        </Button>
                      )}
                      <Button size="sm" onClick={() => { navigator.clipboard.writeText(db.conn_template); toast('Copied URI template'); }}>
                        <Copy className="h-3 w-3" />
                      </Button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </Panel>
      )}

      {selected && selectedDb && (
        <Panel title={`Databases on ${selectedDb.name} (${selectedDb.engine})`} className="mb-5" subtitle="Runs inside the container with its own CLI — panel never sees DB credentials.">
          <div className="mb-3 flex flex-wrap items-center gap-2">
            <input
              value={newName}
              onChange={(e) => setNewName(e.target.value)}
              placeholder="new_database_name"
              className="w-56 rounded-[6px] border border-[#ebebeb] px-2.5 py-1.5 font-mono text-[13px] outline-none focus:border-[#171717]"
              onKeyDown={(e) => e.key === 'Enter' && createDb()}
            />
            <Button size="sm" variant="primary" disabled={busy || !newName.trim()} onClick={createDb}>Create database</Button>
            <Button size="sm" disabled={busy} onClick={() => loadNames(selected)}>Refresh</Button>
          </div>
          {names.length === 0 ? (
            <p className="text-[13px] text-[#8f8f8f]">No databases listed (or still loading).</p>
          ) : (
            <div className="divide-y divide-[#ebebeb]">
              {names.map((n) => (
                <div key={n} className="flex items-center gap-2 py-2">
                  <span className="flex-1 font-mono text-[13px] font-medium">{n}</span>
                  <Button size="sm" disabled={busy} onClick={() => dumpDb(n)}><Download className="h-3 w-3" /> Dump SQL</Button>
                  <Button size="sm" disabled={busy} onClick={() => { setRestoreTarget(n); restoreRef.current?.click(); }}><Upload className="h-3 w-3" /> Restore…</Button>
                  <Button size="sm" disabled={busy} onClick={() => dropDb(n)}><Trash2 className="h-3 w-3" /> Drop</Button>
                </div>
              ))}
            </div>
          )}
          <input
            ref={restoreRef}
            type="file"
            accept=".sql"
            className="hidden"
            onChange={(e) => {
              const f = e.target.files?.[0];
              if (f) restoreFile(f);
              e.target.value = '';
            }}
          />
          <p className="mt-3 text-[11.5px] text-[#8f8f8f]">Restore replaces/appends SQL into the target database as-is — take a dump first. Reserved system databases cannot be dropped.</p>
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
