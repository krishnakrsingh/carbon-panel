import React, { useEffect, useRef, useState } from 'react';
import {
  Activity,
  Copy,
  Database,
  Download,
  KeyRound,
  Play,
  Rocket,
  ShieldAlert,
  Sliders,
  Trash2,
  Upload,
  Users,
} from 'lucide-react';
import {api, fmtBytes, type PageId, errMsg } from '../lib/api';
import { Badge, Button, ConfirmDialog, Modal, PageHeader, Panel } from '../components/UI';
import { AppLogo } from '../components/AppLogo';

const DB_GROUPS = [
  {
    title: 'Relational SQL',
    items: [
      { id: 'postgres', name: 'PostgreSQL 16', color: '#336791', port: '5432' },
      { id: 'postgres-17', name: 'PostgreSQL 17', color: '#254b6e', port: '5433' },
      { id: 'mariadb', name: 'MariaDB 11', color: '#003545', port: '3306' },
      { id: 'mysql', name: 'MySQL 8.4 LTS', color: '#00758f', port: '3307' },
      { id: 'sqlite-web', name: 'SQLite Web', color: '#0284c7', port: '8089' },
    ],
  },
  {
    title: 'Cache / KV & Document',
    items: [
      { id: 'redis', name: 'Redis 7', color: '#dc2626', port: '6379' },
      { id: 'valkey', name: 'Valkey 8', color: '#7c3aed', port: '6380' },
      { id: 'mongodb', name: 'MongoDB 7', color: '#15803d', port: '27017' },
      { id: 'couchdb', name: 'CouchDB 3', color: '#b91c1c', port: '5984' },
    ],
  },
  {
    title: 'Search, Analytics, Vector, Time-Series & Graph',
    items: [
      { id: 'meilisearch', name: 'Meilisearch', color: '#ec4899', port: '7700' },
      { id: 'clickhouse', name: 'ClickHouse', color: '#ca8a04', port: '8123' },
      { id: 'timescaledb', name: 'TimescaleDB', color: '#d97706', port: '5434' },
      { id: 'pgvector', name: 'pgvector', color: '#4f46e5', port: '5435' },
      { id: 'qdrant', name: 'Qdrant', color: '#be123c', port: '6333' },
      { id: 'influxdb', name: 'InfluxDB 2', color: '#7e22ce', port: '8086' },
      { id: 'neo4j', name: 'Neo4j 5', color: '#0369a1', port: '7474' },
    ],
  },
];

type DbTab = 'dbs' | 'users' | 'stats' | 'processes' | 'slow' | 'query' | 'tuning';

