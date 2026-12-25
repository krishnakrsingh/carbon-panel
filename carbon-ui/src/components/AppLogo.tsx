import React, { useState } from 'react';

// Official brand logos bundled locally under /logos/* so they work 100% offline
// and satisfy the strict `img-src 'self'` CSP.
export const APP_LOGOS: Record<string, string> = {
  postgres: '/logos/postgresql.svg',
  'postgres-17': '/logos/postgresql.svg',
  mariadb: '/logos/mariadb.svg',
  mysql: '/logos/mysql.svg',
  'sqlite-web': '/logos/sqlite.svg',
  redis: '/logos/redis.svg',
  valkey: '/logos/valkey.svg',
  mongodb: '/logos/mongodb.svg',
  couchdb: '/logos/apache-couchdb.svg',
  meilisearch: '/logos/meilisearch.svg',
  clickhouse: '/logos/clickhouse.svg',
  timescaledb: '/logos/timescaledb.svg',
  pgvector: '/logos/postgresql.svg',
  qdrant: '/logos/qdrant.svg',
  influxdb: '/logos/influxdb.svg',
  neo4j: '/logos/neo4j.svg',
  adminer: '/logos/adminer.svg',
  phpmyadmin: '/logos/phpmyadmin.svg',
  pgadmin: '/logos/pgadmin.svg',
  redisinsight: '/logos/redis.svg',
  'mongo-express': '/logos/mongodb.svg',
  'nginx-proxy-manager': '/logos/nginx-proxy-manager.svg',
  caddy: '/logos/caddy.svg',
  'coraza-waf': '/logos/nginx.svg',
  vaultwarden: '/logos/vaultwarden.svg',
  'adguard-home': '/logos/adguard-home.svg',
  'uptime-kuma': '/logos/uptime-kuma.svg',
  dozzle: '/logos/dozzle.svg',
  beszel: '/logos/beszel.svg',
  gotify: '/logos/gotify.svg',
  ntfy: '/logos/ntfy.svg',
  grafana: '/logos/grafana.svg',
  prometheus: '/logos/prometheus.svg',
  wordpress: '/logos/wordpress.svg',
  ghost: '/logos/ghost.svg',
  pocketbase: '/logos/pocketbase.svg',
  directus: '/logos/directus.svg',
  minio: '/logos/minio.svg',
  n8n: '/logos/n8n.svg',
  homepage: '/logos/homepage.svg',
  filebrowser: '/logos/filebrowser.svg',
  'stirling-pdf': '/logos/stirling-pdf.svg',
  'it-tools': '/logos/it-tools.svg',
  gitea: '/logos/gitea.svg',
  // Frameworks & runtimes
  nodejs: '/logos/nodejs.svg',
  node: '/logos/nodejs.svg',
  nextjs: '/logos/nextjs.svg',
  next: '/logos/nextjs.svg',
  react: '/logos/react.svg',
  vite: '/logos/react.svg',
  python: '/logos/python.svg',
  fastapi: '/logos/python.svg',
  go: '/logos/go.svg',
  golang: '/logos/go.svg',
  rust: '/logos/rust.svg',
  docker: '/logos/docker.svg',
  dockerfile: '/logos/docker.svg',
  compose: '/logos/docker.svg',
  static: '/logos/nginx.svg',
  nginx: '/logos/nginx.svg',
  // Cloud backup providers
  r2: '/logos/cloudflare.svg',
  cloudflare: '/logos/cloudflare.svg',
  s3: '/logos/aws-s3.svg',
  aws: '/logos/aws-s3.svg',
  b2: '/logos/backblaze.svg',
  backblaze: '/logos/backblaze.svg',
  webdav: '/logos/webdav.svg',
  sftp: '/logos/sftp.svg',
  // Notification channels
  telegram: '/logos/telegram.svg',
  discord: '/logos/discord.svg',
  slack: '/logos/slack.svg',
};

export function BrandLogo({
  name,
  label,
  size = 'sm',
}: {
  name: string;
  label?: string;
  size?: 'xs' | 'sm' | 'md';
}) {
  const key = (name || '').toLowerCase().trim();
  const src = APP_LOGOS[key];
  const boxCls =
    size === 'xs'
      ? 'h-5 w-5 rounded-[5px] p-0.5'
      : size === 'sm'
      ? 'h-7 w-7 rounded-[6px] p-1'
      : 'h-9 w-9 rounded-[8px] p-1.5';
  if (!src) {
    return (
      <span
        className={`inline-flex shrink-0 items-center justify-center border border-[#ebebeb] bg-[#f5f5f5] font-mono text-[9px] font-bold uppercase text-[#555] ${boxCls}`}
      >
        {(label || name || '?').slice(0, 2)}
      </span>
    );
  }
  return (
    <span className={`inline-flex shrink-0 items-center justify-center border border-[#ebebeb] bg-white ${boxCls}`}>
      <img src={src} alt={label || name} loading="lazy" className="h-full w-full object-contain" />
    </span>
  );
}

export function AppLogo({
  id,
  name,
  color = '#171717',
  size = 'md',
}: {
  id: string;
  name: string;
  color?: string;
  size?: 'sm' | 'md';
}) {
  const [failed, setFailed] = useState(false);
  const src = APP_LOGOS[id];
  const boxCls = size === 'sm' ? 'h-8 w-8 rounded-[7px] p-1' : 'h-10 w-10 rounded-[9px] p-1.5';

  if (!src || failed) {
    return (
      <div
        className={`flex shrink-0 items-center justify-center font-bold text-white ${
          size === 'sm' ? 'h-8 w-8 rounded-[7px] text-[11px]' : 'h-10 w-10 rounded-[9px] text-[13px]'
        }`}
        style={{ backgroundColor: color }}
      >
        {name.slice(0, 2).toUpperCase()}
      </div>
    );
  }

  return (
    <div className={`flex shrink-0 items-center justify-center border border-[#ebebeb] bg-white ${boxCls}`}>
      <img
        src={src}
        alt={name}
        loading="lazy"
        onError={() => setFailed(true)}
        className="h-full w-full object-contain"
      />
    </div>
  );
}
