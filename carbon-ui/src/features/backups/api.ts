import { api } from '../../lib/api';

export interface BackupEntry {
  name: string;
  size_bytes: number;
  modified_epoch: number;
}

export interface BackupPolicy {
  id: string;
  name: string;
  target: string;
  interval: string;
  retention: number;
  destination?: string;
  last_run_epoch?: number;
}

export interface CloudDestination {
  id: string;
  name: string;
  provider: string;
  bucket_or_path: string;
  endpoint?: string;
  region?: string;
}

export interface CloudFile {
  Name?: string;
  Path?: string;
  Size?: number;
}

export interface BackupCloudResponse {
  destinations?: CloudDestination[];
  rclone_installed?: boolean;
}

export interface NamedResult {
  name?: string;
  entries?: number;
}

export interface PolicyPayload {
  name: string;
  target: string;
  interval: string;
  retention: number;
  destination: string;
}

export interface CloudDestPayload {
  name: string;
  provider: string;
  bucket_or_path: string;
  endpoint: string;
  access_key: string;
  secret_key: string;
  region: string;
}

const jsonHeaders = { 'Content-Type': 'application/json' };

export const backupsApi = {
  list: () => api<BackupEntry[]>('/api/backups'),
  create: (target: string, label: string) =>
    api<NamedResult>('/api/backups/create', { method: 'POST', body: JSON.stringify({ target, label }), headers: jsonHeaders }),
  restore: (name: string, target_dir: string) =>
    api<NamedResult>(`/api/backups/${encodeURIComponent(name)}/restore`, { method: 'POST', body: JSON.stringify({ target_dir }), headers: jsonHeaders }),
  encryptOrDecrypt: (name: string, mode: 'encrypt' | 'decrypt', passphrase: string) =>
    api<NamedResult>(`/api/backups/${encodeURIComponent(name)}/${mode}`, { method: 'POST', body: JSON.stringify({ passphrase }), headers: jsonHeaders }),
  remove: (name: string) =>
    api<void>(`/api/backups/${encodeURIComponent(name)}`, { method: 'DELETE' }),
  exportMigration: () => api<NamedResult>('/api/backups/migration/export', { method: 'POST' }),
  listPolicies: () => api<BackupPolicy[]>('/api/backups/policies'),
  createPolicy: (body: PolicyPayload) =>
    api<BackupPolicy>('/api/backups/policies', { method: 'POST', body: JSON.stringify(body), headers: jsonHeaders }),
  runPolicy: (id: string) =>
    api<NamedResult>(`/api/backups/policies/${encodeURIComponent(id)}/run`, { method: 'POST' }),
  deletePolicy: (id: string) =>
    api<void>(`/api/backups/policies/${encodeURIComponent(id)}`, { method: 'DELETE' }),
  listCloud: () => api<BackupCloudResponse>('/api/backups/cloud'),
  createCloud: (body: CloudDestPayload) =>
    api<CloudDestination>('/api/backups/cloud', { method: 'POST', body: JSON.stringify(body), headers: jsonHeaders }),
  listCloudFiles: (id: string) =>
    api<{ files?: CloudFile[] }>(`/api/backups/cloud/${encodeURIComponent(id)}/files`),
  testCloud: (id: string) =>
    api<void>(`/api/backups/cloud/${encodeURIComponent(id)}/test`, { method: 'POST' }),
  uploadToCloud: (id: string, name: string) =>
    api<void>(`/api/backups/cloud/${encodeURIComponent(id)}/upload`, { method: 'POST', body: JSON.stringify({ name }), headers: jsonHeaders }),
  downloadFromCloud: (id: string, file: string) =>
    api<void>(`/api/backups/cloud/${encodeURIComponent(id)}/download`, { method: 'POST', body: JSON.stringify({ file }), headers: jsonHeaders }),
  deleteCloud: (id: string) =>
    api<void>(`/api/backups/cloud/${encodeURIComponent(id)}`, { method: 'DELETE' }),
};
