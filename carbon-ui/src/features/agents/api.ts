import { api } from '../../lib/api';

export interface McpPresetInfo {
  id: string;
  label: string;
  description: string;
  recommended_scopes: string[];
  toolsets: string[];
  tool_count: number;
}

export interface McpToolsetInfo {
  id: string;
  label: string;
  description: string;
  tool_count: number;
}

export interface McpTokenRecord {
  id: string;
  name: string;
  display: string;
  scopes: string[];
  preset?: string | null;
  toolsets?: string[];
  exposed_tool_count?: number;
  total_tool_count?: number;
  created_epoch: number;
  last_used_epoch: number;
  expires_epoch: number | null;
  revoked: boolean;
  require_approval?: boolean;
  workspace_root?: string | null;
  active: boolean;
}

export interface McpApprovalRecord {
  id: string;
  token_name: string;
  tool: string;
  detail: string;
  status: string;
  created_epoch: number;
  expires_epoch: number;
  /** Server-side display truncation marker (detail capped at 2000 chars). */
  detail_truncated?: boolean;
  detail_len?: number;
}

export interface McpInfo {
  endpoint: string;
  transport: string;
  scopes: string[];
  presets?: McpPresetInfo[];
  toolsets?: McpToolsetInfo[];
  total_tool_count?: number;
  default_preset?: string;
  ubuntu_supported?: boolean;
  support_tier?: string;
  workspace: string;
  exec_enabled: boolean;
  exec_timeout_secs: number;
  exec_max_timeout_secs: number;
  exec_max_output_bytes: number;
}

export interface McpSession {
  token_id: string;
  token_name: string;
  calls: number;
  last_tool?: string;
}

/**
 * One serde-tagged rollback step from the server's `UndoStep` enum
 * (`carbon-server/src/features/mcp/undo.rs`). Always carries `type`
 * (snake_case); remaining fields are variant-specific scalars.
 */
export type UndoStepDescriptor = { type: string } & Record<string, unknown>;

export interface McpUndoRestoreResult {
  status: string;
  path: string;
  actions: string[];
}

export interface McpUndoSnapshot {
  id: string;
  kind?: string;
  fidelity?: 'complete' | 'partial' | 'irreversible';
  tool?: string;
  target_path: string;
  summary?: string;
  created_epoch?: number;
  steps_count?: number;
  /** Full ordered step descriptors; rollback replays them in reverse. */
  steps?: UndoStepDescriptor[];
}

export interface McpPairCode {
  code: string;
  setup_command: string;
  expires_epoch: number;
  public_url_configured?: boolean;
  preset?: string | null;
  toolsets?: string[];
  workspace_root?: string | null;
}

const jsonHeaders = { 'Content-Type': 'application/json' };

export const agentsApi = {
  getInfo: () => api<McpInfo>('/api/mcp/info'),
  listTokens: () => api<McpTokenRecord[]>('/api/mcp/tokens'),
  createToken: (body: { name: string; scopes: string[]; expires_days: number; require_approval: boolean; preset?: string; workspace_root?: string }) =>
    api<{ token: string; record: McpTokenRecord }>('/api/mcp/tokens', { method: 'POST', body: JSON.stringify(body), headers: jsonHeaders }),
  revokeToken: (id: string) => api<void>(`/api/mcp/tokens/${id}`, { method: 'DELETE' }),
  listApprovals: () => api<McpApprovalRecord[]>('/api/mcp/approvals'),
  decideApproval: (id: string, decision: 'approve' | 'approve15m' | 'deny') =>
    api<void>(`/api/mcp/approvals/${id}/${decision}`, { method: 'POST' }),
  getProfile: () => api<{ public_url?: string | null }>('/api/system/profile'),
  getPauseState: () => api<{ paused_all?: boolean }>('/api/mcp/pause'),
  setPaused: (paused_all: boolean) =>
    api<{ paused_all?: boolean }>('/api/mcp/pause', { method: 'POST', body: JSON.stringify({ paused_all }), headers: jsonHeaders }),
  createPair: (name: string, scopes: string[], preset = 'launchpad', workspaceRoot?: string) =>
    api<McpPairCode>('/api/mcp/pair', {
      method: 'POST',
      body: JSON.stringify({
        name,
        scopes,
        preset,
        ...(workspaceRoot?.trim() ? { workspace_root: workspaceRoot.trim() } : {}),
      }),
      headers: jsonHeaders,
    }),
  listSessions: () => api<McpSession[]>('/api/mcp/sessions'),
  listUndos: () => api<McpUndoSnapshot[]>('/api/mcp/undo'),
  restoreUndo: (id: string) =>
    api<McpUndoRestoreResult>(`/api/mcp/undo/${id}/restore`, { method: 'POST' }),
  getRunbook: () => api<{ content?: string }>('/api/mcp/runbook'),
  saveRunbook: (content: string) =>
    api<void>('/api/mcp/runbook', { method: 'POST', body: JSON.stringify({ content }), headers: jsonHeaders }),
};
