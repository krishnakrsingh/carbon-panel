import { ApiError } from '../shared/api/errors';

export { ApiError };

export interface TelemetrySnapshot {
  hostname: string;
  os_name: string;
  kernel: string;
  arch: string;
  uptime_secs: number;
  load: { one: number; five: number; fifteen: number };
  cpu_percent: number;
  cpu_cores: number;
  memory: { total_kb: number; available_kb: number; used_kb: number; swap_total_kb: number; swap_free_kb: number };
  disks: { mount: string; total_bytes: number; used_bytes: number; free_bytes: number }[];
  net_rx_bytes: number;
  net_tx_bytes: number;
  cpu_freq_khz?: number;
  cpu_temp_mc?: number;
  wireless_iface?: string;
  reboot_required?: boolean;
}

export interface EnvField {
  key: string;
  label: string;
  kind: 'secret' | 'text' | 'port' | 'domain' | 'bool' | string;
  default: string;
  required: boolean;
  help: string;
}

export interface StackTemplate {
  id: string;
  name: string;
  category: string;
  description: string;
  port: string;
  color: string;
  yaml: string;
  env_schema?: EnvField[];
  custom?: boolean;
  source_url?: string;
}

export interface ToastItem {
  id: number;
  message: string;
  kind: 'ok' | 'err' | 'warn';
}

export type PageId =
  | 'overview'
  | 'sites'
  | 'apps'
  | 'containers'
  | 'databases'
  | 'deploys'
  | 'tunnels'
  | 'monitors'
  | 'security'
  | 'processes'
  | 'logs'
  | 'firewall'
  | 'services'
  | 'packages'
  | 'files'
  | 'backups'
  | 'recovery'
  | 'terminal'
  | 'cron'
  | 'hardware'
  | 'activity'
  | 'agents'
  | 'settings';

let onAuthExpired: (() => void) | null = null;
export function setAuthExpiredHandler(fn: () => void) {
  onAuthExpired = fn;
}

export async function api<T = any>(url: string, opts: RequestInit = {}): Promise<T> {
  const headers: Record<string, string> = { ...(opts.headers as Record<string, string> || {}) };
  headers['X-Carbon-Request'] = '1';
  let body = opts.body;
  if (body && typeof body === 'object' && !(body instanceof Blob) && !(body instanceof File) && !(body instanceof ArrayBuffer)) {
    headers['Content-Type'] = 'application/json';
    body = JSON.stringify(body);
  }
  const res = await fetch(url, { credentials: 'same-origin', ...opts, headers, body });
  if (res.status === 401 && !url.includes('/api/auth/login') && !url.includes('/api/auth/me')) {
    onAuthExpired?.();
    throw new Error('Session expired');
  }
  const ct = res.headers.get('content-type') || '';
  const data = ct.includes('application/json') ? await res.json() : await res.text();
  if (!res.ok) {
    const msg =
      (data && typeof data === 'object' && ('error' in data || 'message' in data)
        ? String((data as { error?: unknown; message?: unknown }).error ?? (data as { message?: unknown }).message)
        : '') ||
      (typeof data === 'string' && data) ||
      `HTTP ${res.status}`;
    throw new ApiError(msg, res.status, data);
  }
  return data as T;
}

export function errMsg(err: unknown, fallback = 'Request failed'): string {
  if (err instanceof Error && err.message) return err.message;
  if (typeof err === 'string' && err) return err;
  return fallback;
}

export function fmtBytes(b: number): string {
  if (!Number.isFinite(b) || b <= 0) return '0 B';
  const u = ['B', 'KB', 'MB', 'GB', 'TB'];
  const i = Math.min(Math.floor(Math.log(b) / Math.log(1024)), u.length - 1);
  return `${(b / Math.pow(1024, i)).toFixed(i === 0 ? 0 : 1)} ${u[i]}`;
}

export function fmtUptime(secs: number): string {
  const s = Math.floor(secs || 0);
  const d = Math.floor(s / 86400);
  const h = Math.floor((s % 86400) / 3600);
  const m = Math.floor((s % 3600) / 60);
  if (d > 0) return `${d}d ${h}h`;
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}

export function fmtTime(epoch: number): string {
  if (!epoch) return '—';
  return new Date(epoch * 1000).toLocaleString();
}
