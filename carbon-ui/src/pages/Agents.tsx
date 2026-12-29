import React, { useEffect, useMemo, useState } from 'react';
import { Bot, Check, Copy, KeyRound, Plus, RefreshCw, ShieldCheck, Trash2 } from 'lucide-react';
import {api, fmtTime, errMsg } from '../lib/api';
import { Badge, Button, EmptyState, Modal, PageHeader, Panel } from '../components/UI';

interface TokenRecord {
  id: string;
  name: string;
  display: string;
  scopes: string[];
  created_epoch: number;
  last_used_epoch: number;
  expires_epoch: number | null;
  revoked: boolean;
  require_approval?: boolean;
  active: boolean;
}

interface ApprovalRecord {
  id: string;
  token_name: string;
  tool: string;
  detail: string;
  status: string;
  created_epoch: number;
  expires_epoch: number;
}

interface McpInfo {
  endpoint: string;
  transport: string;
  scopes: string[];
  workspace: string;
  exec_enabled: boolean;
  exec_timeout_secs: number;
  exec_max_timeout_secs: number;
  exec_max_output_bytes: number;
}

const SCOPE_INFO: Record<string, string> = {
  read: 'Inspect telemetry, containers, logs, packages, services, network and databases.',
  files: 'Browse, read, write, move, delete, compress and extract files.',
  deploy: 'Compose up, pull images, manage services, deploy pipelines, cron, backups and tunnels.',
  exec: 'Run arbitrary shell commands (timeout, output cap and concurrency limit enforced).',
  admin: 'Host-level actions: reboot / power off and signal processes. Implies every other scope.',
};

function CopyButton({ text, label = 'Copy' }: { text: string; label?: string }) {
  const [done, setDone] = useState(false);
  return (
    <Button
      size="sm"
      onClick={async () => {
        try {
          await navigator.clipboard.writeText(text);
          setDone(true);
          setTimeout(() => setDone(false), 1500);
        } catch {
          /* clipboard unavailable; ignore */
        }
      }}
    >
      {done ? <Check className="h-3.5 w-3.5" /> : <Copy className="h-3.5 w-3.5" />}
      {done ? 'Copied' : label}
    </Button>
  );
}

function CodeBlock({ code }: { code: string }) {
  return (
    <div className="relative">
      <pre className="overflow-x-auto rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3.5 font-mono text-[12px] leading-relaxed text-[#171717]">
        {code}
      </pre>
      <div className="absolute right-2 top-2">
        <CopyButton text={code} />
      </div>
    </div>
  );
}

