import { api } from '../../lib/api';

export interface ContainerPort {
  PublicPort?: number;
  PrivatePort?: number;
}

export interface ContainerItem {
  Id: string;
  Names?: string[];
  Image?: string;
  State?: string;
  Ports?: ContainerPort[];
}

export interface StackItem {
  name: string;
  path: string;
  yaml: string;
  env_keys?: string[];
}

export interface ImageItem {
  Id: string;
  RepoTags?: string[];
  Size?: number;
}

export interface RegistryItem {
  id: string;
  name: string;
  server: string;
  username: string;
}

export interface DockerDf {
  Images?: unknown[];
  Containers?: unknown[];
  Volumes?: unknown[];
  BuildCache?: unknown[];
}

export interface VolumeItem {
  Name: string;
  Driver: string;
}

export interface NetworkItem {
  Id: string;
  Name: string;
  Driver: string;
  Scope: string;
}

export interface ContainerInspect {
  image?: string;
  state?: string;
  restart_policy?: string;
  env?: string[];
}

export interface ContainerStats {
  cpu_percent: number;
  mem_usage_bytes: number;
  mem_limit_bytes: number;
  pids?: number;
}

export interface ContainerUpdateEntry {
  id: string;
  update_available?: boolean;
}

export interface ContainerUpgradeResult {
  recreated?: boolean;
  note?: string;
}

const jsonHeaders = { 'Content-Type': 'application/json' };

export const containersApi = {
  listContainers: () => api<ContainerItem[]>('/api/docker/containers'),
  listStacks: () => api<StackItem[]>('/api/docker/stacks'),
  listImages: () => api<ImageItem[]>('/api/docker/images'),
  listRegistries: () => api<RegistryItem[]>('/api/docker/registries'),
  getDf: () => api<DockerDf>('/api/docker/system/df'),
  listVolumes: () => api<VolumeItem[] | { Volumes?: VolumeItem[] }>('/api/docker/volumes'),
  listNetworks: () => api<NetworkItem[]>('/api/docker/networks'),
  inspect: (id: string) => api<ContainerInspect>(`/api/docker/containers/${id}/inspect`),
  stats: (id: string) => api<ContainerStats>(`/api/docker/containers/${id}/stats`),
  action: (id: string, action: string) => api<void>(`/api/docker/containers/${id}/${action}`, { method: 'POST' }),
  createContainer: (body: Record<string, unknown>) =>
    api<void>('/api/docker/containers/create', { method: 'POST', body: JSON.stringify(body), headers: jsonHeaders }),
  updateLimits: (id: string, body: Record<string, unknown>) =>
    api<void>(`/api/docker/containers/${id}/update`, { method: 'POST', body: JSON.stringify(body), headers: jsonHeaders }),
  checkUpdates: () => api<{ updates?: ContainerUpdateEntry[] }>('/api/docker/containers/updates'),
  upgradeContainer: (id: string) =>
    api<ContainerUpgradeResult>(`/api/docker/containers/${id}/upgrade`, { method: 'POST' }),
  stackAction: (name: string, action: string) =>
    api<void>(`/api/docker/stacks/${encodeURIComponent(name)}/${action}`, { method: 'POST' }),
  deleteStack: (name: string) =>
    api<void>(`/api/docker/stacks/${encodeURIComponent(name)}`, { method: 'DELETE' }),
  setStackEnv: (name: string, env: string) =>
    api<void>(`/api/docker/stacks/${encodeURIComponent(name)}/env`, { method: 'POST', body: JSON.stringify({ env }), headers: jsonHeaders }),
  publishStack: (name: string, domain: string, port: number) =>
    api<void>(`/api/docker/stacks/${encodeURIComponent(name)}/publish`, { method: 'POST', body: JSON.stringify({ domain, port }), headers: jsonHeaders }),
  updateStackYaml: (name: string, yaml: string, redeploy: boolean) =>
    api<void>(`/api/docker/stacks/${encodeURIComponent(name)}/yaml`, { method: 'PUT', body: JSON.stringify({ yaml, redeploy }), headers: jsonHeaders }),
  deployCompose: (name: string, yaml: string) =>
    api<void>('/api/docker/compose/deploy', { method: 'POST', body: JSON.stringify({ name, yaml }), headers: jsonHeaders }),
  addRegistry: (body: { name: string; server: string; username: string; password: string }) =>
    api<void>('/api/docker/registries', { method: 'POST', body: JSON.stringify(body), headers: jsonHeaders }),
  deleteRegistry: (id: string) =>
    api<void>(`/api/docker/registries/${encodeURIComponent(id)}`, { method: 'DELETE' }),
  pullImage: (image: string) =>
    api<void>('/api/docker/images/pull', { method: 'POST', body: JSON.stringify({ image }), headers: jsonHeaders }),
  pruneImages: () => api<void>('/api/docker/images/prune', { method: 'POST' }),
  deleteImage: (id: string) => api<void>(`/api/docker/images/${encodeURIComponent(id)}`, { method: 'DELETE' }),
  deleteVolume: (name: string) => api<void>(`/api/docker/volumes/${encodeURIComponent(name)}`, { method: 'DELETE' }),
  deleteNetwork: (id: string) => api<void>(`/api/docker/networks/${encodeURIComponent(id)}`, { method: 'DELETE' }),
};
