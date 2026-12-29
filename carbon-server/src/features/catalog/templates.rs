//! App Store Catalog v2 (`APP-05`/`APP-06`, `DB-01`/`DB-03`):
//! typed manifest definitions with `env_schema` forms, 16 database engines
//! (all loopback-bound by default), 5 database admin UIs, and curated
//! self-hosted stacks for x86_64 and ARM64 hosts.

use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
#[derive(Clone, Serialize)]
pub struct EnvField {
    pub key: &'static str,
    pub label: &'static str,
    /// `"secret"` | `"text"` | `"port"` | `"domain"` | `"bool"`
    pub kind: &'static str,
    pub default: &'static str,
    pub required: bool,
    pub help: &'static str,
}

#[derive(Clone, Serialize)]
pub struct StackTemplate {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub description: &'static str,
    pub port: &'static str,
    pub color: &'static str,
    pub yaml: &'static str,
    pub env_schema: Vec<EnvField>,
    pub custom: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct CustomTemplate {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub port: String,
    pub color: String,
    pub yaml: String,
    #[serde(default)]
    pub source_url: Option<String>,
}

fn custom_templates_path() -> std::path::PathBuf {
    crate::platform::paths::config_file("custom_templates.json")
}

fn load_custom_templates() -> Vec<CustomTemplate> {
    crate::store::state_db::load("custom-templates", &custom_templates_path()).unwrap_or_default()
}

fn save_custom_templates(list: &[CustomTemplate]) -> Result<(), String> {
    crate::store::state_db::save("custom-templates", &custom_templates_path(), &list.to_vec())
}

fn slugify(s: &str) -> String {
    let out: String = s
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    out.split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

fn secret(key: &'static str, label: &'static str, help: &'static str) -> EnvField {
    EnvField {
        key,
        label,
        kind: "secret",
        default: "",
        required: true,
        help,
    }
}

fn text_field(
    key: &'static str,
    label: &'static str,
    default: &'static str,
    required: bool,
    help: &'static str,
) -> EnvField {
    EnvField {
        key,
        label,
        kind: "text",
        default,
        required,
        help,
    }
}

#[allow(clippy::too_many_arguments)]
fn tpl(
    id: &'static str,
    name: &'static str,
    category: &'static str,
    color: &'static str,
    description: &'static str,
    port: &'static str,
    yaml: &'static str,
    env_schema: Vec<EnvField>,
) -> StackTemplate {
    StackTemplate {
        id,
        name,
        category,
        description,
        port,
        color,
        yaml,
        env_schema,
        custom: false,
    }
}

pub fn all_templates() -> Vec<StackTemplate> {
    vec![
        // ==================== DATABASES: RELATIONAL SQL ====================
        tpl(
            "postgres",
            "PostgreSQL 16",
            "Databases",
            "#336791",
            "Production-grade relational SQL database with JSONB & extensions.",
            "5432",
            "services:\n  postgres:\n    image: postgres:16-alpine\n    container_name: postgres\n    restart: unless-stopped\n    environment:\n      POSTGRES_PASSWORD: ${CARBON_POSTGRES_PASSWORD:?set CARBON_POSTGRES_PASSWORD in .env}\n    ports:\n      - \"127.0.0.1:5432:5432\"\n    volumes:\n      - pg_data:/var/lib/postgresql/data\n    healthcheck:\n      test: [\"CMD-SHELL\", \"pg_isready -U postgres\"]\n      interval: 10s\n      timeout: 5s\n      retries: 5\nvolumes:\n  pg_data:\n",
            vec![secret("CARBON_POSTGRES_PASSWORD", "Postgres Superuser Password", "Stored write-only in 0600 .env file.")],
        ),
        tpl(
            "postgres-17",
            "PostgreSQL 17",
            "Databases",
            "#254b6e",
            "Latest PostgreSQL 17 with improved vacuum and JSON table support.",
            "5433",
            "services:\n  postgres17:\n    image: postgres:17-alpine\n    container_name: postgres-17\n    restart: unless-stopped\n    environment:\n      POSTGRES_PASSWORD: ${CARBON_POSTGRES17_PASSWORD:?set CARBON_POSTGRES17_PASSWORD in .env}\n    ports:\n      - \"127.0.0.1:5433:5432\"\n    volumes:\n      - pg17_data:/var/lib/postgresql/data\n    healthcheck:\n      test: [\"CMD-SHELL\", \"pg_isready -U postgres\"]\n      interval: 10s\n      timeout: 5s\n      retries: 5\nvolumes:\n  pg17_data:\n",
            vec![secret("CARBON_POSTGRES17_PASSWORD", "Postgres 17 Password", "Stored write-only in 0600 .env file.")],
        ),
        tpl(
            "mariadb",
            "MariaDB 11",
            "Databases",
            "#003545",
            "MySQL-compatible relational database with low memory overhead.",
            "3306",
            "services:\n  mariadb:\n    image: mariadb:11\n    container_name: mariadb\n    restart: unless-stopped\n    environment:\n      MARIADB_ROOT_PASSWORD: ${CARBON_MARIADB_ROOT_PASSWORD:?set CARBON_MARIADB_ROOT_PASSWORD in .env}\n    ports:\n      - \"127.0.0.1:3306:3306\"\n    volumes:\n      - maria_data:/var/lib/mysql\nvolumes:\n  maria_data:\n",
            vec![secret("CARBON_MARIADB_ROOT_PASSWORD", "MariaDB Root Password", "Stored write-only in 0600 .env file.")],
        ),
        tpl(
            "mysql",
            "MySQL 8.4 LTS",
            "Databases",
            "#00758f",
            "Oracle MySQL 8.4 LTS server for legacy and enterprise SQL apps.",
            "3307",
            "services:\n  mysql:\n    image: mysql:8.4\n    container_name: mysql\n    restart: unless-stopped\n    environment:\n      MYSQL_ROOT_PASSWORD: ${CARBON_MYSQL_ROOT_PASSWORD:?set CARBON_MYSQL_ROOT_PASSWORD in .env}\n    ports:\n      - \"127.0.0.1:3307:3306\"\n    volumes:\n      - mysql_data:/var/lib/mysql\nvolumes:\n  mysql_data:\n",
            vec![secret("CARBON_MYSQL_ROOT_PASSWORD", "MySQL Root Password", "Stored write-only in 0600 .env file.")],
        ),
        tpl(
            "sqlite-web",
            "SQLite Web",
            "Databases",
            "#0284c7",
            "Lightweight browser GUI for inspecting local SQLite database files.",
            "8089",
            // Named volume, not a host path: the data dir is operator-configurable
            // (CARBON_DATA_DIR), so a hardcoded board-specific path would mount
            // the wrong (or a nonexistent) directory on most hosts.
            "services:\n  sqlite-web:\n    image: coleifer/sqlite-web:latest\n    container_name: sqlite-web\n    restart: unless-stopped\n    ports:\n      - \"127.0.0.1:8089:8080\"\n    volumes:\n      - sqlite_data:/data\nvolumes:\n  sqlite_data:\n",
            vec![],
        ),
        // ==================== DATABASES: IN-MEMORY / KV ====================
        tpl(
            "redis",
            "Redis 7",
            "Databases",
            "#dc2626",
            "In-memory cache, pub/sub, sessions & job queue with AOF persistence.",
            "6379",
            "services:\n  redis:\n    image: redis:7-alpine\n    container_name: redis\n    restart: unless-stopped\n    command: [\"redis-server\", \"--appendonly\", \"yes\"]\n    ports:\n      - \"127.0.0.1:6379:6379\"\n    volumes:\n      - redis_data:/data\nvolumes:\n  redis_data:\n",
            vec![],
        ),
        tpl(
            "valkey",
            "Valkey 8",
            "Databases",
            "#7c3aed",
            "Linux Foundation open-source Redis-compatible KV store.",
            "6380",
            "services:\n  valkey:\n    image: valkey/valkey:8-alpine\n    container_name: valkey\n    restart: unless-stopped\n    command: [\"valkey-server\", \"--appendonly\", \"yes\"]\n    ports:\n      - \"127.0.0.1:6380:6379\"\n    volumes:\n      - valkey_data:/data\nvolumes:\n  valkey_data:\n",
            vec![],
        ),
        // ==================== DATABASES: DOCUMENT / NOSQL ====================
        tpl(
            "mongodb",
            "MongoDB 7",
            "Databases",
            "#15803d",
            "Document NoSQL database with aggregation pipelines and replication.",
            "27017",
            "services:\n  mongodb:\n    image: mongo:7\n    container_name: mongodb\n    restart: unless-stopped\n    environment:\n      MONGO_INITDB_ROOT_USERNAME: ${CARBON_MONGO_USER:-root}\n      MONGO_INITDB_ROOT_PASSWORD: ${CARBON_MONGO_PASSWORD:?set CARBON_MONGO_PASSWORD in .env}\n    ports:\n      - \"127.0.0.1:27017:27017\"\n    volumes:\n      - mongo_data:/data/db\nvolumes:\n  mongo_data:\n",
            vec![
                text_field("CARBON_MONGO_USER", "Root Username", "root", true, "Initial MongoDB admin username."),
                secret("CARBON_MONGO_PASSWORD", "Root Password", "Stored write-only in 0600 .env file."),
            ],
        ),
        tpl(
            "couchdb",
            "CouchDB 3",
            "Databases",
            "#b91c1c",
            "Offline-first JSON document DB with HTTP API and built-in Fauxton UI.",
            "5984",
            "services:\n  couchdb:\n    image: couchdb:3\n    container_name: couchdb\n    restart: unless-stopped\n    environment:\n      COUCHDB_USER: ${CARBON_COUCHDB_USER:-admin}\n      COUCHDB_PASSWORD: ${CARBON_COUCHDB_PASSWORD:?set CARBON_COUCHDB_PASSWORD in .env}\n    ports:\n      - \"127.0.0.1:5984:5984\"\n    volumes:\n      - couch_data:/opt/couchdb/data\nvolumes:\n  couch_data:\n",
            vec![
                text_field("CARBON_COUCHDB_USER", "Admin Username", "admin", true, "CouchDB admin user."),
                secret("CARBON_COUCHDB_PASSWORD", "Admin Password", "Stored write-only in 0600 .env file."),
            ],
        ),
        // ==================== DATABASES: SEARCH / ANALYTICS ====================
        tpl(
            "meilisearch",
            "Meilisearch",
            "Databases",
            "#ec4899",
            "Ultra-fast typo-tolerant full-text search engine for apps & docs.",
            "7700",
            "services:\n  meilisearch:\n    image: getmeili/meilisearch:latest\n    container_name: meilisearch\n    restart: unless-stopped\n    environment:\n      MEILI_MASTER_KEY: ${CARBON_MEILI_MASTER_KEY:?set CARBON_MEILI_MASTER_KEY in .env}\n      MEILI_ENV: production\n    ports:\n      - \"127.0.0.1:7700:7700\"\n    volumes:\n      - meili_data:/meili_data\nvolumes:\n  meili_data:\n",
            vec![secret("CARBON_MEILI_MASTER_KEY", "Master Key", "At least 16 random characters.")],
        ),
        tpl(
            "clickhouse",
            "ClickHouse",
            "Databases",
            "#ca8a04",
            "Column-oriented OLAP database for real-time analytics at scale.",
            "8123",
            "services:\n  clickhouse:\n    image: clickhouse/clickhouse-server:alpine\n    container_name: clickhouse\n    restart: unless-stopped\n    environment:\n      CLICKHOUSE_PASSWORD: ${CARBON_CLICKHOUSE_PASSWORD:?set CARBON_CLICKHOUSE_PASSWORD in .env}\n    ports:\n      - \"127.0.0.1:8123:8123\"\n      - \"127.0.0.1:9000:9000\"\n    volumes:\n      - ch_data:/var/lib/clickhouse\nvolumes:\n  ch_data:\n",
            vec![secret("CARBON_CLICKHOUSE_PASSWORD", "Default User Password", "Stored write-only in 0600 .env file.")],
        ),
        // ==================== DATABASES: TIME-SERIES / VECTOR / GRAPH ====================
        tpl(
            "timescaledb",
            "TimescaleDB (PG16)",
            "Databases",
            "#d97706",
            "PostgreSQL 16 with Timescale time-series hypertables & compression.",
            "5434",
            "services:\n  timescaledb:\n    image: timescale/timescaledb:latest-pg16\n    container_name: timescaledb\n    restart: unless-stopped\n    environment:\n      POSTGRES_PASSWORD: ${CARBON_TIMESCALE_PASSWORD:?set CARBON_TIMESCALE_PASSWORD in .env}\n    ports:\n      - \"127.0.0.1:5434:5432\"\n    volumes:\n      - ts_data:/var/lib/postgresql/data\nvolumes:\n  ts_data:\n",
            vec![secret("CARBON_TIMESCALE_PASSWORD", "TimescaleDB Password", "Stored write-only in 0600 .env file.")],
        ),
        tpl(
            "pgvector",
            "pgvector (PG16)",
            "Databases",
            "#4f46e5",
            "PostgreSQL 16 with pgvector extension for AI embeddings & RAG.",
            "5435",
            "services:\n  pgvector:\n    image: pgvector/pgvector:pg16\n    container_name: pgvector\n    restart: unless-stopped\n    environment:\n      POSTGRES_PASSWORD: ${CARBON_PGVECTOR_PASSWORD:?set CARBON_PGVECTOR_PASSWORD in .env}\n    ports:\n      - \"127.0.0.1:5435:5432\"\n    volumes:\n      - pgv_data:/var/lib/postgresql/data\nvolumes:\n  pgv_data:\n",
            vec![secret("CARBON_PGVECTOR_PASSWORD", "pgvector Password", "Stored write-only in 0600 .env file.")],
        ),
        tpl(
            "qdrant",
            "Qdrant Vector DB",
            "Databases",
            "#be123c",
            "High-performance vector similarity search engine for AI apps.",
            "6333",
            "services:\n  qdrant:\n    image: qdrant/qdrant:latest\n    container_name: qdrant\n    restart: unless-stopped\n    ports:\n      - \"127.0.0.1:6333:6333\"\n    volumes:\n      - qdrant_data:/qdrant/storage\nvolumes:\n  qdrant_data:\n",
            vec![],
        ),
        tpl(
            "influxdb",
            "InfluxDB 2",
            "Databases",
            "#7e22ce",
            "Time-series metrics database for IoT, sensors & telemetry.",
            "8086",
            "services:\n  influxdb:\n    image: influxdb:2-alpine\n    container_name: influxdb\n    restart: unless-stopped\n    ports:\n      - \"127.0.0.1:8086:8086\"\n    volumes:\n      - influx_data:/var/lib/influxdb2\nvolumes:\n  influx_data:\n",
            vec![],
        ),
        tpl(
            "neo4j",
            "Neo4j Community",
            "Databases",
            "#0369a1",
            "Graph database with Cypher queries and built-in Browser UI.",
            "7474",
            "services:\n  neo4j:\n    image: neo4j:5-community\n    container_name: neo4j\n    restart: unless-stopped\n    environment:\n      NEO4J_AUTH: neo4j/${CARBON_NEO4J_PASSWORD:?set CARBON_NEO4J_PASSWORD in .env}\n    ports:\n      - \"127.0.0.1:7474:7474\"\n      - \"127.0.0.1:7687:7687\"\n    volumes:\n      - neo4j_data:/data\nvolumes:\n  neo4j_data:\n",
            vec![secret("CARBON_NEO4J_PASSWORD", "Neo4j Password", "At least 8 characters.")],
        ),
        // ==================== DATABASE ADMIN UIs (DB-03) ====================
        tpl(
            "adminer",
            "Adminer",
            "DB Admin",
            "#1d4ed8",
            "Featherweight single-file GUI for PostgreSQL, MySQL, MariaDB & SQLite.",
            "8094",
            "services:\n  adminer:\n    image: adminer:latest\n    container_name: adminer\n    restart: unless-stopped\n    ports:\n      - \"127.0.0.1:8094:8080\"\n",
            vec![],
        ),
        tpl(
            "phpmyadmin",
            "phpMyAdmin",
            "DB Admin",
            "#ea580c",
            "Classic web manager for MySQL and MariaDB databases, users & SQL.",
            "8095",
            "services:\n  phpmyadmin:\n    image: phpmyadmin:latest\n    container_name: phpmyadmin\n    restart: unless-stopped\n    environment:\n      PMA_ARBITRARY: \"1\"\n    ports:\n      - \"127.0.0.1:8095:80\"\n",
            vec![],
        ),
        tpl(
            "pgadmin",
            "pgAdmin 4",
            "DB Admin",
            "#336791",
            "Full-featured web administration console for PostgreSQL servers.",
            "8096",
            "services:\n  pgadmin:\n    image: dpage/pgadmin4:latest\n    container_name: pgadmin\n    restart: unless-stopped\n    environment:\n      PGADMIN_DEFAULT_EMAIL: ${CARBON_PGADMIN_EMAIL:-admin@local.dev}\n      PGADMIN_DEFAULT_PASSWORD: ${CARBON_PGADMIN_PASSWORD:?set CARBON_PGADMIN_PASSWORD in .env}\n    ports:\n      - \"127.0.0.1:8096:80\"\n    volumes:\n      - pgadmin_data:/var/lib/pgadmin\nvolumes:\n  pgadmin_data:\n",
            vec![
                text_field("CARBON_PGADMIN_EMAIL", "Login Email", "admin@local.dev", true, "Email used to sign into pgAdmin."),
                secret("CARBON_PGADMIN_PASSWORD", "Login Password", "Stored write-only in 0600 .env file."),
            ],
        ),
        tpl(
            "redisinsight",
            "RedisInsight",
            "DB Admin",
            "#dc2626",
            "Official visual browser, profiler & CLI for Redis and Valkey.",
            "5540",
            "services:\n  redisinsight:\n    image: redis/redisinsight:latest\n    container_name: redisinsight\n    restart: unless-stopped\n    ports:\n      - \"127.0.0.1:5540:5540\"\n    volumes:\n      - ri_data:/data\nvolumes:\n  ri_data:\n",
            vec![],
        ),
        tpl(
            "mongo-express",
            "Mongo Express",
            "DB Admin",
            "#16a34a",
            "Lightweight web-based MongoDB admin interface.",
            "8097",
            "services:\n  mongo-express:\n    image: mongo-express:latest\n    container_name: mongo-express\n    restart: unless-stopped\n    environment:\n      ME_CONFIG_MONGODB_URL: ${CARBON_ME_MONGO_URL:?set CARBON_ME_MONGO_URL in .env}\n      ME_CONFIG_BASICAUTH_USERNAME: ${CARBON_ME_USER:-admin}\n      ME_CONFIG_BASICAUTH_PASSWORD: ${CARBON_ME_PASSWORD:?set CARBON_ME_PASSWORD in .env}\n    ports:\n      - \"127.0.0.1:8097:8081\"\n",
            vec![
                text_field("CARBON_ME_MONGO_URL", "MongoDB URI", "mongodb://root:pass@mongodb:27017/", true, "Internal container URI."),
                text_field("CARBON_ME_USER", "UI Username", "admin", true, "Basic auth username."),
                secret("CARBON_ME_PASSWORD", "UI Password", "Basic auth password."),
            ],
        ),
        // ==================== PROXY, WAF & SECURITY ====================
        tpl(
            "nginx-proxy-manager",
            "Nginx Proxy Manager",
            "Proxy",
            "#e11d48",
            "Visual reverse proxy with automatic Let's Encrypt SSL.",
            "8081",
            "services:\n  npm:\n    image: jc21/nginx-proxy-manager:latest\n    container_name: nginx-proxy-manager\n    restart: unless-stopped\n    ports:\n      - \"8081:81\"\n      - \"8080:80\"\n    volumes:\n      - npm_data:/data\nvolumes:\n  npm_data:\n",
            vec![],
        ),
        tpl(
            "caddy",
            "Caddy",
            "Proxy",
            "#0d9488",
            "Minimal web server and reverse proxy with automatic HTTPS.",
            "8080",
            "services:\n  caddy:\n    image: caddy:alpine\n    container_name: caddy\n    restart: unless-stopped\n    ports:\n      - \"8080:80\"\n    volumes:\n      - caddy_data:/data\nvolumes:\n  caddy_data:\n",
            vec![],
        ),
        tpl(
            "coraza-waf",
            "OWASP CRS / ModSec Proxy",
            "Security",
            "#991b1b",
            "Reverse proxy WAF running ModSecurity + OWASP Core Rule Set.",
            "8098",
            "services:\n  waf:\n    image: owasp/modsecurity-crs:nginx-alpine\n    container_name: coraza-waf\n    restart: unless-stopped\n    environment:\n      BACKEND: ${CARBON_WAF_BACKEND:-http://host.docker.internal:3000}\n      BLOCKING_PARANOIA: \"1\"\n    ports:\n      - \"127.0.0.1:8098:8080\"\n",
            vec![text_field("CARBON_WAF_BACKEND", "Upstream Backend URL", "http://host.docker.internal:3000", true, "Protected origin service.")],
        ),
        tpl(
            "vaultwarden",
            "Vaultwarden",
            "Security",
            "#0070f3",
            "Lightweight Bitwarden-compatible password & passkey vault.",
            "8085",
            "services:\n  vaultwarden:\n    image: vaultwarden/server:latest\n    container_name: vaultwarden\n    restart: unless-stopped\n    ports:\n      - \"8085:80\"\n    volumes:\n      - vw_data:/data\nvolumes:\n  vw_data:\n",
            vec![],
        ),
        tpl(
            "adguard-home",
            "AdGuard Home",
            "Security",
            "#16a34a",
            "Network-wide ad blocker, tracker shield & local DNS server.",
            "3002",
            "services:\n  adguard:\n    image: adguard/adguardhome:latest\n    container_name: adguard-home\n    restart: unless-stopped\n    ports:\n      - \"3002:3000\"\n      - \"53:53/tcp\"\n      - \"53:53/udp\"\n    volumes:\n      - ag_work:/opt/adguardhome/work\n      - ag_conf:/opt/adguardhome/conf\nvolumes:\n  ag_work:\n  ag_conf:\n",
            vec![],
        ),
        // ==================== MONITORING & OBSERVABILITY ====================
        tpl(
            "uptime-kuma",
            "Uptime Kuma",
            "Monitoring",
            "#10b981",
            "Self-hosted uptime monitoring, alerts & public status pages.",
            "3001",
            "services:\n  uptime-kuma:\n    image: louislam/uptime-kuma:1\n    container_name: uptime-kuma\n    restart: unless-stopped\n    ports:\n      - \"3001:3001\"\n    volumes:\n      - uptime_kuma:/app/data\nvolumes:\n  uptime_kuma:\n",
            vec![],
        ),
        tpl(
            "dozzle",
            "Dozzle",
            "Monitoring",
            "#f59e0b",
            "Real-time Docker log viewer with instant search & filtering.",
            "8086",
            "services:\n  dozzle:\n    image: amir20/dozzle:latest\n    container_name: dozzle\n    restart: unless-stopped\n    ports:\n      - \"8086:8080\"\n    volumes:\n      - /var/run/docker.sock:/var/run/docker.sock:ro\n",
            vec![],
        ),
        tpl(
            "beszel",
            "Beszel",
            "Monitoring",
            "#4f46e5",
            "Ultra-light multi-server monitoring hub with clean charts.",
            "8092",
            "services:\n  beszel:\n    image: henrygd/beszel:latest\n    container_name: beszel\n    restart: unless-stopped\n    ports:\n      - \"8092:8090\"\n    volumes:\n      - beszel_data:/beszel_data\nvolumes:\n  beszel_data:\n",
            vec![],
        ),
        tpl(
            "gotify",
            "Gotify",
            "Monitoring",
            "#0369a1",
            "Self-hosted push notification server with simple REST API.",
            "8093",
            "services:\n  gotify:\n    image: gotify/server:latest\n    container_name: gotify\n    restart: unless-stopped\n    ports:\n      - \"8093:80\"\n    volumes:\n      - gotify_data:/app/data\nvolumes:\n  gotify_data:\n",
            vec![],
        ),
        tpl(
            "ntfy",
            "ntfy",
            "Monitoring",
            "#0d9488",
            "Simple HTTP-based pub-sub push notifications for scripts & alerts.",
            "8099",
            "services:\n  ntfy:\n    image: binwiederhier/ntfy:latest\n    container_name: ntfy\n    restart: unless-stopped\n    command: [\"serve\"]\n    ports:\n      - \"8099:80\"\n    volumes:\n      - ntfy_cache:/var/cache/ntfy\nvolumes:\n  ntfy_cache:\n",
            vec![],
        ),
        tpl(
            "grafana",
            "Grafana",
            "Monitoring",
            "#f97316",
            "Dashboards, alerting & observability for metrics and logs.",
            "3010",
            "services:\n  grafana:\n    image: grafana/grafana-oss:latest\n    container_name: grafana\n    restart: unless-stopped\n    ports:\n      - \"3010:3000\"\n    volumes:\n      - grafana_data:/var/lib/grafana\nvolumes:\n  grafana_data:\n",
            vec![],
        ),
        tpl(
            "prometheus",
            "Prometheus",
            "Monitoring",
            "#dc2626",
            "Time-series metrics scraping & alerting server.",
            "9090",
            "services:\n  prometheus:\n    image: prom/prometheus:latest\n    container_name: prometheus\n    restart: unless-stopped\n    ports:\n      - \"127.0.0.1:9090:9090\"\n    volumes:\n      - prom_data:/prometheus\nvolumes:\n  prom_data:\n",
            vec![],
        ),
        // ==================== CMS, APPS & BACKENDS ====================
        tpl(
            "wordpress",
            "WordPress + MariaDB",
            "Web Apps",
            "#2563eb",
            "One-click WordPress blog/CMS paired with isolated MariaDB 11.",
            "8100",
            "services:\n  db:\n    image: mariadb:11\n    restart: unless-stopped\n    environment:\n      MARIADB_DATABASE: wordpress\n      MARIADB_USER: wp\n      MARIADB_PASSWORD: ${CARBON_WP_DB_PASSWORD:?set CARBON_WP_DB_PASSWORD in .env}\n      MARIADB_ROOT_PASSWORD: ${CARBON_WP_ROOT_PASSWORD:?set CARBON_WP_ROOT_PASSWORD in .env}\n    volumes:\n      - wp_db:/var/lib/mysql\n  wordpress:\n    image: wordpress:latest\n    restart: unless-stopped\n    depends_on:\n      - db\n    ports:\n      - \"8100:80\"\n    environment:\n      WORDPRESS_DB_HOST: db\n      WORDPRESS_DB_USER: wp\n      WORDPRESS_DB_PASSWORD: ${CARBON_WP_DB_PASSWORD}\n      WORDPRESS_DB_NAME: wordpress\n    volumes:\n      - wp_data:/var/www/html\nvolumes:\n  wp_db:\n  wp_data:\n",
            vec![
                secret("CARBON_WP_DB_PASSWORD", "WordPress DB Password", "Stored write-only in 0600 .env file."),
                secret("CARBON_WP_ROOT_PASSWORD", "MariaDB Root Password", "Stored write-only in 0600 .env file."),
            ],
        ),
        tpl(
            "ghost",
            "Ghost CMS",
            "Web Apps",
            "#18181b",
            "Modern publishing platform for blogs and newsletters.",
            "2368",
            "services:\n  ghost:\n    image: ghost:5-alpine\n    container_name: ghost\n    restart: unless-stopped\n    ports:\n      - \"2368:2368\"\n    volumes:\n      - ghost_data:/var/lib/ghost/content\nvolumes:\n  ghost_data:\n",
            vec![],
        ),
        tpl(
            "pocketbase",
            "PocketBase",
            "Web Apps",
            "#0f172a",
            "Open-source Go backend with embedded SQLite, auth & realtime API.",
            "8090",
            "services:\n  pocketbase:\n    image: ghcr.io/muchobien/pocketbase:latest\n    container_name: pocketbase\n    restart: unless-stopped\n    ports:\n      - \"8090:8090\"\n    volumes:\n      - pb_data:/pb_data\nvolumes:\n  pb_data:\n",
            vec![],
        ),
        tpl(
            "directus",
            "Directus",
            "Web Apps",
            "#6366f1",
            "Headless CMS & instant REST/GraphQL API over any SQL database.",
            "8055",
            "services:\n  directus:\n    image: directus/directus:latest\n    container_name: directus\n    restart: unless-stopped\n    environment:\n      SECRET: ${CARBON_DIRECTUS_SECRET:?set CARBON_DIRECTUS_SECRET in .env}\n      ADMIN_EMAIL: ${CARBON_DIRECTUS_EMAIL:-admin@local.dev}\n      ADMIN_PASSWORD: ${CARBON_DIRECTUS_PASSWORD:?set CARBON_DIRECTUS_PASSWORD in .env}\n    ports:\n      - \"8055:8055\"\n    volumes:\n      - directus_uploads:/directus/uploads\n      - directus_db:/directus/database\nvolumes:\n  directus_uploads:\n  directus_db:\n",
            vec![
                secret("CARBON_DIRECTUS_SECRET", "App Secret Key", "Random string for session/token signing."),
                text_field("CARBON_DIRECTUS_EMAIL", "Admin Email", "admin@local.dev", true, "Initial admin email."),
                secret("CARBON_DIRECTUS_PASSWORD", "Admin Password", "Initial admin password."),
            ],
        ),
        tpl(
            "minio",
            "MinIO S3 Storage",
            "Storage",
            "#c2410c",
            "Self-hosted S3-compatible object storage — great target for rclone backups.",
            "9001",
            "services:\n  minio:\n    image: minio/minio:latest\n    container_name: minio\n    restart: unless-stopped\n    command: server /data --console-address \":9001\"\n    environment:\n      MINIO_ROOT_USER: ${CARBON_MINIO_USER:-admin}\n      MINIO_ROOT_PASSWORD: ${CARBON_MINIO_PASSWORD:?set CARBON_MINIO_PASSWORD in .env}\n    ports:\n      - \"127.0.0.1:9002:9000\"\n      - \"127.0.0.1:9001:9001\"\n    volumes:\n      - minio_data:/data\nvolumes:\n  minio_data:\n",
            vec![
                text_field("CARBON_MINIO_USER", "Root Access Key", "admin", true, "MinIO root username."),
                secret("CARBON_MINIO_PASSWORD", "Root Secret Key", "At least 8 characters."),
            ],
        ),
        // ==================== PRODUCTIVITY, AUTOMATION & DEVTOOLS ====================
        tpl(
            "n8n",
            "n8n",
            "Automation",
            "#ea580c",
            "Fair-code workflow automation with 400+ integrations & webhooks.",
            "5678",
            "services:\n  n8n:\n    image: docker.n8n.io/n8nio/n8n:latest\n    container_name: n8n\n    restart: unless-stopped\n    ports:\n      - \"5678:5678\"\n    volumes:\n      - n8n_data:/home/node/.n8n\nvolumes:\n  n8n_data:\n",
            vec![],
        ),
        tpl(
            "homepage",
            "Homepage",
            "Productivity",
            "#0ea5e9",
            "Fast customizable application dashboard with service widgets.",
            "3000",
            "services:\n  homepage:\n    image: ghcr.io/gethomepage/homepage:latest\n    container_name: homepage\n    restart: unless-stopped\n    ports:\n      - \"3000:3000\"\n    volumes:\n      - homepage_config:/app/config\nvolumes:\n  homepage_config:\n",
            vec![],
        ),
        tpl(
            "filebrowser",
            "FileBrowser",
            "Productivity",
            "#2563eb",
            "Web file sharing, upload links & clean browser manager.",
            "8082",
            "services:\n  filebrowser:\n    image: filebrowser/filebrowser:latest\n    container_name: filebrowser\n    restart: unless-stopped\n    ports:\n      - \"8082:80\"\n    volumes:\n      - ${CARBON_DATA_DIR:-/srv}:/srv\n",
            vec![text_field("CARBON_DATA_DIR", "Host Directory", "/srv", false, "Directory exposed inside FileBrowser.")],
        ),
        tpl(
            "stirling-pdf",
            "Stirling PDF",
            "Productivity",
            "#b91c1c",
            "Private local PDF toolkit: merge, split, OCR & compress.",
            "8090",
            "services:\n  stirling-pdf:\n    image: frooodle/s-pdf:latest\n    container_name: stirling-pdf\n    restart: unless-stopped\n    ports:\n      - \"8090:8080\"\n",
            vec![],
        ),
        tpl(
            "it-tools",
            "IT-Tools",
            "DevTools",
            "#0f766e",
            "80+ handy developer utilities: JWT, regex, hash, JSON & DNS.",
            "8091",
            "services:\n  it-tools:\n    image: corentinth/it-tools:latest\n    container_name: it-tools\n    restart: unless-stopped\n    ports:\n      - \"8091:80\"\n",
            vec![],
        ),
        tpl(
            "gitea",
            "Gitea",
            "DevTools",
            "#65a30d",
            "Lightweight self-hosted Git service with PRs & actions.",
            "3003",
            "services:\n  gitea:\n    image: gitea/gitea:latest\n    container_name: gitea\n    restart: unless-stopped\n    ports:\n      - \"3003:3000\"\n      - \"2222:22\"\n    volumes:\n      - gitea_data:/data\nvolumes:\n  gitea_data:\n",
            vec![],
        ),
    ]
}

pub async fn list_templates() -> Json<Vec<serde_json::Value>> {
    let mut out: Vec<serde_json::Value> = all_templates()
        .into_iter()
        .filter_map(|t| serde_json::to_value(t).ok())
        .collect();
    for c in load_custom_templates() {
        out.push(serde_json::json!({
            "id": c.id,
            "name": c.name,
            "category": c.category,
            "description": c.description,
            "port": c.port,
            "color": c.color,
            "yaml": c.yaml,
            "env_schema": [],
            "custom": true,
            "source_url": c.source_url,
        }));
    }
    Json(out)
}

#[derive(Deserialize)]
pub struct CreateCustomTemplateRequest {
    pub name: String,
    pub category: Option<String>,
    pub description: Option<String>,
    pub port: Option<String>,
    pub color: Option<String>,
    pub yaml: Option<String>,
    pub source_url: Option<String>,
}

fn github_blob_to_raw(url: &str) -> String {
    if let Some(rest) = url.strip_prefix("https://github.com/") {
        if let Some((repo, path)) = rest.split_once("/blob/") {
            return format!("https://raw.githubusercontent.com/{repo}/{path}");
        }
    }
    url.to_string()
}

pub async fn create_custom_template(
    Json(req): Json<CreateCustomTemplateRequest>,
) -> impl IntoResponse {
    let name = req.name.trim();
    if name.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Template name is required" })),
        )
            .into_response();
    }
    let id = slugify(name);
    if id.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Template name must contain letters or digits" })),
        )
            .into_response();
    }

    let mut yaml = req.yaml.unwrap_or_default();
    let source_url = req
        .source_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    if yaml.trim().is_empty() {
        if let Some(ref raw_url) = source_url {
            if !raw_url.starts_with("https://") {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "Only https:// URLs are allowed" })),
                )
                    .into_response();
            }
            let fetch_url = github_blob_to_raw(raw_url);
            match tokio::process::Command::new("curl")
                .args(["-fsSL", "--max-time", "12", &fetch_url])
                .output()
                .await
            {
                Ok(out) if out.status.success() => {
                    yaml = String::from_utf8_lossy(&out.stdout).to_string();
                }
                _ => {
                    return (
                        StatusCode::BAD_GATEWAY,
                        Json(
                            serde_json::json!({ "error": "Failed to fetch Compose YAML from URL" }),
                        ),
                    )
                        .into_response();
                }
            }
        }
    }

    if !yaml.contains("services:") {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Compose YAML must include a 'services:' section" })),
        )
            .into_response();
    }

    let mut list = load_custom_templates();
    list.retain(|c| c.id != id);
    let item = CustomTemplate {
        id: id.clone(),
        name: name.to_string(),
        category: req
            .category
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Custom")
            .to_string(),
        description: req
            .description
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Custom Docker Compose template imported by user.")
            .to_string(),
        port: req
            .port
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("8080")
            .to_string(),
        color: req
            .color
            .as_deref()
            .map(str::trim)
            .filter(|s| s.starts_with('#') && s.len() <= 7)
            .unwrap_or("#171717")
            .to_string(),
        yaml,
        source_url,
    };
    list.push(item.clone());
    if let Err(e) = save_custom_templates(&list) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    (StatusCode::CREATED, Json(serde_json::json!(item))).into_response()
}