export function DatabasesPage({
  toast,
  onJump,
}: {
  toast: (msg: string, kind?: 'ok' | 'err') => void;
  onJump: (p: PageId) => void;
}) {
  const [dbs, setDbs] = useState<any[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [tab, setTab] = useState<DbTab>('dbs');
  const [names, setNames] = useState<string[]>([]);
  const [users, setUsers] = useState<any[]>([]);
  const [stats, setStats] = useState<any>(null);
  const [procs, setProcs] = useState<any[]>([]);
  const [slowLog, setSlowLog] = useState<string[]>([]);
  const [adminRec, setAdminRec] = useState<any>(null);
  const [connDb, setConnDb] = useState<any>(null);
  const [confirmState, setConfirmState] = useState<{ title: string; message: string; onConfirm: () => Promise<void> } | null>(null);
  const [tuning, setTuning] = useState<any[]>([]);
  const [newName, setNewName] = useState('');
  const [newUser, setNewUser] = useState({ username: '', database: '', privilege: 'readwrite', host: '%' });
  const [shownPassword, setShownPassword] = useState<{ user: string; pw: string } | null>(null);
  const [sql, setSql] = useState('SELECT 1;');
  const [allowWrite, setAllowWrite] = useState(false);
  const [queryOut, setQueryOut] = useState('');
  const [busy, setBusy] = useState(false);
  const restoreRef = useRef<HTMLInputElement>(null);
  const [restoreTarget, setRestoreTarget] = useState('');

  const load = () => {
    api('/api/databases').then((d) => setDbs(Array.isArray(d) ? d : [])).catch(() => {});
  };
  useEffect(() => { load(); }, []);

  const loadNames = async (id: string) => {
    setSelected(id);
    setTab('dbs');
    setNames([]);
    setShownPassword(null);
    setQueryOut('');
    try {
      const res: any = await api(`/api/databases/${id}/names`);
      setNames(Array.isArray(res?.databases) ? res.databases : []);
    } catch { /* non-SQL engine */ }
  };

  const loadUsers = async (id: string) => {
    try {
      const r: any = await api(`/api/databases/${id}/users`);
      setUsers(Array.isArray(r?.users) ? r.users : []);
    } catch (e: unknown) { toast(errMsg(e), 'err'); }
  };

  const loadStats = async (id: string) => {
    try {
      const r: any = await api(`/api/databases/${id}/stats`);
      setStats(r?.stats || null);
    } catch (e: unknown) { toast(errMsg(e), 'err'); }
  };

  const loadProcs = async (id: string) => {
    try {
      const r: any = await api(`/api/databases/${id}/processes`);
      setProcs(Array.isArray(r?.processes) ? r.processes : []);
    } catch (e: unknown) { toast(errMsg(e), 'err'); }
  };

  const loadTuning = async (id: string) => {
    try {
      const r: any = await api(`/api/databases/${id}/tuning`);
      setTuning(Array.isArray(r?.recommendations) ? r.recommendations : []);
    } catch (e: unknown) { toast(errMsg(e), 'err'); }
  };

  const loadSlowLog = async (id: string) => {
    try {
      const r: any = await api(`/api/databases/${id}/slow-log`);
      const lines = Array.isArray(r?.lines) ? r.lines : (r?.log ? String(r.log).split('\n') : []);
      setSlowLog(lines);
    } catch (e: unknown) { toast(errMsg(e), 'err'); }
  };

  const openAdminUi = async (id: string) => {
    try {
      const r: any = await api(`/api/databases/${id}/admin-ui`);
      setAdminRec(r);
    } catch (e: unknown) { toast(errMsg(e), 'err'); }
  };

  const switchTab = (next: DbTab) => {
    setTab(next);
    if (!selected) return;
    if (next === 'users') loadUsers(selected);
    if (next === 'stats') loadStats(selected);
    if (next === 'processes') loadProcs(selected);
    if (next === 'slow') loadSlowLog(selected);
    if (next === 'tuning') loadTuning(selected);
  };

  const createDb = async () => {
    if (!selected || !newName.trim()) return;
    setBusy(true);
    try {
      await api(`/api/databases/${selected}/databases`, { method: 'POST', body: { name: newName.trim() } as any });
      toast(`Database ${newName.trim()} created`);
      setNewName('');
      loadNames(selected);
    } catch (e: unknown) { toast(errMsg(e), 'err'); } finally { setBusy(false); }
  };

  const dropDb = (name: string) => {
    if (!selected) return;
    setConfirmState({
      title: 'Drop database',
      message: `Drop database "${name}" permanently? This cannot be undone.`,
      onConfirm: async () => {
        setBusy(true);
        try {
          await api(`/api/databases/${selected}/databases/${encodeURIComponent(name)}`, { method: 'DELETE' });
          toast(`Dropped ${name}`);
          loadNames(selected);
        } catch (e: unknown) { toast(errMsg(e), 'err'); } finally { setBusy(false); }
      },
    });
  };

  const dumpDb = async (name: string, gz: boolean) => {
    if (!selected) return;
    setBusy(true);
    try {
      const res = await fetch(`/api/databases/${selected}/dump${gz ? '?compress=gz' : ''}`, {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'X-Carbon-Request': '1', 'Content-Type': 'application/json' },
        body: JSON.stringify({ name }),
      });
      if (!res.ok) throw new Error(`Dump failed (HTTP ${res.status})`);
      const blob = await res.blob();
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = `${name}.${gz ? 'sql.gz' : 'sql'}`;
      a.click();
      URL.revokeObjectURL(url);
      toast(`Dumped ${name}.${gz ? 'sql.gz' : 'sql'}`);
    } catch (e: unknown) { toast(errMsg(e), 'err'); } finally { setBusy(false); }
  };

  const restoreFile = async (f: File) => {
    if (!selected || !restoreTarget) return;
    setBusy(true);
    try {
      const buf = await f.arrayBuffer();
      const res = await fetch(`/api/databases/${selected}/restore?database=${encodeURIComponent(restoreTarget)}`, {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'X-Carbon-Request': '1', 'Content-Type': 'application/octet-stream' },
        body: buf,
      });
      if (!res.ok) {
        const d: any = await res.json().catch(() => ({}));
        throw new Error(d.error || `Restore failed (HTTP ${res.status})`);
      }
      toast(`Restored into ${restoreTarget}`);
    } catch (e: unknown) { toast(errMsg(e), 'err'); } finally { setBusy(false); }
  };

  const createUser = async () => {
    if (!selected || !newUser.username.trim()) return;
    setBusy(true);
    try {
      const r: any = await api(`/api/databases/${selected}/users`, { method: 'POST', body: newUser as any });
      setShownPassword({ user: r.username, pw: r.password });
      setNewUser({ username: '', database: '', privilege: 'readwrite', host: '%' });
      toast(`User ${r.username} created`);
      loadUsers(selected);
    } catch (e: unknown) { toast(errMsg(e), 'err'); } finally { setBusy(false); }
  };

  const rotatePw = async (username: string, host?: string) => {
    if (!selected) return;
    setBusy(true);
    try {
      const r: any = await api(`/api/databases/${selected}/users/${encodeURIComponent(username)}/password`, {
        method: 'POST',
        body: { host: host || '%' } as any,
      });
      setShownPassword({ user: username, pw: r.password });
      toast(`Rotated password for ${username}`);
    } catch (e: unknown) { toast(errMsg(e), 'err'); } finally { setBusy(false); }
  };

  const dropUser = (username: string, host?: string) => {
    if (!selected) return;
    setConfirmState({
      title: 'Drop database user',
      message: `Drop DB user "${username}" permanently?`,
      onConfirm: async () => {
        try {
          await api(`/api/databases/${selected}/users/${encodeURIComponent(username)}?host=${encodeURIComponent(host || '%')}`, { method: 'DELETE' });
          toast(`Dropped user ${username}`);
          loadUsers(selected);
        } catch (e: unknown) { toast(errMsg(e), 'err'); }
      },
    });
  };

  const [sqlHistory, setSqlHistory] = useState<string[]>(() => {
    try { return JSON.parse(localStorage.getItem('carbon-sql-history') || '[]'); } catch { return []; }
  });

  const runQuery = async () => {
    if (!selected || !sql.trim()) return;
    setBusy(true);
    try {
      const r: any = await api(`/api/databases/${selected}/query`, {
        method: 'POST',
        body: { sql, allow_write: allowWrite } as any,
      });
      setQueryOut(r.output || '(no output)');
      setSqlHistory((prev) => {
        const next = [sql.trim(), ...prev.filter((q) => q !== sql.trim())].slice(0, 20);
        try { localStorage.setItem('carbon-sql-history', JSON.stringify(next)); } catch {}
        return next;
      });
    } catch (e: unknown) { setQueryOut(`ERROR: ${errMsg(e)}`); } finally { setBusy(false); }
  };

  const selectedDb = dbs.find((d) => d.id === selected);

  return (
    <div>
      <PageHeader
        title="Databases"
        subtitle="16+ engines, user/grant CRUD, password rotation, .sql/.sql.gz dumps, query runner, tuning & Admin UIs."
        actions={<Button size="sm" variant="primary" onClick={() => onJump('apps')}><Rocket className="h-3.5 w-3.5" /> Open App Store</Button>}
      />

      {dbs.length > 0 && (
        <Panel title="Active Database Instances" className="mb-5" bodyClass="p-0">
          <table className="w-full text-left text-[13px]">
            <thead className="border-b border-[#ebebeb] bg-[#fafafa] font-mono text-[10.5px] uppercase text-[#8f8f8f]">
              <tr><th className="px-4 py-2">Name</th><th className="px-4 py-2">Engine</th><th className="px-4 py-2">Status</th><th className="px-4 py-2">Exposure</th><th className="px-4 py-2">Connection URI</th><th className="px-4 py-2 text-right">Actions</th></tr>
            </thead>
            <tbody className="divide-y divide-[#ebebeb]">
              {dbs.map((db) => (
                <tr key={db.id} className="hover:bg-[#fafafa]">
                  <td className="px-4 py-2.5 font-mono font-medium">{db.name}</td>
                  <td className="px-4 py-2.5">{db.engine}</td>
                  <td className="px-4 py-2.5"><Badge tone={db.state === 'running' ? 'ok' : 'err'}>{db.state}</Badge></td>
                  <td className="px-4 py-2.5">
                    {db.exposed_publicly ? (
                      <Badge tone="warn"><ShieldAlert className="h-3 w-3" /> 0.0.0.0</Badge>
                    ) : (
                      <Badge tone="ok">local</Badge>
                    )}
                  </td>
                  <td className="px-4 py-2.5 font-mono text-[12px] text-[#666]">{db.conn_template}</td>
                  <td className="px-4 py-2.5">
                    <div className="flex items-center justify-end gap-1.5">
                      {db.state === 'running' && (
                        <Button size="sm" onClick={() => openAdminUi(db.id)}>Admin UI</Button>
                      )}
                      {db.state === 'running' && (db.supports_sql || db.supports_users || db.supports_stats) && (
                        <Button size="sm" onClick={() => (selected === db.id ? setSelected(null) : loadNames(db.id))}>
                          {selected === db.id ? 'Close' : 'Manage'}
                        </Button>
                      )}
                      <Button size="sm" onClick={() => setConnDb(db)} title="Connection strings">
                        <Copy className="h-3 w-3" />
                      </Button>
                      <Button
                        size="sm"
                        title="Remote access safety"
                        onClick={() => setConfirmState({
                          title: 'Remote database access warning',
                          message: `${db.name} binds to 127.0.0.1 by default for security. Exposing it directly to the public internet risks brute-force attacks. Use SSH tunneling, Tailscale/WireGuard, or restrict access via Firewall CIDR rules instead.`,
                          onConfirm: async () => { toast('Kept loopback-only (recommended)'); },
                        })}
                      >
                        <ShieldAlert className="h-3 w-3" />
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
        <Panel title={`${selectedDb.name} (${selectedDb.engine})`} className="mb-5" subtitle="Secrets travel inside container stdin/env — never exposed in host process args.">
          <div className="mb-4 flex flex-wrap gap-1.5 border-b border-[#ebebeb] pb-3">
            {([
              ['dbs', 'Databases & Dumps', Database],
              ['users', 'Users & Grants', Users],
              ['stats', 'Stats & Tables', Activity],
              ['processes', 'Active Queries', ShieldAlert],
              ['slow', 'Slow Log', Activity],
              ['query', 'SQL Console', Play],
              ['tuning', 'RAM Tuning', Sliders],
            ] as [DbTab, string, any][]).map(([id, label, Icon]) => (
              <button
                key={id}
                onClick={() => switchTab(id)}
                className={`inline-flex items-center gap-1.5 rounded-[6px] border px-2.5 py-1 text-[12px] font-medium ${tab === id ? 'border-[#171717] bg-[#171717] text-white' : 'border-[#ebebeb] bg-white text-[#4d4d4d] hover:bg-[#fafafa]'}`}
              >
                <Icon className="h-3.5 w-3.5" /> {label}
              </button>
            ))}
          </div>

          {shownPassword && (
            <div className="mb-4 rounded-[8px] border border-[#bbf7d0] bg-[#f0fdf4] p-3 text-[12.5px]">
              <div className="font-medium text-[#166534]">Generated password for <code>{shownPassword.user}</code> (shown once):</div>
              <div className="mt-1 flex items-center gap-2">
                <code className="rounded bg-white px-2 py-1 font-mono text-[12.5px]">{shownPassword.pw}</code>
                <Button size="sm" onClick={() => { navigator.clipboard.writeText(shownPassword.pw); toast('Copied password'); }}>Copy</Button>
                <Button size="sm" onClick={() => setShownPassword(null)}>Dismiss</Button>
              </div>
            </div>
          )}

          {tab === 'dbs' && (
            <div>
              <div className="mb-3 flex flex-wrap gap-2">
                <input value={newName} onChange={(e) => setNewName(e.target.value)} placeholder="new_database_name" className="w-56 rounded-[6px] border border-[#ebebeb] px-2.5 py-1.5 font-mono text-[13px]" onKeyDown={(e) => e.key === 'Enter' && createDb()} />
                <Button size="sm" variant="primary" disabled={busy || !newName.trim()} onClick={createDb}>Create DB</Button>
                <Button size="sm" onClick={() => loadNames(selected)}>Refresh</Button>
              </div>
              <div className="divide-y divide-[#ebebeb]">
                {names.map((n) => (
                  <div key={n} className="flex flex-wrap items-center gap-2 py-2">
                    <span className="flex-1 font-mono text-[13px] font-medium">{n}</span>
                    <Button size="sm" disabled={busy} onClick={() => dumpDb(n, false)}><Download className="h-3 w-3" /> .sql</Button>
                    <Button size="sm" disabled={busy} onClick={() => dumpDb(n, true)}><Download className="h-3 w-3" /> .sql.gz</Button>
                    <Button size="sm" disabled={busy} onClick={() => { setRestoreTarget(n); restoreRef.current?.click(); }}><Upload className="h-3 w-3" /> Restore</Button>
                    <Button size="sm" variant="danger" disabled={busy} onClick={() => dropDb(n)}><Trash2 className="h-3 w-3" /></Button>
                  </div>
                ))}
              </div>
              <input ref={restoreRef} type="file" accept=".sql,.sql.gz,.gz" className="hidden" onChange={(e) => {
                const f = e.target.files?.[0];
                if (f && restoreTarget) {
                  setConfirmState({
                    title: `Restore into "${restoreTarget}"`,
                    message: `Upload "${f.name}" (${fmtBytes(f.size)}) and execute it against "${restoreTarget}"? Existing tables/rows may be overwritten.`,
                    onConfirm: async () => { await restoreFile(f); },
                  });
                }
                e.target.value = '';
              }} />
            </div>
          )}

          {tab === 'users' && (
            <div>
              <div className="mb-3 flex flex-wrap gap-2">
                <input value={newUser.username} onChange={(e) => setNewUser({ ...newUser, username: e.target.value })} placeholder="username" className="w-40 rounded-[6px] border border-[#ebebeb] px-2.5 py-1.5 font-mono text-[12.5px]" />
                <input value={newUser.database} onChange={(e) => setNewUser({ ...newUser, database: e.target.value })} placeholder="database (opt)" className="w-40 rounded-[6px] border border-[#ebebeb] px-2.5 py-1.5 font-mono text-[12.5px]" />
                <select value={newUser.privilege} onChange={(e) => setNewUser({ ...newUser, privilege: e.target.value })} className="rounded-[6px] border border-[#ebebeb] px-2 py-1.5 text-[12.5px]">
                  <option value="read">read</option>
                  <option value="readwrite">readwrite</option>
                  <option value="admin">admin</option>
                </select>
                <Button size="sm" variant="primary" disabled={busy} onClick={createUser}>Create User (auto password)</Button>
              </div>
              <div className="divide-y divide-[#ebebeb]">
                {users.map((u, i) => (
                  <div key={`${u.name}-${i}`} className="flex items-center gap-2 py-2 text-[13px]">
                    <span className="flex-1 font-mono font-medium">{u.name} <span className="text-[#8f8f8f]">@{u.host || '*'}</span></span>
                    <Button size="sm" onClick={() => rotatePw(u.name, u.host)}><KeyRound className="h-3 w-3" /> Rotate PW</Button>
                    <Button size="sm" variant="danger" onClick={() => dropUser(u.name, u.host)}><Trash2 className="h-3 w-3" /></Button>
                  </div>
                ))}
              </div>
            </div>
          )}

          {tab === 'stats' && (
            <div className="text-[13px]">
              {stats?.size_bytes != null && <div className="mb-3 font-mono text-[12.5px]">Total Size: <strong>{fmtBytes(Number(stats.size_bytes))}</strong></div>}
              {Array.isArray(stats?.tables) && stats.tables.length > 0 ? (
                <table className="w-full text-left text-[12.5px]">
                  <thead className="border-b border-[#ebebeb] font-mono text-[10.5px] uppercase text-[#8f8f8f]"><tr><th className="py-1.5">Table</th><th className="py-1.5 text-right">Rows</th><th className="py-1.5 text-right">Size</th></tr></thead>
                  <tbody className="divide-y divide-[#ebebeb]">
                    {stats.tables.map((t: any, i: number) => (
                      <tr key={i}><td className="py-1.5 font-mono">{t.schema ? `${t.schema}.` : ''}{t.name}</td><td className="py-1.5 text-right font-mono">{t.rows}</td><td className="py-1.5 text-right font-mono">{fmtBytes(Number(t.size_bytes || 0))}</td></tr>
                    ))}
                  </tbody>
                </table>
              ) : (
                <pre className="max-h-72 overflow-auto rounded bg-[#fafafa] p-3 font-mono text-[11.5px]">{JSON.stringify(stats, null, 2)}</pre>
              )}
            </div>
          )}

          {tab === 'processes' && (
            <div className="space-y-2">
              <Button size="sm" onClick={() => loadProcs(selected)}>Refresh Queries</Button>
              {procs.length === 0 ? <p className="text-[13px] text-[#8f8f8f]">No active queries.</p> : (
                <div className="divide-y divide-[#ebebeb]">
                  {procs.map((p: any, i: number) => (
                    <div key={i} className="flex items-start gap-2 py-2 text-[12px]">
                      <div className="flex-1 font-mono"><strong>#{p.pid}</strong> {p.user} · {p.state}<div className="mt-0.5 text-[#666]">{p.query}</div></div>
                      <Button size="sm" variant="danger" onClick={() => setConfirmState({
                        title: 'Kill active query',
                        message: `Kill query/connection #${p.pid}?`,
                        onConfirm: async () => {
                          try { await api(`/api/databases/${selected}/processes/${p.pid}/kill`, { method: 'POST' }); toast(`Killed #${p.pid}`); loadProcs(selected); } catch (e: unknown) { toast(errMsg(e), 'err'); }
                        },
                      })}>Kill</Button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}

          {tab === 'query' && (
            <div className="space-y-2.5">
              {stats.length > 0 && (
                <div className="flex flex-wrap items-center gap-1.5">
                  <span className="text-[11px] font-medium text-[#8f8f8f]">Tables:</span>
                  {stats.slice(0, 12).map((t: any, i: number) => {
                    const name = t.table || t.name || '';
                    if (!name) return null;
                    return (
                      <button
                        key={i}
                        type="button"
                        onClick={() => setSql(`SELECT * FROM ${name} LIMIT 50;`)}
                        className="rounded border border-[#ebebeb] bg-[#fafafa] px-2 py-0.5 font-mono text-[11px] text-[#4d4d4d] hover:border-[#171717] hover:text-[#171717]"
                      >
                        {name}
                      </button>
                    );
                  })}
                </div>
              )}
              <textarea value={sql} onChange={(e) => setSql(e.target.value)} rows={4} className="w-full rounded-[6px] border border-[#ebebeb] bg-[#fafafa] p-2.5 font-mono text-[12.5px]" />
              <div className="flex flex-wrap items-center justify-between gap-2">
                <label className="flex items-center gap-2 text-[12px] text-[#555]">
                  <input type="checkbox" checked={allowWrite} onChange={(e) => setAllowWrite(e.target.checked)} />
                  Allow write statements (mutating SQL)
                </label>
                <div className="flex items-center gap-1.5">
                  {queryOut && (
                    <>
                      <Button size="sm" onClick={() => { navigator.clipboard.writeText(queryOut); toast('Query output copied'); }}>Copy</Button>
                      <Button size="sm" onClick={() => {
                        const blob = new Blob([queryOut], { type: 'text/plain' });
                        const url = URL.createObjectURL(blob);
                        const a = document.createElement('a');
                        a.href = url;
                        a.download = `query-result-${Date.now()}.txt`;
                        a.click();
                        URL.revokeObjectURL(url);
                      }}>Export</Button>
                    </>
                  )}
                  <Button size="sm" variant="primary" disabled={busy} onClick={runQuery}><Play className="h-3 w-3" /> Run Query</Button>
                </div>
              </div>
              {sqlHistory.length > 0 && (
                <div className="flex flex-wrap items-center gap-1.5">
                  <span className="text-[11px] font-medium text-[#8f8f8f]">History:</span>
                  {sqlHistory.slice(0, 6).map((q, i) => (
                    <button
                      key={i}
                      type="button"
                      title={q}
                      onClick={() => setSql(q)}
                      className="max-w-[180px] truncate rounded border border-[#ebebeb] bg-white px-2 py-0.5 font-mono text-[10.5px] text-[#666] hover:border-[#171717] hover:text-[#171717]"
                    >
                      {q}
                    </button>
                  ))}
                </div>
              )}
              {queryOut && <pre className="max-h-72 overflow-auto rounded-[6px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[11.5px]">{queryOut}</pre>}
            </div>
          )}

          {tab === 'slow' && (
            <pre className="max-h-72 overflow-auto rounded-[6px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[11.5px] leading-relaxed">
              {slowLog.length > 0 ? slowLog.join('\n') : 'No slow queries logged yet.'}
            </pre>
          )}

          {tab === 'tuning' && (
            <div className="divide-y divide-[#ebebeb]">
              {tuning.map((t: any, i: number) => (
                <div key={i} className="flex items-center justify-between py-2 text-[13px]">
                  <div><div className="font-mono font-medium">{t.key}</div><div className="text-[12px] text-[#8f8f8f]">{t.rationale}</div></div>
                  <Badge tone="blue">{t.value}</Badge>
                </div>
              ))}
            </div>
          )}
        </Panel>
      )}

      <div className="space-y-4">
        {DB_GROUPS.map((g) => (
          <Panel key={g.title} title={g.title} subtitle="All engines deploy isolated and bound to 127.0.0.1 by default.">
            <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-5">
              {g.items.map((p) => (
                <button key={p.id} onClick={() => onJump('apps')} className="flex items-center gap-2.5 rounded-[9px] border border-[#ebebeb] bg-white p-3 text-left transition-colors hover:border-[#171717]">
                  <AppLogo id={p.id} name={p.name} color={p.color} size="sm" />
                  <div className="min-w-0">
                    <div className="truncate text-[12.5px] font-semibold text-[#171717]">{p.name}</div>
                    <div className="font-mono text-[10.5px] text-[#8f8f8f]">:{p.port}</div>
                  </div>
                </button>
              ))}
            </div>
          </Panel>
        ))}
      </div>

      <Modal
        open={!!adminRec}
        title={adminRec ? `Recommended Admin UI for ${adminRec.engine}` : 'Admin UI'}
        onClose={() => setAdminRec(null)}
        footer={
          <>
            <Button onClick={() => setAdminRec(null)}>Close</Button>
            <Button variant="primary" onClick={() => { setAdminRec(null); onJump('apps'); }}>
              Open App Store
            </Button>
          </>
        }
      >
        {adminRec && (
          <div className="flex items-start gap-3">
            <AppLogo id={adminRec.recommended_template_id} name={adminRec.template?.name || adminRec.recommended_template_id} />
            <div>
              <div className="text-[14px] font-semibold text-[#171717]">{adminRec.template?.name || adminRec.recommended_template_id}</div>
              <p className="mt-1 text-[12.5px] text-[#666]">{adminRec.template?.description || 'Deploy this lightweight web Admin UI from the App Store to browse and manage your database.'}</p>
              {adminRec.template?.port && (
                <div className="mt-2 font-mono text-[11.5px] text-[#8f8f8f]">Default port: :{adminRec.template.port} (loopback-bound)</div>
              )}
            </div>
          </div>
        )}
      </Modal>

      <Modal
        open={!!connDb}
        title={connDb ? `Connect to ${connDb.name} (${connDb.engine})` : 'Connection Strings'}
        onClose={() => setConnDb(null)}
        footer={<Button onClick={() => setConnDb(null)}>Close</Button>}
      >
        {connDb && (() => {
          const uri = String(connDb.conn_template || '');
          const dockerUri = uri.replace('127.0.0.1', connDb.name).replace('localhost', connDb.name);
          const envLine = `DATABASE_URL="${uri}"`;
          const eng = String(connDb.engine || '').toLowerCase();
          const cli = eng.includes('postgres') ? `psql "${uri}"` : eng.includes('redis') || eng.includes('valkey') ? `redis-cli -u "${uri}"` : eng.includes('mongo') ? `mongosh "${uri}"` : `mysql -h 127.0.0.1 -P ${connDb.port || 3306} -u root -p`;
          const items = [
            ['Loopback URI', uri],
            ['Docker Network URI', dockerUri],
            ['.env Entry', envLine],
            ['CLI Command', cli],
          ];
          return (
            <div className="space-y-3">
              {items.map(([label, val]) => (
                <div key={label}>
                  <div className="mb-1 flex items-center justify-between text-[12px] font-medium text-[#4d4d4d]">
                    <span>{label}</span>
                    <button
                      type="button"
                      onClick={() => { navigator.clipboard?.writeText(val); toast(`Copied ${label}`); }}
                      className="inline-flex items-center gap-1 text-[11px] font-medium text-[#0070f3] hover:underline"
                    >
                      <Copy className="h-3 w-3" /> Copy
                    </button>
                  </div>
                  <pre className="overflow-x-auto rounded-[6px] border border-[#ebebeb] bg-[#fafafa] px-3 py-2 font-mono text-[11.5px] text-[#171717]">{val}</pre>
                </div>
              ))}
            </div>
          );
        })()}
      </Modal>

      <ConfirmDialog
        open={!!confirmState}
        title={confirmState?.title || ''}
        message={confirmState?.message || ''}
        confirmLabel="Confirm"
        onConfirm={async () => { if (confirmState) await confirmState.onConfirm(); }}
        onClose={() => setConfirmState(null)}
      />
    </div>
  );
}
