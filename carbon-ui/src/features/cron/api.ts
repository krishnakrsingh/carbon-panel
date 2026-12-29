import { api } from '../../lib/api';

export interface CronRunRecord {
  epoch: number;
  duration_ms: number;
  exit_code?: number | null;
  output?: string;
}

export interface CronJob {
  id: string;
  name: string;
  kind?: string;
  command: string;
  interval_mins: number;
  schedule_label?: string;
  enabled: boolean;
  last_run_epoch?: number;
  last_exit_code?: number | null;
  last_output?: string;
  history?: CronRunRecord[];
}

export interface CronPayload {
  name: string;
  kind: string;
  command: string;
  interval_mins: number;
  schedule_label: string;
}

export const cronApi = {
  list: () => api<CronJob[]>('/api/crons'),
  create: (body: CronPayload) =>
    api<CronJob>('/api/crons', { method: 'POST', body: JSON.stringify(body), headers: { 'Content-Type': 'application/json' } }),
  update: (id: string, body: CronPayload) =>
    api<CronJob>(`/api/crons/${encodeURIComponent(id)}`, { method: 'PUT', body: JSON.stringify(body), headers: { 'Content-Type': 'application/json' } }),
  toggle: (id: string) =>
    api<void>(`/api/crons/${encodeURIComponent(id)}/toggle`, { method: 'POST' }),
  runNow: (id: string) =>
    api<CronJob>(`/api/crons/${encodeURIComponent(id)}/run`, { method: 'POST' }),
  remove: (id: string) =>
    api<void>(`/api/crons/${encodeURIComponent(id)}`, { method: 'DELETE' }),
};
