import { api } from '../../lib/api';

export interface ExposureProfile {
  exposure_mode: 'direct' | 'tunnel';
  cloudflare_enabled: boolean;
  public_url: string;
}

export interface CloudflareConfig {
  account_id: string;
  zone_id: string;
  zone_name: string;
  tunnel_id: string;
  api_token: string;
  has_token: boolean;
}

export interface LogRotationPolicy {
  max_size: string;
  max_file: number;
}

export interface TotpPending {
  secret: string;
  otpauth_uri: string;
}

export interface AccessConfig {
  ip_allowlist?: string[];
  bind?: string;
  peer_ip?: string;
}

export interface SessionRecord {
  id: string;
  username: string;
  ip: string;
  user_agent: string;
  created_epoch: number;
}

export interface NotificationSettings {
  webhook_url: string;
  telegram_chat_id: string;
  has_telegram_token: boolean;
  discord_webhook_url: string;
  slack_webhook_url: string;
  gotify_url: string;
  has_gotify_token: boolean;
  ntfy_url: string;
  has_ntfy_token: boolean;
  events: string[];
}

export interface NotificationItem {
  id: string;
  title: string;
  detail: string;
  read?: boolean;
}

export interface SshKeyItem {
  fingerprint: string;
  key_type: string;
  comment: string;
  key: string;
}

export interface HostInfo {
  hostname: string;
  timezone: string;
}

export interface DoctorCheck {
  id: string;
  label: string;
  detail: string;
  hint?: string;
  status: string;
}

export interface DoctorReport {
  checks?: DoctorCheck[];
  summary?: { ok?: number; warn?: number; err?: number; info?: number };
}

export interface RemoteHost {
  id: string;
  name: string;
  url: string;
}

const jsonHeaders = { 'Content-Type': 'application/json' };
const postJson = <T = void>(url: string, body: unknown) =>
  api<T>(url, { method: 'POST', body: JSON.stringify(body), headers: jsonHeaders });

export const settingsApi = {
  getProfile: () => api<Partial<ExposureProfile>>('/api/system/profile'),
  saveProfile: (body: ExposureProfile) => postJson('/api/system/profile', body),
  updatePassword: (current_password: string, new_password: string) =>
    postJson('/api/auth/password', { current_password, new_password }),
  getCloudflareConfig: () => api<Partial<CloudflareConfig>>('/api/tunnels/config'),
  saveCloudflareConfig: (body: CloudflareConfig) => postJson('/api/tunnels/config', body),
  testCloudflare: () => api<{ tunnel_name?: string }>('/api/tunnels/test', { method: 'POST' }),
  getLogRotation: () => api<{ policy?: LogRotationPolicy | null }>('/api/docker/log-rotation'),
  saveLogRotation: (body: LogRotationPolicy) =>
    postJson<{ policy: LogRotationPolicy }>('/api/docker/log-rotation', body),
  getTotpStatus: () => api<{ enabled?: boolean }>('/api/auth/totp'),
  setupTotp: () => api<TotpPending>('/api/auth/totp/setup', { method: 'POST' }),
  enableTotp: (code: string) => postJson<{ recovery_codes?: string[] }>('/api/auth/totp/enable', { code }),
  disableTotp: (password: string, code: string) => postJson('/api/auth/totp/disable', { password, code }),
  getAccess: () => api<AccessConfig>('/api/auth/access'),
  saveAccess: (ip_allowlist: string[], bind: string) =>
    postJson<{ restart_required?: boolean }>('/api/auth/access', { ip_allowlist, bind }),
  listSessions: () => api<{ sessions?: SessionRecord[] }>('/api/auth/sessions'),
  revokeSession: (id: string) => api<void>(`/api/auth/sessions/${encodeURIComponent(id)}`, { method: 'DELETE' }),
  getNotificationSettings: () => api<Partial<NotificationSettings>>('/api/notifications/settings'),
  saveNotificationSettings: (body: Record<string, unknown>) => postJson('/api/notifications/settings', body),
  listNotifications: () => api<NotificationItem[]>('/api/notifications'),
  markNotificationRead: (id: string) =>
    api<void>(`/api/notifications/${encodeURIComponent(id)}/read`, { method: 'POST' }),
  checkNotifications: () => api<{ created?: number }>('/api/notifications/check', { method: 'POST' }),
  testNotifications: () => api<{ sent_via?: string[] }>('/api/notifications/test', { method: 'POST' }),
  listSshKeys: () => api<SshKeyItem[]>('/api/ssh-keys'),
  addSshKey: (key_line: string) => postJson<{ keys?: SshKeyItem[] }>('/api/ssh-keys', { key_line }),
  removeSshKey: (key_blob: string) => postJson<{ keys?: SshKeyItem[] }>('/api/ssh-keys/remove', { key_blob }),
  getHostInfo: () => api<HostInfo>('/api/system/host'),
  setHostname: (hostname: string) => postJson('/api/system/hostname', { hostname }),
  setTimezone: (timezone: string) => postJson('/api/system/timezone', { timezone }),
  runDoctor: () => api<DoctorReport>('/api/system/doctor'),
  listHosts: () => api<{ hosts?: RemoteHost[] }>('/api/hosts'),
  addHost: (body: { name: string; url: string; token: string }) => postJson('/api/hosts', body),
  removeHost: (id: string) => api<void>(`/api/hosts/${encodeURIComponent(id)}`, { method: 'DELETE' }),
};
