import { api } from '../../lib/api';

export interface DatabaseInstance {
  id: string;
  name: string;
  engine: string;
  state: string;
  exposed_publicly?: boolean;
  conn_template?: string;
  port?: number | string;
  supports_sql?: boolean;
  supports_users?: boolean;
  supports_stats?: boolean;
}

export interface DbUser {
  name: string;
  host?: string;
}

export interface DbTableStat {
  schema?: string;
  name?: string;
  table?: string;
  rows?: number;
  size_bytes?: number;
}

export interface DbStats {
  size_bytes?: number;
  tables?: DbTableStat[];
  [key: string]: unknown;
}

export interface DbProcess {
  pid: number | string;
  user?: string;
  state?: string;
  query?: string;
}

export interface DbTuningItem {
  key: string;
  value: string;
  rationale: string;
}

export interface DbAdminRec {
  engine: string;
  recommended_template_id: string;
  template?: { name?: string; description?: string; port?: string | number };
}

export interface DbCreateUserPayload {
  username: string;
  database: string;
  privilege: string;
  host: string;
}

const jsonHeaders = { 'Content-Type': 'application/json' };

export const databasesApi = {
  list: () => api<DatabaseInstance[]>('/api/databases'),
  listNames: (id: string) => api<{ databases?: string[] }>(`/api/databases/${id}/names`),
  createDatabase: (id: string, name: string) =>
    api<void>(`/api/databases/${id}/databases`, { method: 'POST', body: JSON.stringify({ name }), headers: jsonHeaders }),
  dropDatabase: (id: string, name: string) =>
    api<void>(`/api/databases/${id}/databases/${encodeURIComponent(name)}`, { method: 'DELETE' }),
  listUsers: (id: string) => api<{ users?: DbUser[] }>(`/api/databases/${id}/users`),
  createUser: (id: string, body: DbCreateUserPayload) =>
    api<{ username: string; password: string }>(`/api/databases/${id}/users`, { method: 'POST', body: JSON.stringify(body), headers: jsonHeaders }),
  rotatePassword: (id: string, username: string, host: string) =>
    api<{ password: string }>(`/api/databases/${id}/users/${encodeURIComponent(username)}/password`, { method: 'POST', body: JSON.stringify({ host }), headers: jsonHeaders }),
  dropUser: (id: string, username: string, host: string) =>
    api<void>(`/api/databases/${id}/users/${encodeURIComponent(username)}?host=${encodeURIComponent(host)}`, { method: 'DELETE' }),
  getStats: (id: string) => api<{ stats?: DbStats | null }>(`/api/databases/${id}/stats`),
  listProcesses: (id: string) => api<{ processes?: DbProcess[] }>(`/api/databases/${id}/processes`),
  killProcess: (id: string, pid: number | string) =>
    api<void>(`/api/databases/${id}/processes/${pid}/kill`, { method: 'POST' }),
  getTuning: (id: string) => api<{ recommendations?: DbTuningItem[] }>(`/api/databases/${id}/tuning`),
  getSlowLog: (id: string) => api<{ lines?: string[]; log?: string }>(`/api/databases/${id}/slow-log`),
  getAdminUi: (id: string) => api<DbAdminRec>(`/api/databases/${id}/admin-ui`),
  runQuery: (id: string, sql: string, allow_write: boolean) =>
    api<{ output?: string }>(`/api/databases/${id}/query`, { method: 'POST', body: JSON.stringify({ sql, allow_write }), headers: jsonHeaders }),
};
