import { api } from '../../lib/api';

export interface McpTokenRecord {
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

export interface McpApprovalRecord {
  id: string;
  token_name: string;
  tool: string;
  detail: string;
  status: string;
  created_epoch: number;
  expires_epoch: number;
}

export interface McpInfo {
  endpoint: string;
  transport: string;
  scopes: string[];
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

export interface McpUndoSnapshot {
  id: string;
  target_path: string;
}

export interface McpPairCode {
  code: string;
  setup_command: string;
  expires_epoch: number;
}

const jsonHeaders = { 'Content-Type': 'application/json' };

export const agentsApi = {
  getInfo: () => api<McpInfo>('/api/mcp/info'),
  listTokens: () => api<McpTokenRecord[]>('/api/mcp/tokens'),
  createToken: (body: { name: string; scopes: string[]; expires_days: number; require_approval: boolean }) =>
    api<{ token: string; record: McpTokenRecord }>('/api/mcp/tokens', { method: 'POST', body: JSON.stringify(body), headers: jsonHeaders }),
  revokeToken: (id: string) => api<void>(`/api/mcp/tokens/${id}`, { method: 'DELETE' }),
  listApprovals: () => api<McpApprovalRecord[]>('/api/mcp/approvals'),
  decideApproval: (id: string, decision: 'approve' | 'approve15m' | 'deny') =>
    api<void>(`/api/mcp/approvals/${id}/${decision}`, { method: 'POST' }),
  getProfile: () => api<{ public_url?: string | null }>('/api/system/profile'),
  getPauseState: () => api<{ paused_all?: boolean }>('/api/mcp/pause'),
  setPaused: (paused_all: boolean) =>
    api<{ paused_all?: boolean }>('/api/mcp/pause', { method: 'POST', body: JSON.stringify({ paused_all }), headers: jsonHeaders }),
  createPair: (name: string, scopes: string[]) =>
    api<McpPairCode>('/api/mcp/pair', { method: 'POST', body: JSON.stringify({ name, scopes }), headers: jsonHeaders }),
  listSessions: () => api<McpSession[]>('/api/mcp/sessions'),
  listUndos: () => api<McpUndoSnapshot[]>('/api/mcp/undo'),
  restoreUndo: (id: string) => api<void>(`/api/mcp/undo/${id}/restore`, { method: 'POST' }),
  getRunbook: () => api<{ content?: string }>('/api/mcp/runbook'),
  saveRunbook: (content: string) =>
    api<void>('/api/mcp/runbook', { method: 'POST', body: JSON.stringify({ content }), headers: jsonHeaders }),
};
