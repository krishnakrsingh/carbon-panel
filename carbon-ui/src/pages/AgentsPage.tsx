import React, { useEffect, useMemo, useState } from 'react';
import { Check, KeyRound, Plus, RefreshCw, ShieldCheck, Trash2 } from 'lucide-react';
import { fmtTime, errMsg } from '../lib/api';
import {
  agentsApi,
  type McpApprovalRecord as ApprovalRecord,
  type McpInfo,
  type McpPairCode,
  type McpSession,
  type McpTokenRecord as TokenRecord,
  type McpUndoSnapshot,
} from '../features/agents/api';
import { CodeBlock, CopyButton, CreateTokenModal, SCOPE_INFO } from '../features/agents/AgentSnippets';
import { Badge, Button, EmptyState, PageHeader, Panel } from '../components/UI';

export function AgentsPage({ toast }: { toast: (m: string, k?: 'ok' | 'err') => void }) {
  const [info, setInfo] = useState<McpInfo | null>(null);
  const [tokens, setTokens] = useState<TokenRecord[]>([]);
  const [loading, setLoading] = useState(true);

  const [createOpen, setCreateOpen] = useState(false);
  const [name, setName] = useState('');
  const [scopes, setScopes] = useState<string[]>(['read', 'deploy', 'files']);
  const [preset, setPreset] = useState('launchpad');
  const [pairPreset, setPairPreset] = useState('launchpad');
  const [days, setDays] = useState('');
  const [workspaceRoot, setWorkspaceRoot] = useState('');
  const [requireApproval, setRequireApproval] = useState(true);
  const [approvals, setApprovals] = useState<ApprovalRecord[]>([]);
  const [busy, setBusy] = useState(false);
  const [revealed, setRevealed] = useState<{ token: string; record: TokenRecord } | null>(null);
  const [client, setClient] = useState('antigravity');
  const [publicUrl, setPublicUrl] = useState<string | null>(null);
  const [pausedAll, setPausedAll] = useState(false);
  const [pairCode, setPairCode] = useState<McpPairCode | null>(null);
  const [sessions, setSessions] = useState<McpSession[]>([]);
  const [undos, setUndos] = useState<McpUndoSnapshot[]>([]);
  const [runbook, setRunbook] = useState('');

  const fallbackOrigin = typeof window !== 'undefined' ? window.location.origin : '';
  const base = publicUrl || fallbackOrigin;
  const endpoint = `${base}${info?.endpoint || '/mcp'}`;
  const isLoopback = /^https?:\/\/(127\.0\.0\.1|localhost)(:\d+)?(\/|$)/i.test(endpoint);
  const availableScopes = info?.scopes?.length ? info.scopes : ['read', 'deploy', 'files', 'exec', 'admin'];
  const presets = info?.presets ?? [];
  const totalToolCount = info?.total_tool_count ?? 0;
  const tok = revealed?.token || '<YOUR_TOKEN>';
  const starterPrompt =
    'Use the carbon MCP server to deploy my repo owner/app to myapp.com with Postgres, SSL, and daily backups using launch_app (preview with dry_run=true first).';

  const load = async () => {
    setLoading(true);
    try {
      const [i, t, a, p, st, ss, un, rb] = await Promise.all([
        agentsApi.getInfo(),
        agentsApi.listTokens(),
        agentsApi.listApprovals().catch(() => [] as ApprovalRecord[]),
        agentsApi.getProfile().catch(() => null),
        agentsApi.getPauseState().catch(() => ({ paused_all: false })),
        agentsApi.listSessions().catch(() => [] as McpSession[]),
        agentsApi.listUndos().catch(() => [] as McpUndoSnapshot[]),
        agentsApi.getRunbook().catch(() => ({ content: '' })),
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
      const res = await agentsApi.createToken({
        name: name.trim(),
        scopes,
        expires_days: days ? Number(days) : 0,
        require_approval: requireApproval,
        preset,
        ...(workspaceRoot.trim() ? { workspace_root: workspaceRoot.trim() } : {}),
      });
      setRevealed(res);
      setCreateOpen(false);
      setName('');
      setScopes(['read', 'deploy', 'files']);
      setPreset('launchpad');
      setDays('');
      setWorkspaceRoot('');
      setRequireApproval(true);
      toast(`Token "${res.record.name}" created (${res.record.preset || 'full'})`);
      await load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    } finally {
      setBusy(false);
    }
  };

  const revoke = async (t: TokenRecord) => {
    try {
      await agentsApi.revokeToken(t.id);
      toast(`Revoked "${t.name}"`);
      if (revealed?.record.id === t.id) setRevealed(null);
      await load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    }
  };

  const decideApproval = async (a: ApprovalRecord, decision: 'approve' | 'approve15m' | 'deny') => {
    try {
      await agentsApi.decideApproval(a.id, decision);
      toast(`${decision === 'deny' ? 'Denied' : decision === 'approve15m' ? 'Approved (15m grant)' : 'Approved'} ${a.tool}`);
      await load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    }
  };

  const togglePauseAll = async () => {
    try {
      const r = await agentsApi.setPaused(!pausedAll);
      setPausedAll(!!r.paused_all);
      toast(r.paused_all ? 'All AI agents paused' : 'AI agents resumed');
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    }
  };

  const createPair = async () => {
    try {
      const selected = presets.find((p) => p.id === pairPreset);
      const pairScopes = selected?.recommended_scopes?.length ? selected.recommended_scopes : ['read', 'files', 'deploy'];
      const r = await agentsApi.createPair('paired-agent', pairScopes, pairPreset);
      setPairCode(r);
      toast(`Pairing code ${r.code} ready (${pairPreset} · 5m TTL)`);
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
            <select
              aria-label="Pairing preset"
              value={pairPreset}
              onChange={(e) => setPairPreset(e.target.value)}
              className="rounded-[6px] border border-[#ebebeb] bg-white px-2 py-1 text-[12px] text-[#171717] outline-none"
            >
              {(presets.length > 0 ? presets : [{ id: 'launchpad', label: 'Launchpad', tool_count: 20 }]).map((p) => (
                <option key={p.id} value={p.id}>
                  {p.label} ({p.tool_count} tools)
                </option>
              ))}
            </select>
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
          title={`One-Command Pairing Code: ${pairCode.code} (${pairCode.preset || 'launchpad'})`}
          subtitle="Single-use, 5-minute TTL. Auto-detects Antigravity, Cursor, Claude Code, VS Code & Windsurf and merges cleanly with a .bak backup."
          className="mb-4 border-[#a7f3d0]"
          actions={<Button size="sm" onClick={() => setPairCode(null)}>Dismiss</Button>}
        >
          <CodeBlock code={pairCode.setup_command} />
        </Panel>
      )}

      <div className="mb-4 flex flex-wrap items-center gap-2 rounded-[8px] border border-[#ebebeb] bg-[#fafafa] px-3.5 py-2.5 text-[12px]">
        <span className="font-medium text-[#4d4d4d]">Zero-Touch Autopilot:</span>
        <Badge tone={info?.ubuntu_supported ? 'ok' : 'warn'}>
          {info?.ubuntu_supported ? 'Ubuntu LTS' : 'Dev / non-Ubuntu'}
        </Badge>
        <Badge tone={pairPreset === 'autopilot' ? 'blue' : 'ok'}>
          preset: {pairPreset}
        </Badge>
        <span className="text-[#8f8f8f]">Connect GitHub in Deployments &amp; Cloudflare in Domains to let your agent automate DNS, SSL, private clones &amp; webhooks.</span>
      </div>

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
            {revealed.record.preset && (
              <Badge tone="ok">
                preset: {revealed.record.preset}
                {revealed.record.exposed_tool_count != null && totalToolCount > 0
                  ? ` (${revealed.record.exposed_tool_count}/${totalToolCount} tools)`
                  : ''}
              </Badge>
            )}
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
          <span className="text-[12px] text-[#4d4d4d]">Hero prompt: deploy repo → domain + Postgres + SSL + daily backups</span>
          <CopyButton text={starterPrompt} label="Copy prompt" />
        </div>
      </Panel>

      <Panel
        title="Approval Requests"
        subtitle="Risky calls (launch_app, exec, deploys, power, firewall) pause here in-turn — click Approve and the agent continues immediately."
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
                          <Badge tone={t.preset && t.preset !== 'full' ? 'blue' : 'neutral'}>
                            {t.preset || 'full'}
                            {t.exposed_tool_count != null && t.total_tool_count
                              ? ` · ${t.exposed_tool_count}/${t.total_tool_count}`
                              : ''}
                          </Badge>
                          {t.scopes.map((s) => (
                            <Badge key={s}>{s}</Badge>
                          ))}
                          {t.require_approval && <Badge tone="warn">approval</Badge>}
                          {t.workspace_root && <Badge tone="blue">cwd in {t.workspace_root}</Badge>}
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
            {undos.length === 0 ? <p className="text-[12.5px] text-[#8f8f8f]">No reversible agent edits or launches yet.</p> : (
              <div className="divide-y divide-[#ebebeb] text-[12px]">
                {undos.slice(0, 6).map((u) => (
                  <div key={u.id} className="flex items-center justify-between gap-2 py-1.5">
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5">
                        <Badge tone={u.kind === 'composite' ? 'blue' : 'neutral'}>{u.kind || 'file'}</Badge>
                        <span className="truncate font-mono">{u.target_path}</span>
                      </div>
                      {u.summary && <div className="truncate text-[11px] text-[#8f8f8f]">{u.summary}</div>}
                    </div>
                    <Button size="sm" onClick={async () => {
                      try { await agentsApi.restoreUndo(u.id); toast('Rolled back snapshot'); load(); } catch (e: unknown) { toast(errMsg(e), 'err'); }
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
            try { await agentsApi.saveRunbook(runbook); toast('Runbook saved'); } catch (e: unknown) { toast(errMsg(e), 'err'); }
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

      <CreateTokenModal
        open={createOpen}
        onClose={() => setCreateOpen(false)}
        onCreate={create}
        busy={busy}
        name={name}
        setName={setName}
        availableScopes={availableScopes}
        scopes={scopes}
        setScopes={setScopes}
        toggleScope={toggleScope}
        presets={presets}
        totalToolCount={totalToolCount}
        preset={preset}
        setPreset={setPreset}
        requireApproval={requireApproval}
        setRequireApproval={setRequireApproval}
        days={days}
        setDays={setDays}
        workspaceRoot={workspaceRoot}
        setWorkspaceRoot={setWorkspaceRoot}
      />
    </div>
  );
}
