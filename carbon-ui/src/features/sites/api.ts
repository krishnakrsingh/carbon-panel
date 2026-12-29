import { api } from '../../lib/api';

export interface SiteRedirect {
  from: string;
  to: string;
  code: number;
}

export interface SiteProxyRule {
  path: string;
  upstream: string;
  websocket: boolean;
}

export interface SiteRecord {
  id: string;
  name: string;
  domains?: string[];
  docroot?: string;
  proxy_to?: string;
  ssl?: boolean;
  enabled?: boolean;
  redirects?: SiteRedirect[];
  proxy_rules?: SiteProxyRule[];
  force_https?: boolean;
  hsts?: boolean;
  cors_origin?: string;
  gzip?: boolean;
  spa_fallback?: boolean;
  basic_auth_user?: string;
  websocket?: boolean;
  max_body_mb?: number;
  proxy_timeout_secs?: number;
}

export interface SitesResponse {
  sites?: SiteRecord[];
  nginx_installed?: boolean;
  nginx_dir?: string;
}

export interface SiteConfigView {
  id?: string;
  file?: string;
  dir?: string;
  config?: string;
  error?: string;
}

export interface CertRecord {
  id: string;
  name: string;
  acme?: boolean;
  domains?: string[];
  cert_path?: string;
  expiry_epoch: number;
  fingerprint_sha256?: string;
}

export interface AcmeAccount {
  email?: string;
  staging?: boolean;
}

export interface WordPressSite {
  domain: string;
  ssl?: boolean;
  site_present?: boolean;
  stack?: string;
  port?: number;
  admin_user?: string;
  created_epoch: number;
  wp_admin_url?: string;
}

export interface SiteAnalytics {
  requests?: number;
  bytes_sent?: number;
  status_4xx?: number;
  status_5xx?: number;
  bot_requests?: number;
  top_paths?: Array<[string, number]>;
  top_ips?: Array<[string, number]>;
}

export interface SiteLogs {
  access?: string[];
  error?: string[];
}

export interface RenewResult {
  renewed?: number;
  results?: Array<{ ok?: boolean; error?: string }>;
}

export interface ActionNote {
  note?: string;
  message?: string;
  ok?: boolean;
  url?: string;
  warning?: string;
  site?: { id?: string };
  id?: string;
  applied?: { ok?: boolean };
}

const jsonHeaders = { 'Content-Type': 'application/json' };

export const sitesApi = {
  list: () => api<SitesResponse>('/api/sites'),
  create: (body: Record<string, unknown>) =>
    api<ActionNote>('/api/sites', { method: 'POST', body: JSON.stringify(body), headers: jsonHeaders }),
  action: (id: string, action: string) =>
    api<ActionNote>(`/api/sites/${encodeURIComponent(id)}/${action}`, { method: 'POST' }),
  getConfig: (id: string) =>
    api<SiteConfigView>(`/api/sites/${encodeURIComponent(id)}/config`),
  saveConfig: (id: string, config: string) =>
    api<ActionNote>(`/api/sites/${encodeURIComponent(id)}/config`, { method: 'PUT', body: JSON.stringify({ config }), headers: jsonHeaders }),
  saveRules: (id: string, body: Record<string, unknown>) =>
    api<void>(`/api/sites/${id}/rules`, { method: 'PUT', body: JSON.stringify(body), headers: jsonHeaders }),
  saveOptions: (id: string, body: Record<string, unknown>) =>
    api<void>(`/api/sites/${id}/options`, { method: 'PUT', body: JSON.stringify(body), headers: jsonHeaders }),
  getAnalytics: (name: string) =>
    api<{ analytics?: SiteAnalytics }>(`/api/sites/${encodeURIComponent(name)}/analytics`),
  getLogs: (name: string) =>
    api<SiteLogs>(`/api/sites/${encodeURIComponent(name)}/logs`),
  listCerts: () => api<CertRecord[]>('/api/certs'),
  uploadCert: (body: { name: string; cert_pem: string; key_pem: string }) =>
    api<void>('/api/certs', { method: 'POST', body: JSON.stringify(body), headers: jsonHeaders }),
  deleteCert: (id: string) =>
    api<void>(`/api/certs/${encodeURIComponent(id)}`, { method: 'DELETE' }),
  getAcmeAccount: () => api<AcmeAccount>('/api/certs/acme/account'),
  saveAcmeAccount: (email: string, staging: boolean) =>
    api<void>('/api/certs/acme/account', { method: 'POST', body: JSON.stringify({ email, staging }), headers: jsonHeaders }),
  issueAcme: (body: { domains: string[]; challenge: string; staging?: boolean; site_id?: string }) =>
    api<ActionNote>('/api/certs/acme/issue', { method: 'POST', body: JSON.stringify(body), headers: jsonHeaders }),
  renewAcme: (id?: string) =>
    api<RenewResult>('/api/certs/acme/renew', { method: 'POST', body: JSON.stringify(id ? { id } : {}), headers: jsonHeaders }),
  listWordPress: () => api<{ sites?: WordPressSite[] }>('/api/wordpress'),
  provisionWordPress: (body: Record<string, unknown>) =>
    api<ActionNote>('/api/wordpress/provision', { method: 'POST', body: JSON.stringify(body), headers: jsonHeaders }),
  setWordPressMaintenance: (domain: string, enabled: boolean) =>
    api<void>(`/api/wordpress/${encodeURIComponent(domain)}/maintenance`, { method: 'POST', body: JSON.stringify({ enabled }), headers: jsonHeaders }),
  updateWordPressCore: (domain: string) =>
    api<void>(`/api/wordpress/${encodeURIComponent(domain)}/update-core`, { method: 'POST' }),
  deleteWordPress: (domain: string) =>
    api<void>(`/api/wordpress/${encodeURIComponent(domain)}`, { method: 'DELETE' }),
};
