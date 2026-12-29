import { api } from '../../lib/api';

export interface ProcessItem {
  pid: number;
  comm: string;
  user: string;
  cpu: number;
  rss_kb: number;
  etime: string;
  args: string;
  protected?: boolean;
}

export interface ProcessesResponse {
  processes?: ProcessItem[];
  total?: number;
}

export interface JournalEntry {
  ts_ms?: number;
  unit: string;
  priority: number;
  message: string;
}

export interface JournalResponse {
  entries?: JournalEntry[];
}

export interface ServiceItem {
  name: string;
  active: string;
  enabled: string;
}

export interface PackageItem {
  name: string;
  version: string;
  arch: string;
}

export interface PackagesInstalledResponse {
  packages?: PackageItem[];
  total?: number;
}

export interface PackageUpdatesResponse {
  updates?: string[];
}

export interface ListeningPort {
  proto: string;
  port: string | number;
  local: string;
  state: string;
  process?: string;
}

export interface FirewallStatus {
  service_status?: string;
  rules?: string;
  note?: string;
  engine?: string;
}

export interface FirewallPreset {
  id: string;
  label: string;
  direction?: string;
  protocol?: string;
  port: number;
  target?: 'ACCEPT' | 'DROP' | 'REJECT';
}

export interface FirewallRulePayload {
  action: string;
  protocol: string;
  port: number;
  source?: string;
  direction: string;
  target: 'ACCEPT' | 'DROP' | 'REJECT';
  dry_run: boolean;
}

export interface FirewallRuleResult {
  command?: string[];
}

export interface NetworkInterfaceItem {
  name: string;
  state: string;
  addrs?: string;
}

export interface WifiNetworkItem {
  ssid: string;
  signal: number;
  security: string;
  active?: boolean;
}

export interface WifiInfo {
  interfaces?: NetworkInterfaceItem[];
  networks?: WifiNetworkItem[];
  arduino_cli?: string;
  usb_devices?: string[];
}

export const hostApi = {
  listProcesses: (q: string, sort: string, limit = 120) =>
    api<ProcessesResponse>(`/api/processes?q=${encodeURIComponent(q)}&sort=${sort}&limit=${limit}`),
  signalProcess: (pid: number, signal: string) =>
    api<void>(`/api/processes/${pid}/signal`, { method: 'POST', body: JSON.stringify({ signal }), headers: { 'Content-Type': 'application/json' } }),
  listJournalUnits: () => api<string[]>('/api/logs/units'),
  getJournal: (params: URLSearchParams) => api<JournalResponse>(`/api/logs/journal?${params}`),
  listServices: () => api<ServiceItem[]>('/api/services'),
  serviceAction: (name: string, action: string) =>
    api<void>(`/api/services/${encodeURIComponent(name)}/${encodeURIComponent(action)}`, { method: 'POST' }),
  listPackageUpdates: () => api<PackageUpdatesResponse>('/api/packages/updates'),
  listInstalledPackages: (q: string, limit = 100) =>
    api<PackagesInstalledResponse>(`/api/packages/installed?q=${encodeURIComponent(q)}&limit=${limit}`),
  refreshPackages: () => api<void>('/api/packages/refresh', { method: 'POST' }),
  installPackage: (name: string) =>
    api<void>('/api/packages/install', { method: 'POST', body: JSON.stringify({ name }), headers: { 'Content-Type': 'application/json' } }),
  removePackage: (name: string) =>
    api<void>('/api/packages/remove', { method: 'POST', body: JSON.stringify({ name }), headers: { 'Content-Type': 'application/json' } }),
  systemPower: (action: 'reboot' | 'poweroff') =>
    api<void>('/api/system/power', { method: 'POST', body: JSON.stringify({ action }), headers: { 'Content-Type': 'application/json' } }),
  listPorts: () => api<ListeningPort[]>('/api/network/ports'),
  getFirewall: () => api<FirewallStatus>('/api/network/firewall'),
  getFirewallPresets: () => api<{ presets?: FirewallPreset[] }>('/api/network/firewall/presets'),
  applyFirewallRule: (body: FirewallRulePayload) =>
    api<FirewallRuleResult>('/api/network/firewall/rule', { method: 'POST', body: JSON.stringify(body), headers: { 'Content-Type': 'application/json' } }),
  getWifiInfo: () => api<WifiInfo>('/api/network/wifi'),
};