export function AgentsPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [info, setInfo] = useState<McpInfo | null>(null);
  const [tokens, setTokens] = useState<TokenRecord[]>([]);
  const [loading, setLoading] = useState(true);

  const [createOpen, setCreateOpen] = useState(false);
  const [name, setName] = useState('');
  const [scopes, setScopes] = useState<string[]>(['read']);
  const [days, setDays] = useState('');
  const [requireApproval, setRequireApproval] = useState(true);
  const [approvals, setApprovals] = useState<ApprovalRecord[]>([]);
  const [busy, setBusy] = useState(false);
  const [revealed, setRevealed] = useState<{ token: string; record: TokenRecord } | null>(null);
  const [client, setClient] = useState('antigravity');
  const [publicUrl, setPublicUrl] = useState<string | null>(null);
  const [pausedAll, setPausedAll] = useState(false);
  const [pairCode, setPairCode] = useState<{ code: string; setup_command: string; expires_epoch: number } | null>(null);
  const [sessions, setSessions] = useState<any[]>([]);
  const [undos, setUndos] = useState<any[]>([]);
  const [runbook, setRunbook] = useState('');

  const fallbackOrigin = typeof window !== 'undefined' ? window.location.origin : '';
  const base = publicUrl || fallbackOrigin;
  const endpoint = `${base}${info?.endpoint || '/mcp'}`;
  const isLoopback = /^https?:\/\/(127\.0\.0\.1|localhost)(:\d+)?(\/|$)/i.test(endpoint);
  const availableScopes = info?.scopes?.length ? info.scopes : ['read', 'deploy', 'files', 'exec', 'admin'];
  const tok = revealed?.token || '<YOUR_TOKEN>';
  const starterPrompt =
    'Use the carbon MCP server: first call get_server_profile to check whether this host uses direct VPS HTTPS or Cloudflare Tunnel, then detect the stack of my repo with detect_repo_stack, deploy it, and publish it with publish_app.';

  const load = async () => {
    setLoading(true);
    try {
      const [i, t, a, p, st, ss, un, rb] = await Promise.all([
        api<McpInfo>('/api/mcp/info'),
        api<TokenRecord[]>('/api/mcp/tokens'),
        api<ApprovalRecord[]>('/api/mcp/approvals').catch(() => [] as ApprovalRecord[]),
        api<any>('/api/system/profile').catch(() => null),
        api<any>('/api/mcp/pause').catch(() => ({ paused_all: false })),
        api<any[]>('/api/mcp/sessions').catch(() => []),
        api<any[]>('/api/mcp/undo').catch(() => []),
        api<any>('/api/mcp/runbook').catch(() => ({ content: '' })),
      ]);
      setInfo(i);
      setTokens(t);
      setApprovals(Array.isArray(a) ? a : []);
      setPublicUrl(p?.public_url || null);
      setPausedAll(!!st?.paused_all);
      setSessions(Array.isArray(ss) ? ss : []);
      setUndos(Array.isArray(un) ? un : []);
      setRunbook(rb?.content || '');
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    load();
    let es: EventSource | null = null;
    try {
      es = new EventSource('/api/mcp/approvals/stream');
      es.onmessage = () => { load(); };
    } catch { /* ignore SSE fallback */ }
    return () => { es?.close(); };
  }, []);

  const toggleScope = (s: string) =>
    setScopes((p) => {
      const next = p.includes(s) ? p.filter((x) => x !== s) : [...p, s];
      if (!p.includes(s) && (s === 'exec' || s === 'admin')) {
        setRequireApproval(true);
      }
      return next;
    });

  const create = async () => {
    if (!name.trim()) {
      toast('Token name is required', 'err');
      return;
    }
    if (scopes.length === 0) {
      toast('Select at least one scope', 'err');
      return;
    }
    setBusy(true);
    try {
      const res = await api<{ token: string; record: TokenRecord }>('/api/mcp/tokens', {
        method: 'POST',
        body: { name: name.trim(), scopes, expires_days: days ? Number(days) : 0, require_approval: requireApproval } as any,
      });
      setRevealed(res);
      setCreateOpen(false);
      setName('');
      setScopes(['read']);
      setDays('');
      setRequireApproval(true);
      toast(`Token "${res.record.name}" created`);
      await load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    } finally {
      setBusy(false);
    }
  };

  const revoke = async (t: TokenRecord) => {
    try {
      await api(`/api/mcp/tokens/${t.id}`, { method: 'DELETE' });
      toast(`Revoked "${t.name}"`);
      if (revealed?.record.id === t.id) setRevealed(null);
      await load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    }
  };

  const decideApproval = async (a: ApprovalRecord, decision: 'approve' | 'approve15m' | 'deny') => {
    try {
      await api(`/api/mcp/approvals/${a.id}/${decision}`, { method: 'POST' });
      toast(`${decision === 'deny' ? 'Denied' : decision === 'approve15m' ? 'Approved (15m grant)' : 'Approved'} ${a.tool}`);
      await load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    }
  };

  const togglePauseAll = async () => {
    try {
      const r: any = await api('/api/mcp/pause', { method: 'POST', body: { paused_all: !pausedAll } as any });
      setPausedAll(!!r.paused_all);
      toast(r.paused_all ? 'All AI agents paused' : 'AI agents resumed');
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    }
  };

  const createPair = async () => {
    try {
      const r: any = await api('/api/mcp/pair', {
        method: 'POST',
        body: { name: 'paired-agent', scopes: ['read', 'files', 'deploy'] } as any,
      });
      setPairCode(r);
      toast(`Pairing code ${r.code} ready (5m TTL)`);
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    }
  };

  const snippets = useMemo(
    () => [
      {
        id: 'antigravity',
        label: 'Antigravity',
        where: '~/.gemini/config/mcp_config.json (shared by IDE, app and CLI)',
        lang: 'json',
        code: JSON.stringify(
          { mcpServers: { carbon: { serverUrl: endpoint, headers: { Authorization: `Bearer ${tok}` } } } },
          null,
          2,
        ),
      },
      {
        id: 'claude',
        label: 'Claude Code',
        where: '.mcp.json in your project, or run the CLI command below',
        lang: 'json',
        code: JSON.stringify(
          { mcpServers: { carbon: { type: 'http', url: endpoint, headers: { Authorization: `Bearer ${tok}` } } } },
          null,
          2,
        ),
        cli: `claude mcp add --transport http carbon ${endpoint} --header "Authorization: Bearer ${tok}"`,
      },
      {
        id: 'opencode',
        label: 'OpenCode',
        where: '~/.config/opencode/opencode.json (or opencode.json in the project)',
        lang: 'json',
        code: JSON.stringify(
          {
            $schema: 'https://opencode.ai/config.json',
            mcp: {
              servers: {
                carbon: {
                  type: 'remote',
                  url: endpoint,
                  oauth: false,
                  headers: { Authorization: `Bearer ${tok}` },
                },
              },
            },
          },
          null,
          2,
        ),
      },
      {
        id: 'generic',
        label: 'Cursor / other',
        where: 'Any client speaking MCP Streamable HTTP',
        lang: 'json',
        code: JSON.stringify(
          { mcpServers: { carbon: { url: endpoint, headers: { Authorization: `Bearer ${tok}` } } } },
          null,
          2,
        ),
      },
    ],
    [endpoint, tok],
  );

  const activeClient = snippets.find((s) => s.id === client) || snippets[0];

  return (
    <div>
      <PageHeader
        title="AI Agents"
        subtitle="Connect Claude Code, OpenCode, Antigravity and any MCP client to deploy and operate this server."
        actions={
          <>
            <Button size="sm" variant={pausedAll ? 'primary' : 'danger'} onClick={togglePauseAll}>
              {pausedAll ? 'Resume All Agents' : 'Pause All Agents'}
            </Button>
            <Button size="sm" onClick={createPair}>
              <KeyRound className="h-3.5 w-3.5" />
              Pair in 10s
            </Button>
            <Button size="sm" onClick={load} disabled={loading}>
              <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`} />
              Refresh
            </Button>
            <Button size="sm" variant="primary" onClick={() => setCreateOpen(true)}>
              <Plus className="h-3.5 w-3.5" />
              New Token
            </Button>
          </>
        }
      />

      {pausedAll && (
        <div className="mb-4 rounded-[8px] border border-[#fecaca] bg-[#fef2f2] px-4 py-2.5 text-[13px] text-[#991b1b]">
          <strong>Global Kill-Switch Active:</strong> All <code>/mcp</code> requests return <code>503</code> until resumed.
        </div>
      )}

      {pairCode && (
        <Panel
          title={`One-Command Pairing Code: ${pairCode.code}`}
          subtitle="Single-use, expires in 5 minutes. Auto-detects Antigravity & Cursor and merges cleanly with a .bak backup."
          className="mb-4 border-[#a7f3d0]"
          actions={<Button size="sm" onClick={() => setPairCode(null)}>Dismiss</Button>}
        >
          <CodeBlock code={pairCode.setup_command} />
        </Panel>
      )}

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-3">
        <Panel title="MCP Endpoint" subtitle="Streamable HTTP transport" className="lg:col-span-2">
          <div className="space-y-3">
            <div>
              <div className="mb-1 text-[11.5px] font-medium text-[#8f8f8f]">Server URL</div>
              <div className="flex items-center gap-2">
                <code className="min-w-0 flex-1 truncate rounded-[6px] border border-[#ebebeb] bg-[#fafafa] px-3 py-2 font-mono text-[12.5px]">
                  {endpoint}
                </code>
                <CopyButton text={endpoint} />
              </div>
            </div>
            <div className="grid grid-cols-2 gap-3 text-[12.5px] sm:grid-cols-4">
              <div>
                <div className="text-[11.5px] font-medium text-[#8f8f8f]">Transport</div>
                <div className="mt-0.5 font-mono">{info?.transport || 'streamable-http'}</div>
              </div>
              <div>
                <div className="text-[11.5px] font-medium text-[#8f8f8f]">Workspace</div>
                <div className="mt-0.5 truncate font-mono">{info?.workspace || '—'}</div>
              </div>
              <div>
                <div className="text-[11.5px] font-medium text-[#8f8f8f]">Exec timeout</div>
                <div className="mt-0.5 font-mono">
                  {info ? `${info.exec_timeout_secs}s` : '—'}
                  <span className="text-[#8f8f8f]">{info ? ` / max ${info.exec_max_timeout_secs}s` : ''}</span>
                </div>
              </div>
              <div>
                <div className="text-[11.5px] font-medium text-[#8f8f8f]">Auth</div>
                <div className="mt-0.5 font-mono">Bearer token</div>
              </div>
            </div>
          </div>
        </Panel>

        <Panel title="Scopes" subtitle="Pick the least privilege an agent needs">
          <ul className="space-y-2">
            {availableScopes.map((s) => (
              <li key={s} className="flex gap-2">
                <ShieldCheck className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[#0070f3]" />
                <div>
                  <div className="font-mono text-[12px] font-medium">{s}</div>
                  <div className="text-[11.5px] leading-snug text-[#8f8f8f]">{SCOPE_INFO[s] || ''}</div>
                </div>
              </li>
            ))}
          </ul>
        </Panel>
      </div>

      {revealed && (
        <Panel
          title="Token created"
          subtitle="Copy it now — it is shown only once and cannot be retrieved again."
          className="mt-4 border-[#a7f3d0]"
          actions={
            <Button size="sm" onClick={() => setRevealed(null)}>
              Dismiss
            </Button>
          }
        >
          <div className="mb-3 flex items-center gap-2">
            <code className="min-w-0 flex-1 truncate rounded-[6px] border border-[#a7f3d0] bg-[#ecfdf5] px-3 py-2 font-mono text-[12.5px] text-[#065f46]">
              {revealed.token}
            </code>
            <CopyButton text={revealed.token} label="Copy token" />
          </div>
          <div className="mb-2 flex flex-wrap gap-1.5">
            {revealed.record.scopes.map((s) => (
              <Badge key={s} tone="blue">
                {s}
              </Badge>
            ))}
          </div>
        </Panel>
      )}

      <Panel
        title="Connect an agent"
        subtitle={activeClient.where}
        className="mt-4"
        actions={
          <div className="flex flex-wrap gap-1.5">
            {snippets.map((s) => {
              const icon = s.id === 'claude' ? '/logos/claude.svg' : s.id === 'cursor' || s.id === 'other' ? '/logos/cursor.svg' : s.id === 'antigravity' ? '/logos/mcp.svg' : null;
              return (
                <Button key={s.id} size="sm" variant={s.id === client ? 'primary' : 'secondary'} onClick={() => setClient(s.id)}>
                  {icon && <img src={icon} alt="" className={`h-3.5 w-3.5 object-contain ${s.id === client ? 'brightness-0 invert' : 'dark:invert'}`} />}
                  {s.label}
                </Button>
              );
            })}
          </div>
        }
      >
        {!revealed && (
          <p className="mb-3 rounded-[6px] border border-[#fde68a] bg-[#fffbeb] px-3 py-2 text-[12px] text-[#92400e]">
            Showing a placeholder token. Create a token above to generate ready-to-paste config with your real credential.
          </p>
        )}
        <CodeBlock code={activeClient.code} />
        {activeClient.cli && (
          <div className="mt-3">
            <div className="mb-1 text-[11.5px] font-medium text-[#8f8f8f]">Or add it from the Claude Code CLI</div>
            <CodeBlock code={activeClient.cli} />
          </div>
        )}
        {isLoopback && (
          <div className="mt-3 rounded-[8px] border border-[#fde68a] bg-[#fffbeb] px-3 py-2 text-[12px] text-[#92400e]">
            This MCP URL points to loopback (<code>{endpoint}</code>). Configure <strong>Panel HTTPS</strong> or a <strong>Cloudflare Tunnel</strong> in Domains to connect remote agents directly.
          </div>
        )}
        <div className="mt-3 flex flex-wrap items-center justify-between gap-2 rounded-[8px] border border-[#ebebeb] bg-[#fafafa] px-3 py-2">
          <span className="text-[12px] text-[#4d4d4d]">Starter prompt: detect stack → deploy → publish via active mode</span>
          <CopyButton text={starterPrompt} label="Copy prompt" />
        </div>
      </Panel>

      <Panel
        title="Approval Requests"
        subtitle="Tokens with “require approval” pause before gated tools (exec, deploys, power, firewall) run. Approve here, then the agent retries the identical call."
        className="mt-4"
        actions={<Button size="sm" onClick={load}><RefreshCw className="h-3.5 w-3.5" /> Refresh</Button>}
      >
        {approvals.filter((a) => a.status === 'pending').length === 0 ? (
          <p className="text-[13px] text-[#8f8f8f]">No pending approvals. Recent decisions:</p>
        ) : null}
        {approvals.length === 0 ? (
          <p className="mt-1 text-[13px] text-[#8f8f8f]">No approval requests yet.</p>
        ) : (
          <div className="space-y-2">
            {approvals.slice(0, 10).map((a) => (
              <div key={a.id} className="flex flex-wrap items-center gap-2 rounded-[8px] border border-[#ebebeb] px-3 py-2">
                <Badge tone={a.status === 'pending' ? 'warn' : a.status === 'approved' || a.status === 'consumed' ? 'ok' : a.status === 'denied' ? 'err' : 'neutral'}>{a.status}</Badge>
                <span className="font-mono text-[12px] font-medium">{a.tool}</span>
                <span className="min-w-0 flex-1 truncate font-mono text-[12px] text-[#555]" title={a.detail}>{a.detail}</span>
                <span className="text-[11.5px] text-[#8f8f8f]">{a.token_name} · {fmtTime(a.created_epoch)}</span>
                {a.status === 'pending' && (
                  <>
                    <Button size="sm" variant="primary" onClick={() => decideApproval(a, 'approve')}><Check className="h-3 w-3" /> Once</Button>
                    <Button size="sm" onClick={() => decideApproval(a, 'approve15m')}>Allow 15m</Button>
                    <Button size="sm" variant="danger" onClick={() => decideApproval(a, 'deny')}>Deny</Button>
                  </>
                )}
              </div>
            ))}
          </div>
        )}
      </Panel>

      <Panel
        title="API Tokens"
        subtitle={`${tokens.filter((t) => t.active).length} active of ${tokens.length}`}
        className="mt-4"
        bodyClass=""
      >
        {loading && tokens.length === 0 ? (
          <div className="p-6 text-center text-[13px] text-[#8f8f8f]">Loading…</div>
        ) : tokens.length === 0 ? (
          <EmptyState
            icon={<KeyRound className="h-5 w-5" />}
            title="No tokens yet"
            desc="Mint a scoped bearer token so an AI agent can reach this panel's MCP endpoint."
            action={
              <Button variant="primary" onClick={() => setCreateOpen(true)}>
                <Plus className="h-3.5 w-3.5" />
                New Token
              </Button>
            }
          />
        ) : (
          <div className="overflow-x-auto">
            <table className="w-full text-[12.5px]">
              <thead>
                <tr className="border-b border-[#ebebeb] text-left text-[11px] uppercase tracking-wide text-[#8f8f8f]">
                  <th className="px-4 py-2 font-medium">Name</th>
                  <th className="px-4 py-2 font-medium">Token</th>
                  <th className="px-4 py-2 font-medium">Scopes</th>
                  <th className="px-4 py-2 font-medium">Status</th>
                  <th className="px-4 py-2 font-medium">Last used</th>
                  <th className="px-4 py-2 font-medium">Expires</th>
                  <th className="px-4 py-2" />
                </tr>
              </thead>
              <tbody>
                {tokens.map((t) => {
                  const expired = t.expires_epoch != null && t.expires_epoch * 1000 < Date.now();
                  return (
                    <tr key={t.id} className="border-b border-[#f5f5f5] last:border-0">
                      <td className="px-4 py-2.5 font-medium">{t.name}</td>
                      <td className="px-4 py-2.5 font-mono text-[11.5px] text-[#666]">{t.display}</td>
                      <td className="px-4 py-2.5">
                        <div className="flex flex-wrap gap-1">
                          {t.scopes.map((s) => (
                            <Badge key={s}>{s}</Badge>
                          ))}
                          {t.require_approval && <Badge tone="warn">approval</Badge>}
                        </div>
                      </td>
                      <td className="px-4 py-2.5">
                        {t.revoked ? (
                          <Badge tone="err">revoked</Badge>
                        ) : expired ? (
                          <Badge tone="warn">expired</Badge>
                        ) : (
                          <Badge tone="ok">active</Badge>
                        )}
                      </td>
                      <td className="px-4 py-2.5 text-[#666]">{t.last_used_epoch ? fmtTime(t.last_used_epoch) : 'never'}</td>
                      <td className="px-4 py-2.5 text-[#666]">{t.expires_epoch ? fmtTime(t.expires_epoch) : 'never'}</td>
                      <td className="px-4 py-2.5 text-right">
                        <Button size="sm" variant="danger" disabled={t.revoked} onClick={() => revoke(t)}>
                          <Trash2 className="h-3.5 w-3.5" />
                          Revoke
                        </Button>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
      </Panel>

      <Panel
        title="Live Agent Sessions & Undo Snapshots"
        subtitle="See active MCP clients and roll back reversible agent file edits."
        className="mt-4"
      >
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
          <div>
            <div className="mb-2 text-[11.5px] font-semibold uppercase tracking-wide text-[#8f8f8f]">Active Sessions ({sessions.length})</div>
            {sessions.length === 0 ? <p className="text-[12.5px] text-[#8f8f8f]">No MCP calls recorded since startup.</p> : (
              <div className="divide-y divide-[#ebebeb] text-[12.5px]">
                {sessions.map((s) => (
                  <div key={s.token_id} className="py-1.5">
                    <strong>{s.token_name}</strong> · <span className="font-mono text-[#666]">{s.calls} calls</span>
                    {s.last_tool && <span className="ml-2 font-mono text-[11px] text-[#0070f3]">last: {s.last_tool}</span>}
                  </div>
                ))}
              </div>
            )}
          </div>
          <div>
            <div className="mb-2 text-[11.5px] font-semibold uppercase tracking-wide text-[#8f8f8f]">Undo Snapshots ({undos.length})</div>
            {undos.length === 0 ? <p className="text-[12.5px] text-[#8f8f8f]">No reversible agent edits yet.</p> : (
              <div className="divide-y divide-[#ebebeb] text-[12px]">
                {undos.slice(0, 6).map((u) => (
                  <div key={u.id} className="flex items-center justify-between gap-2 py-1.5">
                    <span className="truncate font-mono">{u.target_path}</span>
                    <Button size="sm" onClick={async () => {
                      try { await api(`/api/mcp/undo/${u.id}/restore`, { method: 'POST' }); toast('Restored snapshot'); load(); } catch (e: unknown) { toast(errMsg(e), 'err'); }
                    }}>Undo</Button>
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>
      </Panel>

      <Panel
        title="Server Runbook (AI Memory)"
        subtitle="Exposed automatically at carbon://agent/runbook — every connected agent reads this."
        className="mt-4"
        actions={
          <Button size="sm" variant="primary" onClick={async () => {
            try { await api('/api/mcp/runbook', { method: 'POST', body: { content: runbook } as any }); toast('Runbook saved'); } catch (e: unknown) { toast(errMsg(e), 'err'); }
          }}>Save Runbook</Button>
        }
      >
        <textarea
          value={runbook}
          onChange={(e) => setRunbook(e.target.value)}
          rows={5}
          className="w-full rounded-[8px] border border-[#ebebeb] bg-[#fafafa] p-3 font-mono text-[12px] outline-none focus:border-[#171717]"
        />
      </Panel>

      <Modal
        open={createOpen}
        title="New API token"
        onClose={() => setCreateOpen(false)}
        footer={
          <>
            <Button onClick={() => setCreateOpen(false)}>Cancel</Button>
            <Button variant="primary" onClick={create} disabled={busy}>
              <Bot className="h-3.5 w-3.5" />
              {busy ? 'Creating…' : 'Create token'}
            </Button>
          </>
        }
      >
        <div className="space-y-4">
          <label className="block">
            <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">Name</span>
            <input
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="e.g. claude-code-laptop"
              className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px] outline-none focus:border-[#171717]"
            />
          </label>

          <div>
            <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">Scope preset</span>
            <div className="flex flex-wrap gap-1.5">
              {[
                { label: 'Observer', scopes: ['read'] },
                { label: 'Deployer', scopes: ['read', 'files', 'deploy'] },
                { label: 'Operator', scopes: ['read', 'files', 'deploy', 'exec'] },
                { label: 'Full access', scopes: ['admin'] },
              ].map((preset) => (
                <Button
                  key={preset.label}
                  size="sm"
                  onClick={() => {
                    setScopes(preset.scopes);
                    if (preset.scopes.includes('exec') || preset.scopes.includes('admin')) {
                      setRequireApproval(true);
                    }
                  }}
                >
                  {preset.label}
                </Button>
              ))}
            </div>
          </div>

          <div>
            <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">Scopes</span>
            <div className="space-y-1.5">
              {availableScopes.map((s) => {
                const on = scopes.includes(s);
                return (
                  <button
                    key={s}
                    type="button"
                    onClick={() => toggleScope(s)}
                    className={`flex w-full items-start gap-2.5 rounded-[6px] border px-3 py-2 text-left transition-colors ${
                      on ? 'border-[#171717] bg-[#f7f7f7]' : 'border-[#ebebeb] hover:bg-[#fafafa]'
                    }`}
                  >
                    <span
                      className={`mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center rounded-[4px] border ${
                        on ? 'border-[#171717] bg-[#171717] text-white' : 'border-[#d4d4d4]'
                      }`}
                    >
                      {on && <Check className="h-3 w-3" />}
                    </span>
                    <span>
                      <span className="block font-mono text-[12.5px] font-medium">{s}</span>
                      <span className="block text-[11.5px] leading-snug text-[#8f8f8f]">{SCOPE_INFO[s] || ''}</span>
                    </span>
                  </button>
                );
              })}
            </div>
          </div>

          <label className="flex cursor-pointer items-start gap-2.5 rounded-[6px] border border-[#ebebeb] px-3 py-2">
            <input type="checkbox" checked={requireApproval} onChange={(e) => setRequireApproval(e.target.checked)} className="mt-0.5" />
            <span>
              <span className="block text-[12.5px] font-medium text-[#171717]">Require operator approval for gated tools</span>
              <span className="block text-[11.5px] leading-snug text-[#8f8f8f]">Exec, deploys, power and firewall calls pause until you approve them below. On by default for privileged scopes.</span>
              {!requireApproval && (scopes.includes('exec') || scopes.includes('admin')) && (
                <span className="mt-1 block text-[11.5px] font-medium text-[#b45309]">Warning: this token will execute privileged commands without approval.</span>
              )}
            </span>
          </label>

          <label className="block">
            <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">Expiry (days)</span>
            <input
              type="number"
              min={0}
              value={days}
              onChange={(e) => setDays(e.target.value)}
              placeholder="Leave empty for no expiry"
              className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 text-[13px] outline-none focus:border-[#171717]"
            />
          </label>
        </div>
      </Modal>
    </div>
  );
}
