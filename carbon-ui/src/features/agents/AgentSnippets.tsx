import { useState } from 'react';
import { Bot, Check, Copy } from 'lucide-react';
import { Button, Modal } from '../../components/UI';
import type { McpPresetInfo } from './api';

export const SCOPE_INFO: Record<string, string> = {
  read: 'Inspect telemetry, containers, logs, packages, services, network and databases.',
  files: 'Browse, read, write, move, delete, compress and extract files.',
  deploy: 'Compose up, pull images, manage services, deploy pipelines, cron, backups and tunnels.',
  exec: 'Run arbitrary shell commands (timeout, output cap and concurrency limit enforced).',
  admin: 'Host-level actions: reboot / power off and signal processes. Implies every other scope.',
};

export type AgentClientId =
  | 'antigravity'
  | 'claude'
  | 'cursor'
  | 'codex'
  | 'opencode'
  | 'vscode'
  | 'windsurf'
  | 'mcp';

export interface AgentClientMeta {
  id: AgentClientId;
  label: string;
  logo: string;
  invertDark?: boolean;
  defaultName: string;
}

export const AGENT_CLIENTS: AgentClientMeta[] = [
  { id: 'antigravity', label: 'Antigravity', logo: '/logos/mcp.svg', invertDark: true, defaultName: 'antigravity' },
  { id: 'claude', label: 'Claude Code', logo: '/logos/claude.svg', defaultName: 'claude-code' },
  { id: 'codex', label: 'Codex', logo: '/logos/openai.svg', invertDark: true, defaultName: 'codex' },
  { id: 'cursor', label: 'Cursor', logo: '/logos/cursor.svg', invertDark: true, defaultName: 'cursor' },
  { id: 'opencode', label: 'OpenCode', logo: '/logos/mcp.svg', invertDark: true, defaultName: 'opencode' },
  { id: 'vscode', label: 'VS Code', logo: '/logos/vscode.svg', defaultName: 'vscode' },
  { id: 'windsurf', label: 'Windsurf', logo: '/logos/mcp.svg', invertDark: true, defaultName: 'windsurf' },
];

const FALLBACK_CLIENT: AgentClientMeta = {
  id: 'mcp',
  label: 'MCP Client',
  logo: '/logos/mcp.svg',
  invertDark: true,
  defaultName: 'agent',
};

/** Infers the client type from the token name (no backend schema change needed). */
export function detectAgentClient(name: string): AgentClientMeta {
  const n = (name || '').toLowerCase();
  if (n.includes('antigravity') || n.includes('agy') || n.includes('gemini')) return AGENT_CLIENTS[0];
  if (n.includes('claude')) return AGENT_CLIENTS[1];
  if (n.includes('codex') || n.includes('openai') || n.includes('chatgpt')) return AGENT_CLIENTS[2];
  if (n.includes('cursor')) return AGENT_CLIENTS[3];
  if (n.includes('opencode')) return AGENT_CLIENTS[4];
  if (n.includes('vscode') || n.includes('vs-code') || n.includes('copilot')) return AGENT_CLIENTS[5];
  if (n.includes('windsurf') || n.includes('codeium')) return AGENT_CLIENTS[6];
  return FALLBACK_CLIENT;
}

export function CopyButton({ text, label = 'Copy' }: { text: string; label?: string }) {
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
          /* clipboard unavailable */
        }
      }}
    >
      {done ? <Check className="h-3.5 w-3.5 text-ok" /> : <Copy className="h-3.5 w-3.5" />}
      {done ? 'Copied' : label}
    </Button>
  );
}

export function CodeBlock({ code }: { code: string }) {
  return (
    <div className="relative">
      <pre className="overflow-x-auto rounded-xl bg-surface-muted p-4 pr-24 font-mono text-[12px] leading-relaxed text-fg-secondary">
        {code}
      </pre>
      <div className="absolute top-2.5 right-2.5">
        <CopyButton text={code} />
      </div>
    </div>
  );
}

