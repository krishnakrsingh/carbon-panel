import React, { useState } from 'react';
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
          /* clipboard unavailable; ignore */
        }
      }}
    >
      {done ? <Check className="h-3.5 w-3.5" /> : <Copy className="h-3.5 w-3.5" />}
      {done ? 'Copied' : label}
    </Button>
  );
}

export function CodeBlock({ code }: { code: string }) {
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
      title="New API token"
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" onClick={onCreate} disabled={busy}>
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
          <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">
            Tool preset <span className="font-normal text-[#8f8f8f]">(keeps AI context lean &amp; sharp)</span>
          </span>
          <div className="grid grid-cols-1 gap-1.5 sm:grid-cols-2">
            {(presets.length > 0
              ? presets
              : [
                  { id: 'launchpad', label: 'Launchpad', description: 'Deploy repos with DB, SSL & daily backups', recommended_scopes: ['read', 'deploy', 'files'], toolsets: [], tool_count: 20 },
                  { id: 'observer', label: 'Observer', description: 'Read-only diagnostics & logs', recommended_scopes: ['read'], toolsets: [], tool_count: 18 },
                  { id: 'deployer', label: 'Deployer', description: 'Apps, containers, DBs, sites & backups', recommended_scopes: ['read', 'deploy'], toolsets: [], tool_count: 45 },
                  { id: 'full', label: 'Full', description: 'All tools in granted scopes', recommended_scopes: ['read', 'deploy', 'files', 'exec'], toolsets: [], tool_count: totalToolCount || 109 },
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
                  className={`rounded-[6px] border px-2.5 py-2 text-left transition-colors ${
                    active ? 'border-[#171717] bg-[#f7f7f7]' : 'border-[#ebebeb] hover:bg-[#fafafa]'
                  }`}
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-[12px] font-semibold text-[#171717]">{p.label}</span>
                    <span className="font-mono text-[10.5px] text-[#0070f3]">
                      {p.tool_count}{totalToolCount ? `/${totalToolCount}` : ''} tools
                    </span>
                  </div>
                  <div className="mt-0.5 line-clamp-2 text-[11px] leading-snug text-[#8f8f8f]">{p.description}</div>
                </button>
              );
            })}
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

        <label className="block">
          <span className="mb-1.5 block text-[12px] font-medium text-[#4d4d4d]">
            Workspace root <span className="font-normal text-[#8f8f8f]">(optional; confines run_command / jobs cwd)</span>
          </span>
          <input
            value={workspaceRoot}
            onChange={(e) => setWorkspaceRoot(e.target.value)}
            placeholder="e.g. /srv/apps/my-project (absolute path, leave empty for host-wide)"
            className="w-full rounded-[6px] border border-[#ebebeb] px-3 py-2 font-mono text-[12.5px] outline-none focus:border-[#171717]"
          />
        </label>
      </div>
    </Modal>
  );
}
