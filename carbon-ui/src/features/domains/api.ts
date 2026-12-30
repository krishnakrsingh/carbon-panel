import { api } from '../../lib/api';

export interface DomainProfileInfo {
  exposure_mode: 'direct' | 'tunnel';
  cloudflare_enabled: boolean;
  public_url: string | null;
  public_ip_v4: string | null;
  panel_https_configured: boolean;
  nginx_installed: boolean;
  cloudflared_installed: boolean;
  cloudflared_active: string;
  cf_configured: boolean;
}

export interface DomainSiteSummary {
  id: string;
  name: string;
  domains?: string[];
  proxy_to?: string;
  docroot?: string;
  ssl?: boolean;
}

export interface TunnelRoute {
  hostname: string;
  service: string;
}

export interface TunnelRoutesResponse {
  routes?: TunnelRoute[];
  configured?: boolean;
  cloudflared?: string;
  zone_name?: string;
}

export interface QuickTunnel {
  id: string;
  url: string;
  service: string;
}

export interface DnsRecord {
  id: string;
  type: string;
  name: string;
  content: string;
  proxied?: boolean;
}

export interface DnsCheckResult {
  matches?: boolean;
  behind_cloudflare_proxy?: boolean;
  hint?: string;
}

export interface CfZone {
  id: string;
  name: string;
  account_id?: string;
}

export interface CfDiscoverResponse {
  zones?: CfZone[];
  accounts?: Array<{ id: string }>;
}

export interface CfZoneSummary {
  configured: boolean;
  zone_id: string;
  zone_name: string;
  status: string;
  name_servers: string[];
  ssl_mode: string | null;
  dns_record_count: number;
}

const jsonHeaders = { 'Content-Type': 'application/json' };

export const domainsApi = {
  getProfile: () => api<DomainProfileInfo>('/api/system/profile'),
  enableCloudflare: () =>
    api<void>('/api/system/profile', { method: 'POST', body: JSON.stringify({ cloudflare_enabled: true }), headers: jsonHeaders }),
  listSites: () => api<{ sites?: DomainSiteSummary[] }>('/api/sites'),
  listRoutes: () => api<TunnelRoutesResponse>('/api/tunnels/routes'),
  deleteRoute: (hostname: string) =>
    api<void>(`/api/tunnels/route?hostname=${encodeURIComponent(hostname)}`, { method: 'DELETE' }),
  listQuickTunnels: () => api<QuickTunnel[]>('/api/tunnels/quick'),
  startQuickTunnel: (service: string) =>
    api<{ url: string }>('/api/tunnels/quick', { method: 'POST', body: JSON.stringify({ service }), headers: jsonHeaders }),
  stopQuickTunnel: (id: string) => api<void>(`/api/tunnels/quick/${id}`, { method: 'DELETE' }),
  listDnsRecords: () => api<{ records?: DnsRecord[] }>('/api/tunnels/dns'),
  createDnsRecord: (body: { rtype: string; name: string; content: string; proxied: boolean }) =>
    api<void>('/api/tunnels/dns', { method: 'POST', body: JSON.stringify(body), headers: jsonHeaders }),
  upsertDnsRecord: (body: { rtype: string; name: string; content: string; proxied: boolean }) =>
    api<{ ok: boolean; id: string; created: boolean }>('/api/tunnels/dns/upsert', { method: 'POST', body: JSON.stringify(body), headers: jsonHeaders }),
  deleteDnsRecord: (id: string) =>
    api<void>(`/api/tunnels/dns/${encodeURIComponent(id)}`, { method: 'DELETE' }),
  getZoneSummary: () => api<CfZoneSummary>('/api/tunnels/zone'),
  setSslMode: (mode: string) =>
    api<{ ok: boolean; ssl_mode: string }>('/api/tunnels/zone/ssl-mode', { method: 'POST', body: JSON.stringify({ mode }), headers: jsonHeaders }),
  purgeCache: (files?: string[]) =>
    api<{ ok: boolean; zone_name: string }>('/api/tunnels/zone/purge-cache', { method: 'POST', body: JSON.stringify({ files }), headers: jsonHeaders }),
  checkDns: (host: string) =>
    api<DnsCheckResult>(`/api/domains/check?host=${encodeURIComponent(host)}`),
  setPanelDomain: (domain: string, email?: string) =>
    api<{ note?: string; public_url?: string }>('/api/system/panel-domain', { method: 'POST', body: JSON.stringify({ domain, email }), headers: jsonHeaders }),
  discoverCf: (api_token: string) =>
    api<CfDiscoverResponse>('/api/tunnels/discover', { method: 'POST', body: JSON.stringify({ api_token }), headers: jsonHeaders }),
  bootstrapCf: (body: { api_token: string; account_id: string; zone_id: string; zone_name: string; tunnel_name: string; expose_panel: boolean }) =>
    api<{ zone_name?: string }>('/api/tunnels/bootstrap', { method: 'POST', body: JSON.stringify(body), headers: jsonHeaders }),
  publish: (body: Record<string, unknown>) =>
    api<{ url?: string; note?: string }>('/api/publish', { method: 'POST', body: JSON.stringify(body), headers: jsonHeaders }),
};
