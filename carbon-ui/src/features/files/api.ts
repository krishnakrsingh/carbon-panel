import { api } from '../../lib/api';

export interface FileEntry {
  name: string;
  full?: string;
  is_dir: boolean;
  size_bytes: number;
  modified_epoch?: number;
}

export interface TrashItem {
  id: string;
  name: string;
  original_path: string;
  deleted_epoch: number;
}

export interface DiskUsageItem {
  name: string;
  path: string;
  is_dir: boolean;
  size_bytes: number;
}

export interface DiskUsageResponse {
  path: string;
  total_bytes: number;
  items: DiskUsageItem[];
}

const jsonHeaders = { 'Content-Type': 'application/json' };

export const filesApi = {
  list: (path: string) =>
    api<{ entries?: FileEntry[] }>(`/api/files/list?path=${encodeURIComponent(path)}`),
  search: (path: string, q: string) =>
    api<{ results?: Array<string | FileEntry> } | Array<string | FileEntry>>(
      `/api/files/search?path=${encodeURIComponent(path)}&q=${encodeURIComponent(q)}`,
    ),
  read: (path: string) =>
    api<{ content?: string }>(`/api/files/read?path=${encodeURIComponent(path)}`),
  write: (path: string, content: string) =>
    api<void>('/api/files/write', { method: 'POST', body: JSON.stringify({ path, content }), headers: jsonHeaders }),
  mkdir: (path: string) =>
    api<void>('/api/files/mkdir', { method: 'POST', body: JSON.stringify({ path }), headers: jsonHeaders }),
  rename: (from: string, to: string) =>
    api<void>('/api/files/rename', { method: 'POST', body: JSON.stringify({ from, to }), headers: jsonHeaders }),
  chmod: (path: string, mode: string) =>
    api<void>('/api/files/chmod', { method: 'POST', body: JSON.stringify({ path, mode }), headers: jsonHeaders }),
  compress: (paths: string[], output: string) =>
    api<void>('/api/files/compress', { method: 'POST', body: JSON.stringify({ paths, output }), headers: jsonHeaders }),
  extract: (path: string, dest: string) =>
    api<void>('/api/files/extract', { method: 'POST', body: JSON.stringify({ path, dest }), headers: jsonHeaders }),
  bulkDelete: (paths: string[]) =>
    api<void>('/api/files/bulk-delete', { method: 'POST', body: JSON.stringify({ paths }), headers: jsonHeaders }),
  remove: (path: string) =>
    api<void>(`/api/files/delete?path=${encodeURIComponent(path)}`, { method: 'DELETE' }),
  diskUsage: (path: string) =>
    api<DiskUsageResponse>(`/api/files/disk-usage?path=${encodeURIComponent(path)}`),
  listTrash: () => api<{ items?: TrashItem[] }>('/api/files/trash'),
  emptyTrash: () => api<void>('/api/files/trash', { method: 'DELETE' }),
  restoreTrash: (id: string) =>
    api<void>(`/api/files/trash/${encodeURIComponent(id)}/restore`, { method: 'POST' }),
  deleteTrashItem: (id: string) =>
    api<void>(`/api/files/trash/${encodeURIComponent(id)}`, { method: 'DELETE' }),
};
