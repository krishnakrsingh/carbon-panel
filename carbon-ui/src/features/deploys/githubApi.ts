import { api } from '../../lib/api';

export interface GitHubStatus {
  connected: boolean;
  username: string | null;
  avatar_url: string | null;
  auth_kind: string | null;
  connected_epoch: number | null;
  has_token: boolean;
}

export interface GitHubRepo {
  full_name: string;
  name: string;
  clone_url: string;
  default_branch: string;
  private: boolean;
  description: string | null;
  language: string | null;
  updated_at: string | null;
  html_url: string | null;
}

export interface GitHubDeviceStart {
  device_code: string;
  user_code: string;
  verification_uri: string;
  expires_in: number;
  interval?: number;
}

export interface GitHubDevicePoll {
  connected: boolean;
  status?: GitHubStatus;
  description?: string;
}

export interface GitHubAppManifest {
  action_url: string;
  manifest_json: string;
  state: string;
  app_name: string;
}

export interface GitHubAppStatus {
  configured: boolean;
  app_id?: number;
  slug?: string;
  name?: string;
  html_url?: string;
  installation_id?: number | null;
  account_login?: string | null;
  install_url?: string;
}

const jsonHeaders = { 'Content-Type': 'application/json' };

export const githubApi = {
  getStatus: () => api<GitHubStatus>('/api/github/status'),
  getAppStatus: () => api<GitHubAppStatus>('/api/github/app/status'),
  getAppManifest: () => api<GitHubAppManifest>('/api/github/app/manifest'),
  refreshAppToken: () => api<GitHubStatus>('/api/github/app/refresh', { method: 'POST' }),
  connectPat: (access_token: string) =>
    api<GitHubStatus>('/api/github/connect', {
      method: 'POST',
      body: JSON.stringify({ access_token }),
      headers: jsonHeaders,
    }),
  deviceStart: (client_id: string) =>
    api<GitHubDeviceStart>('/api/github/device/start', {
      method: 'POST',
      body: JSON.stringify({ client_id }),
      headers: jsonHeaders,
    }),
  devicePoll: (client_id: string, device_code: string) =>
    api<GitHubDevicePoll>('/api/github/device/poll', {
      method: 'POST',
      body: JSON.stringify({ client_id, device_code }),
      headers: jsonHeaders,
    }),
  disconnect: () => api<{ connected: boolean }>('/api/github/connect', { method: 'DELETE' }),
  listRepos: (q = '', per_page = 50) =>
    api<{ repos: GitHubRepo[] }>(
      `/api/github/repos?q=${encodeURIComponent(q)}&per_page=${per_page}`,
    ),
  listBranches: (owner: string, repo: string) =>
    api<{ branches: string[] }>(
      `/api/github/repos/${encodeURIComponent(owner)}/${encodeURIComponent(repo)}/branches`,
    ),
  attachWebhook: (pipelineId: string) =>
    api<{ ok: boolean; hook_id: number; created: boolean }>(
      `/api/deploys/${encodeURIComponent(pipelineId)}/github-webhook`,
      { method: 'POST' },
    ),
};
