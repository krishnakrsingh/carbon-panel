import { useEffect, useMemo, useState } from 'react';
import {
  Activity,
  BookOpen,
  Bot,
  History,
  KeyRound,
  Plug,
  Plus,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  Trash2,
} from 'lucide-react';
import { errMsg, fmtTime } from '../lib/api';
import {
  agentsApi,
  type McpApprovalRecord as ApprovalRecord,
  type McpInfo,
  type McpPairCode,
  type McpSession,
  type McpTokenRecord as TokenRecord,
  type McpUndoSnapshot,
} from '../features/agents/api';
import {
  AGENT_CLIENTS,
  CodeBlock,
  CopyButton,
  CreateTokenModal,
  SCOPE_INFO,
  detectAgentClient,
} from '../features/agents/AgentSnippets';
import { ApprovalsPanel } from '../features/agents/ApprovalsPanel';
import type { ApprovalNotificationControls } from '../features/agents/useApprovalNotifications';
import {
  Badge,
  Button,
  Callout,
  CopyField,
  EmptyState,
  Panel,
  StatusDot,
  Tabs,
  type TabItem,
} from '../components/UI';

type AgentTabId = 'connected' | 'connect' | 'approvals' | 'runbook';

function relativeSeen(epoch: number): string {
  if (!epoch) return 'never used';
  const diff = Math.max(0, Math.round(Date.now() / 1000 - epoch));
  if (diff < 60) return 'just now';
  if (diff < 3600) return `${Math.floor(diff / 60)}m ago`;
  if (diff < 86400) return `${Math.floor(diff / 3600)}h ago`;
  return fmtTime(epoch);
}

