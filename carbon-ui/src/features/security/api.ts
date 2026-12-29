import { api } from '../../lib/api';

export interface AuditFinding {
  id: string;
  label: string;
  detail: string;
  remediation: string;
  severity: string;
  fixable?: boolean;
}

export interface SecurityAudit {
  score: number;
  grade: string;
  findings?: AuditFinding[];
}

export interface WafConfig {
  enabled: boolean;
  block_sqli_xss: boolean;
  block_bad_bots: boolean;
  block_dotfiles: boolean;
  block_xmlrpc: boolean;
  hotlink_protection: boolean;
  rate_limit_rps: number;
  rate_limit_burst: number;
  conn_limit_per_ip: number;
  [key: string]: boolean | number;
}

export interface WafHit {
  status: number;
  ip: string;
  method: string;
  uri: string;
}

export interface WafHitsResponse {
  hits: WafHit[];
  top_ips: Array<[string, number]>;
}

export interface PanelBan {
  ip: string;
  reason?: string;
}

export interface Fail2banStatus {
  fail2ban_available?: boolean;
  jails?: string[];
  panel_bans?: PanelBan[];
}

export interface TamperWatch {
  id: string;
  path: string;
  locked: boolean;
  file_count: number;
  last_scan_epoch: number;
  last_changes?: string[];
}

export interface SshStatus {
  authorized_keys_count?: number;
}

export interface SshHardeningPayload {
  password_auth: boolean;
  permit_root_login: string;
  port: number;
  max_auth_tries: number;
}

export interface VpnPeer {
  name: string;
  ip: string;
  online: boolean;
}

export interface VpnStatus {
  tailscale?: {
    installed?: boolean;
    connected?: boolean;
    backend_state?: string;
    ip?: string;
    dns_name?: string;
    auth_url?: string;
    peers?: VpnPeer[];
  };
  wireguard?: {
    installed?: boolean;
    interfaces?: string[];
    raw_summary?: string;
  };
}

export interface MessageResult {
  message?: string;
  output?: string;
  change_count?: number;
}

const jsonHeaders = { 'Content-Type': 'application/json' };

export const securityApi = {
  getAudit: () => api<SecurityAudit>('/api/security/audit'),
  fixAuditFinding: (id: string) =>
    api<MessageResult>(`/api/security/audit/fix/${encodeURIComponent(id)}`, { method: 'POST' }),
  getWaf: () => api<{ config: WafConfig }>('/api/security/waf'),
  saveWaf: (body: WafConfig) =>
    api<MessageResult>('/api/security/waf', { method: 'POST', body: JSON.stringify(body), headers: jsonHeaders }),
  getWafHits: () => api<WafHitsResponse>('/api/security/waf/hits'),
  blockWafIp: (ip: string) =>
    api<void>('/api/security/waf/block', { method: 'POST', body: JSON.stringify({ ip }), headers: jsonHeaders }),
  getFail2ban: () => api<Fail2banStatus>('/api/security/fail2ban'),
  banIp: (ip: string) =>
    api<void>('/api/security/fail2ban/ban', { method: 'POST', body: JSON.stringify({ ip }), headers: jsonHeaders }),
  unbanIp: (ip: string) =>
    api<void>(`/api/security/fail2ban/ban/${encodeURIComponent(ip)}`, { method: 'DELETE' }),
  listTamperWatches: () => api<{ watches?: TamperWatch[] }>('/api/security/tamper'),
  addTamperWatch: (path: string) =>
    api<void>('/api/security/tamper', { method: 'POST', body: JSON.stringify({ path }), headers: jsonHeaders }),
  scanTamperWatch: (id: string) =>
    api<MessageResult>(`/api/security/tamper/${encodeURIComponent(id)}/scan`, { method: 'POST' }),
  lockTamperWatch: (id: string, locked: boolean) =>
    api<void>(`/api/security/tamper/${encodeURIComponent(id)}/lock`, { method: 'POST', body: JSON.stringify({ locked }), headers: jsonHeaders }),
  deleteTamperWatch: (id: string) =>
    api<void>(`/api/security/tamper/${encodeURIComponent(id)}`, { method: 'DELETE' }),
  getSsh: () => api<SshStatus>('/api/security/ssh'),
  applySsh: (body: SshHardeningPayload) =>
    api<void>('/api/security/ssh', { method: 'POST', body: JSON.stringify(body), headers: jsonHeaders }),
  getVpnStatus: () => api<VpnStatus>('/api/vpn/status'),
  tailscaleUp: () => api<MessageResult>('/api/vpn/tailscale/up', { method: 'POST' }),
  tailscaleDown: () => api<void>('/api/vpn/tailscale/down', { method: 'POST' }),
};