export function CreateTokenModal({
  open,
  onClose,
  onCreate,
  busy,
  name,
  setName,
  availableScopes,
  scopes,
  setScopes,
  toggleScope,
  presets,
  totalToolCount,
  preset,
  setPreset,
  requireApproval,
  setRequireApproval,
  days,
  setDays,
  workspaceRoot,
  setWorkspaceRoot,
}: {
  open: boolean;
  onClose: () => void;
  onCreate: () => void;
  busy: boolean;
  name: string;
  setName: (v: string) => void;
  availableScopes: string[];
  scopes: string[];
  setScopes: (v: string[]) => void;
  toggleScope: (s: string) => void;
  presets: McpPresetInfo[];
  totalToolCount: number;
  preset: string;
  setPreset: (v: string) => void;
  requireApproval: boolean;
  setRequireApproval: (v: boolean) => void;
  days: string;
  setDays: (v: string) => void;
  workspaceRoot: string;
  setWorkspaceRoot: (v: string) => void;
}) {
  return (
    <Modal
      open={open}
      title="Connect new agent"
      onClose={onClose}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>Cancel</Button>
          <Button variant="primary" onClick={onCreate} disabled={busy}>
            <Bot className="h-3.5 w-3.5" />
            {busy ? 'Creating…' : 'Create token'}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <div>
          <span className="mb-1.5 block text-[12px] font-medium text-fg-secondary">Client quick-fill</span>
          <div className="flex flex-wrap gap-1.5">
            {AGENT_CLIENTS.slice(0, 6).map((c) => {
              const selected = name.toLowerCase().startsWith(c.defaultName);
              return (
                <button
                  key={c.id}
                  type="button"
                  onClick={() => setName(c.defaultName)}
                  className={`inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-[12px] font-medium transition-colors ${
                    selected ? 'bg-surface-active text-fg' : 'bg-surface-muted text-fg-secondary hover:bg-surface-hover hover:text-fg'
                  }`}
                >
                  <img
                    src={c.logo}
                    alt=""
                    className={`h-3.5 w-3.5 object-contain ${c.invertDark ? 'dark:invert' : ''}`}
                  />
                  {c.label}
                </button>
              );
            })}
          </div>
        </div>

        <label className="block">
          <span className="mb-1.5 block text-[12px] font-medium text-fg-secondary">Agent name</span>
          <input
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="e.g. antigravity-laptop or claude-code"
            className="h-9.5 w-full rounded-lg bg-surface-muted px-3 text-[13px] text-fg placeholder:text-fg-faint outline-none focus:bg-surface-hover"
          />
        </label>

        <div>
          <span className="mb-1.5 block text-[12px] font-medium text-fg-secondary">
            Tool preset <span className="font-normal text-fg-muted">(keeps agent context lean)</span>
          </span>
          <div className="grid grid-cols-1 gap-1.5 sm:grid-cols-2">
            {(presets.length > 0
              ? presets
              : [
                  { id: 'launchpad', label: 'Launchpad', description: 'Deploy repos with DB, SSL & daily backups', recommended_scopes: ['read', 'deploy', 'files'], toolsets: [], tool_count: 23 },
                  { id: 'observer', label: 'Observer', description: 'Read-only diagnostics & logs', recommended_scopes: ['read'], toolsets: [], tool_count: 18 },
                  { id: 'deployer', label: 'Deployer', description: 'Apps, containers, DBs, sites & backups', recommended_scopes: ['read', 'deploy'], toolsets: [], tool_count: 45 },
                  { id: 'full', label: 'Full', description: 'All tools in granted scopes', recommended_scopes: ['read', 'deploy', 'files', 'exec'], toolsets: [], tool_count: totalToolCount || 124 },
                ]
            ).map((p) => {
              const active = preset === p.id;
              return (
                <button
                  key={p.id}
                  type="button"
                  onClick={() => {
                    setPreset(p.id);
                    if (p.recommended_scopes?.length) {
                      setScopes(p.recommended_scopes);
                      if (p.recommended_scopes.includes('exec') || p.recommended_scopes.includes('admin')) {
                        setRequireApproval(true);
                      }
                    }
                  }}
                  className={`rounded-lg px-3 py-2.5 text-left transition-colors ${
                    active ? 'bg-surface-active' : 'bg-surface-muted hover:bg-surface-hover'
                  }`}
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-[12.5px] font-semibold text-fg">{p.label}</span>
                    <span className="font-mono text-[10.5px] text-accent">
                      {p.tool_count}{totalToolCount ? `/${totalToolCount}` : ''}
                    </span>
                  </div>
                  <div className="mt-0.5 line-clamp-2 text-[11px] leading-snug text-fg-muted">{p.description}</div>
                </button>
              );
            })}
          </div>
        </div>

        <div>
          <span className="mb-1.5 block text-[12px] font-medium text-fg-secondary">Scopes</span>
          <div className="space-y-1.5">
            {availableScopes.map((s) => {
              const on = scopes.includes(s);
              return (
                <button
                  key={s}
                  type="button"
                  onClick={() => toggleScope(s)}
                  className={`flex w-full items-start gap-2.5 rounded-lg px-3 py-2 text-left transition-colors ${
                    on ? 'bg-surface-active' : 'bg-surface-muted hover:bg-surface-hover'
                  }`}
                >
                  <span
                    className={`mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center rounded-[4px] ${
                      on ? 'bg-primary text-primary-fg' : 'bg-surface-hover'
                    }`}
                  >
                    {on && <Check className="h-3 w-3" />}
                  </span>
                  <span>
                    <span className="block font-mono text-[12px] font-medium text-fg">{s}</span>
                    <span className="block text-[11.5px] leading-snug text-fg-muted">{SCOPE_INFO[s] || ''}</span>
                  </span>
                </button>
              );
            })}
          </div>
        </div>

        <label className="flex cursor-pointer items-start gap-2.5 rounded-lg bg-surface-muted px-3 py-2.5">
          <input type="checkbox" checked={requireApproval} onChange={(e) => setRequireApproval(e.target.checked)} className="mt-0.5" />
          <span>
            <span className="block text-[12.5px] font-medium text-fg">Require operator approval for gated tools</span>
            <span className="block text-[11px] leading-snug text-fg-muted">
              Exec, deploys, power and firewall calls pause until you approve them.
            </span>
            {!requireApproval && (scopes.includes('exec') || scopes.includes('admin')) && (
              <span className="mt-1 block text-[11.5px] font-medium text-warn">
                Warning: this token can run privileged commands without approval.
              </span>
            )}
          </span>
        </label>

        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <label className="block">
            <span className="mb-1.5 block text-[12px] font-medium text-fg-secondary">Expires (days, 0 = never)</span>
            <input
              type="number"
              min="0"
              value={days}
              onChange={(e) => setDays(e.target.value)}
              placeholder="0"
              className="h-9.5 w-full rounded-lg bg-surface-muted px-3 font-mono text-[12.5px] text-fg placeholder:text-fg-faint outline-none focus:bg-surface-hover"
            />
          </label>
          <label className="block">
            <span className="mb-1.5 block text-[12px] font-medium text-fg-secondary">Workspace root (optional)</span>
            <input
              value={workspaceRoot}
              onChange={(e) => setWorkspaceRoot(e.target.value)}
              placeholder="/srv/my-app"
              className="h-9.5 w-full rounded-lg bg-surface-muted px-3 font-mono text-[12.5px] text-fg placeholder:text-fg-faint outline-none focus:bg-surface-hover"
            />
          </label>
        </div>
      </div>
    </Modal>
  );
}
