import { api } from '../../lib/api';

export interface ActivityEvent {
  ts: number;
  action: string;
  detail: string;
  status: string;
  actor?: string;
  seq?: number;
  prev?: string;
  hash?: string;
}

export interface ActivityVerifyResult {
  valid?: boolean;
  ok?: boolean;
  checked?: number;
  total?: number;
  broken_seq?: number | null;
  first_break?: number | null;
  error?: string | null;
  message?: string | null;
}

export interface MonitorItem {
  id: string;
  name: string;
  kind: string;
  target: string;
  interval_secs: number;
  public?: boolean;
  last_status?: string;
  uptime_pct?: number;
  last_latency_ms?: number;
  last_checked_epoch?: number;
  recent_ok?: boolean[];
}

export interface MonitorPayload {
  name: string;
  kind: string;
  target: string;
  interval_secs: number;
  public: boolean;
}

export interface StatusPageConfig {
  title: string;
  accent_color: string;
  banner: string;
}

export interface TelemetryHistoryPoint {
  ts: number;
  cpu: number;
  mem_total_kb: number;
  mem_used_kb: number;
  rx: number;
  tx: number;
}

export interface OverviewProfile {
  exposure_mode?: string;
  onboarding_done?: boolean;
  cf_configured?: boolean;
  panel_https_configured?: boolean;
}

export interface OverviewContainer {
  State?: string;
}

export interface OverviewService {
  name: string;
  active: string;
}

export interface OverviewProcess {
  pid: number;
  comm: string;
  user?: string;
  cpu: number;
  rss_kb: number;
}

export const observabilityApi = {
  listActivity: () => api<ActivityEvent[]>('/api/activity'),
  verifyActivity: () => api<ActivityVerifyResult>('/api/activity/verify'),
  listMonitors: () => api<{ monitors?: MonitorItem[] }>('/api/monitors'),
  createMonitor: (body: MonitorPayload) =>
    api<MonitorItem>('/api/monitors', { method: 'POST', body: JSON.stringify(body), headers: { 'Content-Type': 'application/json' } }),
  updateMonitor: (id: string, body: MonitorPayload) =>
    api<MonitorItem>(`/api/monitors/${encodeURIComponent(id)}`, { method: 'PUT', body: JSON.stringify(body), headers: { 'Content-Type': 'application/json' } }),
  checkMonitor: (id: string) =>
    api<void>(`/api/monitors/${encodeURIComponent(id)}/check`, { method: 'POST' }),
  deleteMonitor: (id: string) =>
    api<void>(`/api/monitors/${encodeURIComponent(id)}`, { method: 'DELETE' }),
  getStatusConfig: () => api<StatusPageConfig>('/api/monitors/status-config'),
  saveStatusConfig: (body: StatusPageConfig) =>
    api<void>('/api/monitors/status-config', { method: 'PUT', body: JSON.stringify(body), headers: { 'Content-Type': 'application/json' } }),
  getTelemetryHistory: (hours: number, maxPoints = 300) =>
    api<{ points?: TelemetryHistoryPoint[] }>(`/api/telemetry/history?hours=${hours}&max_points=${maxPoints}`),
  getProfile: () => api<OverviewProfile>('/api/system/profile'),
  dismissOnboarding: () =>
    api<void>('/api/system/profile', { method: 'POST', body: JSON.stringify({ onboarding_done: true }), headers: { 'Content-Type': 'application/json' } }),
  listMcpTokens: () => api<Array<{ active?: boolean }>>('/api/mcp/tokens'),
  listDeploys: () => api<unknown[]>('/api/deploys'),
  listSites: () => api<{ sites?: unknown[] }>('/api/sites'),
  listContainers: () => api<OverviewContainer[]>('/api/docker/containers'),
  listServices: () => api<OverviewService[]>('/api/services'),
  listTopProcesses: () => api<{ processes?: OverviewProcess[] }>('/api/processes?sort=cpu&limit=5'),
};
