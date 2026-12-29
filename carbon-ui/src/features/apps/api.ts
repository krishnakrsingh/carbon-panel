import { api, type StackTemplate } from '../../lib/api';

export interface AppContainerSummary {
  Names?: string[];
  Ports?: Array<{ PublicPort?: number }>;
}

export interface CustomTemplatePayload {
  name: string;
  category: string;
  port: string;
  description: string;
  source_url: string;
  yaml: string;
}

const jsonHeaders = { 'Content-Type': 'application/json' };

export const appsApi = {
  listTemplates: () => api<StackTemplate[]>('/api/docker/templates'),
  listContainers: () => api<AppContainerSummary[]>('/api/docker/containers'),
  listPorts: () => api<Array<{ port: string }>>('/api/network/ports'),
  setStackEnv: (name: string, env: string) =>
    api<void>(`/api/docker/stacks/${encodeURIComponent(name)}/env`, { method: 'POST', body: JSON.stringify({ env }), headers: jsonHeaders }),
  deployCompose: (name: string, yaml: string) =>
    api<void>('/api/docker/compose/deploy', { method: 'POST', body: JSON.stringify({ name, yaml }), headers: jsonHeaders }),
  publishTunnel: (subdomain: string, service: string, protect_access: boolean) =>
    api<void>('/api/tunnels/publish', { method: 'POST', body: JSON.stringify({ subdomain, service, protect_access }), headers: jsonHeaders }),
  createCustomTemplate: (body: CustomTemplatePayload) =>
    api<StackTemplate>('/api/docker/templates/custom', { method: 'POST', body: JSON.stringify(body), headers: jsonHeaders }),
  deleteCustomTemplate: (id: string) =>
    api<void>(`/api/docker/templates/custom/${encodeURIComponent(id)}`, { method: 'DELETE' }),
};