export function AgentsPage({
  toast,
  notifications,
  onPauseChange,
}: {
  toast: (m: string, k?: 'ok' | 'err' | 'warn') => void;
  notifications?: ApprovalNotificationControls;
  onPauseChange?: (paused: boolean) => void;
}) {
  const [tab, setTab] = useState<AgentTabId>('connected');
  const [showRevoked, setShowRevoked] = useState(false);
  const [info, setInfo] = useState<McpInfo | null>(null);
  const [tokens, setTokens] = useState<TokenRecord[]>([]);
  const [loading, setLoading] = useState(true);

  const [createOpen, setCreateOpen] = useState(false);
  const [name, setName] = useState('');
  const [scopes, setScopes] = useState<string[]>(['read', 'deploy', 'files']);
  const [preset, setPreset] = useState('launchpad');
  const [pairPreset, setPairPreset] = useState('launchpad');
  const [pairWorkspaceRoot, setPairWorkspaceRoot] = useState('');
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
  const pendingCount = approvals.filter((a) => a.status === 'pending').length;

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
      const isPaused = !!st?.paused_all;
      setPausedAll(isPaused);
      onPauseChange?.(isPaused);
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
      es.onmessage = () => {
        load();
      };
    } catch {
      /* ignore SSE fallback */
    }
    return () => {
      es?.close();
    };
  }, []);

  const sessionByToken = useMemo(() => {
    const map = new Map<string, McpSession>();
    for (const s of sessions) map.set(s.token_id, s);
    return map;
  }, [sessions]);

  const activeTokens = useMemo(() => tokens.filter((t) => t.active && !t.revoked), [tokens]);
  const visibleTokens = useMemo(
    () => (showRevoked ? tokens : tokens.filter((t) => !t.revoked)),
    [tokens, showRevoked],
  );

  // Fleet summary grouped by detected client type (e.g. "1 Antigravity", "2 Claude Code")
  const clientCounts = useMemo(() => {
    const counts = new Map<string, { meta: ReturnType<typeof detectAgentClient>; count: number }>();
    for (const t of activeTokens) {
      const meta = detectAgentClient(t.name);
      const prev = counts.get(meta.id);
      if (prev) prev.count += 1;
      else counts.set(meta.id, { meta, count: 1 });
    }
    return Array.from(counts.values()).sort((a, b) => b.count - a.count);
  }, [activeTokens]);

  const totalCalls = useMemo(
    () => sessions.reduce((sum, s) => sum + (s.calls || 0), 0),
    [sessions],
  );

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
      toast('Agent name is required', 'err');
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
      setTab('connected');
      toast(`Connected "${res.record.name}"`);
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
      toast(`Disconnected "${t.name}"`);
      if (revealed?.record.id === t.id) setRevealed(null);
      await load();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    }
  };

  const decideApproval = async (a: ApprovalRecord, decision: 'approve' | 'approve15m' | 'deny') => {
    try {
      await agentsApi.decideApproval(a.id, decision);
      toast(`${decision === 'deny' ? 'Denied' : decision === 'approve15m' ? 'Approved (15m)' : 'Approved'} ${a.tool}`);
      await load();
      notifications?.refresh();
    } catch (e: unknown) {
      toast(errMsg(e), 'err');
    }
  };

  const createPair = async () => {
    try {
      const selected = presets.find((p) => p.id === pairPreset);
      const pairScopes = selected?.recommended_scopes?.length
        ? selected.recommended_scopes
        : ['read', 'files', 'deploy'];
      const r = await agentsApi.createPair('paired-agent', pairScopes, pairPreset, pairWorkspaceRoot);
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
        where: '~/.gemini/config/mcp_config.json',
        code: JSON.stringify(
          { mcpServers: { carbon: { serverUrl: endpoint, headers: { Authorization: `Bearer ${tok}` } } } },
          null,
          2,
        ),
      },
      {
        id: 'claude',
        label: 'Claude Code',
        where: '.mcp.json or CLI command below',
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
        where: '~/.config/opencode/opencode.json',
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
        where: 'Any MCP Streamable HTTP client',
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

  const tabItems: TabItem<AgentTabId>[] = [
    { id: 'connected', label: 'Connected', icon: Bot, count: activeTokens.length },
    { id: 'connect', label: 'Pair & Setup', icon: Plug },
    {
      id: 'approvals',
      label: 'Approvals',
      icon: ShieldAlert,
      count: pendingCount,
      tone: pendingCount > 0 ? 'warn' : 'neutral',
    },
    { id: 'runbook', label: 'Runbook', icon: BookOpen },
  ];

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2.5">
        <Tabs
          items={tabItems}
          active={tab}
          onChange={setTab}
          variant="pill"
          ariaLabel="Agents workspace"
        />
        <div className="flex items-center gap-1.5">
          <Button size="sm" variant="ghost" onClick={load} disabled={loading} aria-label="Refresh agents">
            <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`} />
          </Button>
          <Button size="sm" variant="primary" onClick={() => setCreateOpen(true)}>
            <Plus className="h-3.5 w-3.5" /> Connect Agent
          </Button>
        </div>
      </div>

      {pausedAll && (
        <Callout tone="danger" title="All agent access is paused">
          Incoming <code>/mcp</code> requests return <code>503</code> until you resume from the top bar.
        </Callout>
      )}

      {revealed && (
        <Callout
          tone="ok"
          title={`Token for "${revealed.record.name}" created — copy now (shown once)`}
          action={
            <div className="flex items-center gap-2">
              <CopyButton text={revealed.token} label="Copy token" />
              <Button size="sm" variant="ghost" onClick={() => setRevealed(null)}>Dismiss</Button>
            </div>
          }
        >
          <code className="mt-1.5 block truncate rounded-lg bg-surface-muted px-3 py-2 font-mono text-[12px] text-fg">
            {revealed.token}
          </code>
        </Callout>
      )}

      {/* CONNECTED AGENTS TAB */}
      {tab === 'connected' && (
        <div className="space-y-4">
          {/* Fleet summary bar: shows e.g. 1 Antigravity · 2 Claude Code · 1 Cursor */}
          <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
            <div className="rounded-xl bg-surface px-4 py-3.5">
              <div className="text-[11.5px] font-medium text-fg-muted">Connected agents</div>
              <div className="mt-1.5 text-[24px] font-semibold leading-none tracking-[-0.03em] text-fg tabular-nums">
                {activeTokens.length}
              </div>
              <div className="mt-1.5 text-[11.5px] text-fg-faint">
                {sessions.length} active session{sessions.length === 1 ? '' : 's'}
              </div>
            </div>
            <div className="rounded-xl bg-surface px-4 py-3.5">
              <div className="text-[11.5px] font-medium text-fg-muted">Total calls</div>
              <div className="mt-1.5 text-[24px] font-semibold leading-none tracking-[-0.03em] text-fg tabular-nums">
                {totalCalls}
              </div>
              <div className="mt-1.5 text-[11.5px] text-fg-faint">Since server start</div>
            </div>
            <div className="rounded-xl bg-surface px-4 py-3.5">
              <div className="text-[11.5px] font-medium text-fg-muted">Pending approvals</div>
              <div
                className={`mt-1.5 text-[24px] font-semibold leading-none tracking-[-0.03em] tabular-nums ${
                  pendingCount > 0 ? 'text-warn' : 'text-fg'
                }`}
              >
                {pendingCount}
              </div>
              <div className="mt-1.5 text-[11.5px] text-fg-faint">
                {pendingCount > 0 ? 'Needs review' : 'Queue clear'}
              </div>
            </div>
            <div className="rounded-xl bg-surface px-4 py-3.5">
              <div className="text-[11.5px] font-medium text-fg-muted">By client</div>
              {clientCounts.length === 0 ? (
                <div className="mt-2 text-[12px] text-fg-faint">None yet</div>
              ) : (
                <div className="mt-2 flex flex-wrap gap-1.5">
                  {clientCounts.map(({ meta, count }) => (
                    <span
                      key={meta.id}
                      className="inline-flex items-center gap-1.5 rounded-full bg-surface-muted px-2 py-0.5 text-[11.5px] font-medium text-fg"
                    >
                      <img
                        src={meta.logo}
                        alt=""
                        className={`h-3 w-3 object-contain ${meta.invertDark ? 'dark:invert' : ''}`}
                      />
                      <span className="tabular-nums">{count}</span> {meta.label}
                    </span>
                  ))}
                </div>
              )}
            </div>
          </div>

          {/* Agent identity cards */}
          <Panel
            title="Agent fleet"
            subtitle="Every paired agent identity, its live activity, and scoped permissions"
            actions={
              tokens.some((t) => t.revoked) ? (
                <button
                  type="button"
                  onClick={() => setShowRevoked((v) => !v)}
                  className="text-[12px] font-medium text-fg-muted hover:text-fg"
                >
                  {showRevoked ? 'Hide revoked' : `Show revoked (${tokens.filter((t) => t.revoked).length})`}
                </button>
              ) : undefined
            }
            bodyClass={visibleTokens.length > 0 ? 'p-4' : 'p-0'}
          >
            {loading && tokens.length === 0 ? (
              <div className="p-8 text-center text-[13px] text-fg-muted">Loading agents…</div>
            ) : visibleTokens.length === 0 ? (
              <EmptyState
                icon={<Bot className="h-5 w-5" />}
                title="No agents connected yet"
                desc="Pair Antigravity, Claude Code, Codex, Cursor, or OpenCode to manage this server with scoped permissions and approvals."
                action={
                  <div className="flex flex-wrap items-center justify-center gap-2">
                    <Button variant="primary" onClick={() => setCreateOpen(true)}>
                      <Plus className="h-3.5 w-3.5" /> Connect Agent
                    </Button>
                    <Button onClick={() => setTab('connect')}>
                      <Plug className="h-3.5 w-3.5" /> Pair &amp; Setup
                    </Button>
                  </div>
                }
              />
            ) : (
              <div className="grid grid-cols-1 gap-3 lg:grid-cols-2">
                {visibleTokens.map((t) => {
                  const meta = detectAgentClient(t.name);
                  const session = sessionByToken.get(t.id);
                  const expired = t.expires_epoch != null && t.expires_epoch * 1000 < Date.now();
                  const recentlyActive =
                    !t.revoked &&
                    !expired &&
                    t.last_used_epoch > 0 &&
                    Date.now() / 1000 - t.last_used_epoch < 600;
                  const statusTone = t.revoked ? 'err' : expired ? 'warn' : recentlyActive ? 'ok' : 'neutral';
                  const statusLabel = t.revoked
                    ? 'Revoked'
                    : expired
                      ? 'Expired'
                      : recentlyActive
                        ? 'Online'
                        : 'Idle';

                  return (
                    <div
                      key={t.id}
                      className="flex flex-col justify-between gap-3 rounded-xl bg-surface-muted p-4 transition-colors hover:bg-surface-hover"
                    >
                      <div className="flex items-start justify-between gap-3">
                        <div className="flex min-w-0 items-center gap-3">
                          <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-surface">
                            <img
                              src={meta.logo}
                              alt={meta.label}
                              className={`h-4.5 w-4.5 object-contain ${meta.invertDark ? 'dark:invert' : ''}`}
                            />
                          </div>
                          <div className="min-w-0">
                            <div className="flex flex-wrap items-center gap-2">
                              <span className="truncate text-[13.5px] font-semibold text-fg">{t.name}</span>
                              <span className="text-[11px] text-fg-muted">{meta.label}</span>
                            </div>
                            <div className="mt-0.5 truncate font-mono text-[11px] text-fg-faint">
                              {t.display} · seen {relativeSeen(t.last_used_epoch)}
                            </div>
                          </div>
                        </div>
                        <Badge tone={statusTone}>
                          <StatusDot
                            active={statusTone === 'ok'}
                            warn={statusTone === 'warn'}
                            danger={statusTone === 'err'}
                            pulse={recentlyActive}
                          />
                          {statusLabel}
                        </Badge>
                      </div>

                      <div className="flex flex-wrap items-center gap-1.5">
                        <Badge tone={t.preset && t.preset !== 'full' ? 'blue' : 'neutral'}>
                          {t.preset || 'full'}
                          {t.exposed_tool_count != null && t.total_tool_count
                            ? ` · ${t.exposed_tool_count}/${t.total_tool_count}`
                            : ''}
                        </Badge>
                        {t.scopes.map((s) => (
                          <Badge key={s}>{s}</Badge>
                        ))}
                        {t.require_approval && <Badge tone="warn">approval gate</Badge>}
                        {t.workspace_root && <Badge tone="blue">{t.workspace_root}</Badge>}
                      </div>

                      <div className="flex flex-wrap items-center justify-between gap-2 pt-1 text-[11.5px]">
                        <div className="flex items-center gap-2 font-mono text-fg-muted tabular-nums">
                          <Activity className="h-3.5 w-3.5 text-fg-faint" />
                          <span>{session?.calls || 0} calls</span>
                          {session?.last_tool && (
                            <span className="truncate text-accent">· {session.last_tool}</span>
                          )}
                        </div>
                        <Button
                          size="sm"
                          variant="danger"
                          disabled={t.revoked}
                          onClick={() => revoke(t)}
                        >
                          <Trash2 className="h-3 w-3" /> {t.revoked ? 'Revoked' : 'Disconnect'}
                        </Button>
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </Panel>

          {/* Supported clients quick launch when few agents connected */}
          {activeTokens.length === 0 && (
            <Panel title="Supported clients" subtitle="Click any client to create a scoped identity for it">
              <div className="grid grid-cols-2 gap-2 sm:grid-cols-3 lg:grid-cols-6">
                {AGENT_CLIENTS.slice(0, 6).map((c) => (
                  <button
                    key={c.id}
                    type="button"
                    onClick={() => {
                      setName(c.defaultName);
                      setCreateOpen(true);
                    }}
                    className="flex items-center gap-2.5 rounded-xl bg-surface-muted px-3 py-2.5 text-left transition-colors hover:bg-surface-hover"
                  >
                    <img
                      src={c.logo}
                      alt=""
                      className={`h-4 w-4 shrink-0 object-contain ${c.invertDark ? 'dark:invert' : ''}`}
                    />
                    <span className="truncate text-[12.5px] font-medium text-fg">{c.label}</span>
                  </button>
                ))}
              </div>
            </Panel>
          )}

          {/* Compact recent undo snapshots if any exist */}
          {undos.length > 0 && (
            <Panel title="Recent undo snapshots" subtitle="Reversible agent changes" bodyClass="px-2 pb-2 pt-1">
              <div className="space-y-0.5">
                {undos.slice(0, 5).map((u) => (
                  <div
                    key={u.id}
                    className="flex items-center justify-between gap-3 rounded-lg px-3 py-2 text-[12px] hover:bg-surface-hover"
                  >
                    <div className="flex min-w-0 items-center gap-2">
                      <History className="h-3.5 w-3.5 shrink-0 text-accent" />
                      <span className="truncate font-mono text-fg">{u.summary || u.target_path}</span>
                    </div>
                    <Button
                      size="sm"
                      onClick={async () => {
                        try {
                          await agentsApi.restoreUndo(u.id);
                          toast('Rolled back snapshot');
                          load();
                        } catch (e: unknown) {
                          toast(errMsg(e), 'err');
                        }
                      }}
                    >
                      Undo
                    </Button>
                  </div>
                ))}
              </div>
            </Panel>
          )}
        </div>
      )}

      {/* PAIR & SETUP TAB */}
      {tab === 'connect' && (
        <div className="grid grid-cols-1 gap-4 xl:grid-cols-12">
          <div className="space-y-4 xl:col-span-7">
            <Panel
              title="Quick pair"
              subtitle="Single-use code (5m TTL) that auto-configures Claude Code, Codex, OpenCode, Cursor, VS Code & Windsurf"
            >
              <div className="flex flex-wrap items-center gap-2">
                <select
                  aria-label="Pairing preset"
                  value={pairPreset}
                  onChange={(e) => setPairPreset(e.target.value)}
                  className="h-8.5 rounded-lg bg-surface-muted px-3 text-[12.5px] text-fg outline-none focus:bg-surface-hover"
                >
                  {(presets.length > 0
                    ? presets
                    : [{ id: 'launchpad', label: 'Launchpad', tool_count: 23 }]
                  ).map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.label} ({p.tool_count} tools)
                    </option>
                  ))}
                </select>
                <input
                  aria-label="Pairing workspace root (optional)"
                  value={pairWorkspaceRoot}
                  onChange={(e) => setPairWorkspaceRoot(e.target.value)}
                  placeholder="Workspace root (optional), e.g. /srv/my-app"
                  className="h-8.5 min-w-[220px] flex-1 rounded-lg bg-surface-muted px-3 font-mono text-[12px] text-fg placeholder:text-fg-faint outline-none focus:bg-surface-hover"
                />
                <Button size="md" variant="primary" onClick={createPair}>
                  <KeyRound className="h-3.5 w-3.5" /> Generate pairing code
                </Button>
              </div>
              <p className="mt-2 text-[11.5px] text-fg-muted">
                Optional workspace root confines this agent's file tools and the default container sandbox
                for shell commands. Required before exec tools can run in the sandbox.
              </p>

              {pairCode && (
                <div className="mt-3.5 space-y-2 rounded-xl bg-ok-subtle p-3.5">
                  <div className="flex items-center justify-between gap-2 text-[12px]">
                    <span className="font-semibold text-ok">
                      Code <code className="font-mono">{pairCode.code}</code> · {pairCode.preset || 'launchpad'}
                      {pairCode.workspace_root ? ` · ${pairCode.workspace_root}` : ''}
                    </span>
                    <button
                      type="button"
                      onClick={() => setPairCode(null)}
                      className="text-[11.5px] text-fg-muted hover:text-fg"
                    >
                      Dismiss
                    </button>
                  </div>
                  <CodeBlock code={pairCode.setup_command} />
                  {pairCode.public_url_configured === false && (
                    <p className="rounded-lg bg-warn-subtle px-3 py-2 text-[12px] text-warn">
                      No public panel URL is configured, so this command uses the address in your
                      browser bar. If your agent runs on another machine, set the public URL (or a
                      panel domain) first and generate a fresh code.
                    </p>
                  )}
                </div>
              )}
            </Panel>

            <Panel
              title="Manual client config"
              subtitle={activeClient.where}
              actions={
                <div className="inline-flex flex-wrap gap-1 rounded-lg bg-surface-muted p-0.5">
                  {snippets.map((s) => (
                    <button
                      key={s.id}
                      type="button"
                      onClick={() => setClient(s.id)}
                      className={`rounded-md px-2.5 py-1 text-[11.5px] font-medium transition-colors ${
                        s.id === client ? 'bg-surface-active text-fg' : 'text-fg-muted hover:text-fg'
                      }`}
                    >
                      {s.label}
                    </button>
                  ))}
                </div>
              }
              bodyClass="space-y-3 px-5 pb-5 pt-2"
            >
              {!revealed && (
                <p className="text-[12px] text-warn">
                  Using placeholder token — click <strong>Connect Agent</strong> to populate a real credential.
                </p>
              )}
              <CodeBlock code={activeClient.code} />
              {activeClient.cli && (
                <div>
                  <div className="mb-1.5 text-[11.5px] font-medium text-fg-muted">CLI shortcut</div>
                  <CodeBlock code={activeClient.cli} />
                </div>
              )}
            </Panel>
          </div>

          <div className="space-y-4 xl:col-span-5">
            <Panel
              title="MCP endpoint"
              subtitle="Streamable HTTP transport"
              actions={
                <Badge tone={info?.ubuntu_supported ? 'ok' : 'warn'}>
                  {info?.ubuntu_supported ? 'Ubuntu LTS' : 'Dev host'}
                </Badge>
              }
              bodyClass="space-y-4 px-5 pb-5 pt-2"
            >
              <CopyField label="Server URL" value={endpoint} />
              <div className="grid grid-cols-2 gap-3 text-[12.5px]">
                <div className="rounded-lg bg-surface-muted px-3 py-2.5">
                  <div className="text-[10.5px] text-fg-muted">Transport</div>
                  <div className="mt-0.5 font-mono text-fg">{info?.transport || 'streamable-http'}</div>
                </div>
                <div className="rounded-lg bg-surface-muted px-3 py-2.5">
                  <div className="text-[10.5px] text-fg-muted">Auth</div>
                  <div className="mt-0.5 font-mono text-fg">Bearer token</div>
                </div>
                <div className="rounded-lg bg-surface-muted px-3 py-2.5">
                  <div className="text-[10.5px] text-fg-muted">Exec timeout</div>
                  <div className="mt-0.5 font-mono text-fg tabular-nums">
                    {info ? `${info.exec_timeout_secs}s / ${info.exec_max_timeout_secs}s` : '—'}
                  </div>
                </div>
                <div className="rounded-lg bg-surface-muted px-3 py-2.5">
                  <div className="text-[10.5px] text-fg-muted">Workspace</div>
                  <div className="mt-0.5 truncate font-mono text-fg" title={info?.workspace || ''}>
                    {info?.workspace || '—'}
                  </div>
                </div>
              </div>
              {isLoopback && (
                <p className="rounded-lg bg-warn-subtle px-3 py-2 text-[12px] text-warn">
                  Loopback URL — enable Panel HTTPS or a Cloudflare Tunnel under <strong>Resources → Domains</strong> for remote agents.
                </p>
              )}
            </Panel>

            <Panel
              title="Scope reference"
              subtitle="Least-privilege capabilities per agent"
              bodyClass="space-y-2 px-5 pb-5 pt-2"
            >
              {availableScopes.map((s) => (
                <div key={s} className="flex items-start gap-2.5 text-[12px]">
                  <ShieldCheck className="mt-0.5 h-3.5 w-3.5 shrink-0 text-accent" />
                  <div>
                    <span className="font-mono font-semibold text-fg">{s}</span>
                    <span className="ml-2 text-fg-muted">{SCOPE_INFO[s] || ''}</span>
                  </div>
                </div>
              ))}
            </Panel>

            <Panel
              title="Starter prompt"
              subtitle="Test the golden path in one message"
              actions={<CopyButton text={starterPrompt} label="Copy" />}
              bodyClass="px-5 pb-5 pt-2"
            >
              <p className="rounded-lg bg-surface-muted px-3.5 py-2.5 font-mono text-[11.5px] leading-relaxed text-fg-secondary">
                {starterPrompt}
              </p>
            </Panel>
          </div>
        </div>
      )}

      {/* APPROVALS TAB */}
      {tab === 'approvals' && (
        <ApprovalsPanel
          approvals={approvals}
          onDecide={decideApproval}
          onRefresh={load}
          notifications={notifications}
        />
      )}

      {/* RUNBOOK TAB */}
      {tab === 'runbook' && (
        <Panel
          title="Server runbook (agent memory)"
          subtitle="Exposed automatically at carbon://agent/runbook for every connected agent"
          actions={
            <Button
              size="sm"
              variant="primary"
              onClick={async () => {
                try {
                  await agentsApi.saveRunbook(runbook);
                  toast('Runbook saved');
                } catch (e: unknown) {
                  toast(errMsg(e), 'err');
                }
              }}
            >
              Save Runbook
            </Button>
          }
        >
          <textarea
            value={runbook}
            onChange={(e) => setRunbook(e.target.value)}
            rows={12}
            placeholder="# Server notes, deploy conventions, protected directories..."
            className="w-full rounded-xl bg-surface-muted p-4 font-mono text-[12.5px] leading-relaxed text-fg placeholder:text-fg-faint outline-none focus:bg-surface-hover"
          />
        </Panel>
      )}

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
