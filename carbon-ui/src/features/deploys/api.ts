import { api } from '../../lib/api';

export interface DeployHistoryRun {
  status: string;
  commit_message?: string;
  note?: string;
  commit?: string;
  duration_secs?: number;
  started_epoch: number;
}

export interface DeployPipeline {
  id: string;
  name: string;
  repo_url: string;
  branch: string;
  target_type?: string;
  compose_file?: string;
  app_port: number;
  domain?: string;
  health_path?: string;
  env_vars?: string;
  auto_publish?: boolean;
  blue_green?: boolean;
  preview_enabled?: boolean;
  preview_base_domain?: string;
  last_status?: string;
  last_deploy_epoch?: number;
  last_log?: string;
  prev_image_tag?: string;
  history?: DeployHistoryRun[];
}

export interface DetectResult {
  framework: string;
  package_manager?: string;
  target_type?: string;
  port?: number;
  compose_file?: string;
  generated_dockerfile?: string;
  warnings?: string[];
}

const jsonHeaders = { 'Content-Type': 'application/json' };

export const deploysApi = {
  list: () => api<DeployPipeline[]>('/api/deploys'),
  listBranches: (url: string) =>
    api<{ branches?: string[] }>(`/api/deploys/branches?url=${encodeURIComponent(url)}`),
  detect: (repo_url: string, branch?: string) =>
    api<DetectResult>('/api/deploys/detect', { method: 'POST', body: JSON.stringify({ repo_url, branch }), headers: jsonHeaders }),
  create: (body: Record<string, unknown>) =>
    api<DeployPipeline>('/api/deploys', { method: 'POST', body: JSON.stringify(body), headers: jsonHeaders }),
  update: (id: string, body: Record<string, unknown>) =>
    api<DeployPipeline>(`/api/deploys/${id}`, { method: 'PUT', body: JSON.stringify(body), headers: jsonHeaders }),
  remove: (id: string) => api<void>(`/api/deploys/${id}`, { method: 'DELETE' }),
  triggerAsync: (id: string) => api<void>(`/api/deploys/${id}/trigger/async`, { method: 'POST' }),
  cancel: (id: string) => api<void>(`/api/deploys/${encodeURIComponent(id)}/cancel`, { method: 'POST' }),
  rollback: (id: string) => api<void>(`/api/deploys/${id}/rollback`, { method: 'POST' }),
  getDeployKey: (id: string) =>
    api<{ has_key?: boolean; public_key?: string }>(`/api/deploys/${encodeURIComponent(id)}/deploy-key`),
  generateDeployKey: (id: string) =>
    api<{ public_key?: string }>(`/api/deploys/${encodeURIComponent(id)}/deploy-key`, { method: 'POST' }),
  deleteDeployKey: (id: string) =>
    api<void>(`/api/deploys/${encodeURIComponent(id)}/deploy-key`, { method: 'DELETE' }),
  preview: (id: string, pr_number: number, action?: 'down') =>
    api<{ domain?: string }>(`/api/deploys/${encodeURIComponent(id)}/preview`, {
      method: 'POST',
      body: JSON.stringify(action ? { pr_number, action } : { pr_number }),
      headers: jsonHeaders,
    }),
};