pub async fn delete_custom_template(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut list = load_custom_templates();
    let before = list.len();
    list.retain(|c| c.id != id);
    if list.len() == before {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Custom template not found" })),
        )
            .into_response();
    }
    match save_custom_templates(&list) {
        Ok(_) => (StatusCode::OK, Json(serde_json::json!({ "ok": true }))).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn templates_have_unique_ids_and_valid_yaml_header() {
        let all = all_templates();
        assert!(
            all.len() >= 40,
            "expected >=40 templates, got {}",
            all.len()
        );
        let mut seen = HashSet::new();
        for t in &all {
            assert!(seen.insert(t.id), "duplicate template id: {}", t.id);
            assert!(
                t.yaml.contains("services:"),
                "template {} missing services:",
                t.id
            );
            // Every Database / DB Admin template binds loopback by default.
            if matches!(t.category, "Databases" | "DB Admin") {
                for line in t.yaml.lines() {
                    let trimmed = line.trim();
                    if trimmed.starts_with("- \"") && trimmed.contains(':') {
                        assert!(
                            trimmed.contains("127.0.0.1:"),
                            "DB/Admin template {} must bind loopback, saw: {trimmed}",
                            t.id
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn database_catalog_covers_core_engines_and_admin_uis() {
        let ids: HashSet<&str> = all_templates().iter().map(|t| t.id).collect();
        for req in [
            "postgres",
            "postgres-17",
            "mariadb",
            "mysql",
            "redis",
            "valkey",
            "mongodb",
            "couchdb",
            "meilisearch",
            "clickhouse",
            "timescaledb",
            "pgvector",
            "qdrant",
            "influxdb",
            "neo4j",
            "adminer",
            "phpmyadmin",
            "pgadmin",
            "redisinsight",
            "mongo-express",
        ] {
            assert!(ids.contains(req), "missing required template: {req}");
        }
    }
}
