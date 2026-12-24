# Carbon Panel

**A single ~5 MB static Rust binary that runs your Linux VPS and dedicated cloud servers — with a free Pro-grade control panel, 16 database engines, native WAF, uptime monitoring, cloud backups, and a built-in 104-tool MCP server for AI coding agents.**

> Built for production servers. Engineered in Rust. Zero paywalls. MIT licensed.

---

## Why Carbon Panel?

Traditional panels (aaPanel, 1Panel, cPanel) are heavy, ship upsell tiers for WAF/security/monitoring, and bolt AI on as an afterthought. PaaS stacks (Coolify, Dokploy) need ~2 GB of RAM before your first app boots.

**Carbon Panel** compiles the entire Axum backend and React 19 UI into **one static binary** (x86_64 & ARM64 musl). You get full production server control with a fraction of the RAM overhead. Connect Antigravity, Claude Code, OpenCode, or Cursor directly over `/mcp` with **OAuth 2.1 + PKCE** or a **10-second pairing command**, and keep dangerous calls behind **operator approval gates**.

---

## Highlights

- **Agent-Native MCP (`/mcp`)**
  - **104 tools** + **12 live resources** sharing the same hardened handlers as the web UI.
  - **OAuth 2.1 + PKCE (`S256`) + Dynamic Client Registration** (`/.well-known/oauth-authorization-server`).
  - **1-command Magic Pairing** (`curl ... /mcp/setup.sh?code=... | bash`) — auto-merges into Antigravity & Cursor configs with `.bak` backup.
  - **Scoped hashed bearer tokens** (`read`, `files`, `deploy`, `exec`, `admin`), per-token rate limits, **default-on approval gates** for privileged scopes, **SSE live approval inbox**, **Allow Once / Allow 15m**, and a **global Pause-All kill-switch** (`503`).
  - **Async background jobs** (`start_job`, `list_jobs`, `tail_job_logs`, `kill_job`), surgical **`patch_file`** with **undo snapshots**, **`host_triage`**, and persistent **`carbon://agent/runbook`** memory.
- **Flexible Edge & Networking**
  - **Direct HTTPS (default):** Nginx reverse proxy, Let's Encrypt ACME (HTTP-01 / DNS-01), Panel HTTPS wizard, and DNS readiness checks.
  - **Optional Cloudflare Tunnel integration:** enable anytime in Settings alongside Nginx — 1-token discovery, SHA-256-verified `cloudflared` bootstrap, and zero-account Quick Tunnels (`trycloudflare.com`).
- **44 App Store v2 Templates & Full Database Suite**
  - **16 loopback-bound DB engines:** PostgreSQL 16/17, MariaDB 11, MySQL 8.4, SQLite Web, Redis 7, Valkey 8, MongoDB 7, CouchDB 3, Meilisearch, ClickHouse, TimescaleDB, pgvector, Qdrant, InfluxDB 2, Neo4j 5.
  - **5 DB Admin UIs:** Adminer, phpMyAdmin, pgAdmin 4, RedisInsight, Mongo Express.
  - **Deep DB workstation:** user/role/grant CRUD, CSPRNG password rotation (stdin/env only — never argv), `.sql` & `.sql.gz` streaming dump/restore, table stats, active query list & kill, slow-log tail, RAM tuning hints, and a read-only-by-default SQL console.
- **Free Pro Security Center**
  - **0–100 Security Posture Audit** (`A`–`D` grade) with actionable remediations.
  - **Native Nginx WAF** — rate limiting, SQLi/XSS/LFI/bot/dotfile/xmlrpc/hotlink guards, `nginx -t` auto-rollback, hit-log parser (`403`/`429`/`444`), and 1-click IP ban.
  - **Fail2ban & Persistent Panel Bans** — survive restarts and enforce immediately at `/api/auth/login`.
  - **Tamper Protection** — pure-Rust SHA-256 baseline hashing + diffing + optional Linux `chattr +i` lock.
  - **SSH Hardening** — safe drop-in writer with `authorized_keys` lockout guard and `sshd -t` rollback.
- **Zero-Config Deploys, Monitoring & Cloud Backups**
  - **3-step Git Deploy Wizard:** stack auto-detection (Node/Python/Go/Static/Docker/Compose), safe `Dockerfile.carbon` generator, health probes, auto-publish, deploy history, and `:prev` rollback.
  - **Uptime Monitors** — HTTP/HTTPS/TCP probes, latency & uptime %, and optional public read-only `/status`.
  - **Site Analytics** — pure-Rust Nginx access log breakdown (status buckets, top paths, top IPs, bots).
  - **Backups & Migration** — scheduled local/scp/`db:<container>:<dbname>` `.sql.gz` policies, `rclone` cloud destinations (R2, S3, MinIO, B2, WebDAV, SFTP), OpenSSL AES-256 encryption (passphrase via env), and checksummed whole-host migration bundles.
  - **Multi-Server Switcher** — manage all of your production servers and cloud nodes from one UI.
- **Private-by-Default Hardening**
  - Loopback-only first-run setup (`127.0.0.1:18080`) gated by a one-time setup token logged on startup.
  - Argon2id passwords, TOTP 2FA + single-use recovery codes, per-session revocable cookies, CSRF Origin guard, CSP/HSTS headers, `0600` secrets, atomic `fsync` writes, and `flock` cross-process locking.

---

## Quick Install (Debian / Ubuntu)

```bash
curl -fsSL https://raw.githubusercontent.com/krishnakrsingh/carbon-panel/main/packaging/install.sh | sudo bash
```

Then grab your one-time setup token and forward port `18080` over SSH:

```bash
sudo journalctl -u carbon | grep -i "setup token"
ssh -L 18080:127.0.0.1:18080 user@your-server
```

Open `http://127.0.0.1:18080` in your browser to finish setup.

---

## Connecting an AI Agent (10 Seconds)

1. Open **Admin → AI Agents** in Carbon Panel.
2. Click **Pair in 10s** and run the printed one-liner on your machine — or point any OAuth-capable MCP client straight at `https://<your-panel>/mcp`.

---

## Repository Layout

```text
carbon-panel/
├── carbon-server/     # Rust / Axum backend + embedded UI + MCP control plane
│   └── src/
│       ├── mcp/       # Streamable HTTP MCP, OAuth 2.1, pairing, approvals, jobs, undo, runbook
│       └── *.rs       # Domain modules (databases, db_ops, catalog, waf, fail2ban, tamper, ...)
├── carbon-ui/         # React 19 + Vite + Tailwind CSS v4 (code-split lazy pages)
│   ├── src/           # UI source
│   └── dist/          # Embedded static bundle (compiled into binary via rust-embed)
├── packaging/         # Hardened systemd unit & SHA-256-verified installer
├── docs/              # Architecture, API, Deployment, Development, Competitive, Tracker
└── .github/workflows/ # CI: ui build, fmt, clippy -D warnings, tests, audit, musl releases
```

---

## Local Development

```bash
# 1. Build the UI bundle
cd carbon-ui && npm install && npm run build

# 2. Check, lint, test, and run the backend
cd ../carbon-server
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo run --locked
```

---

## Documentation

- [Documentation Index](docs/README.md)
- [Architecture](docs/ARCHITECTURE.md)
- [API & MCP Reference](docs/API.md)
- [Deployment](docs/DEPLOYMENT.md)
- [Development](docs/DEVELOPMENT.md)
- [Competitive Comparison](docs/COMPETITIVE.md)
- [Feature Tracker](docs/FEATURE_TRACKER.md)

---

## License

MIT — see [LICENSE](LICENSE).
