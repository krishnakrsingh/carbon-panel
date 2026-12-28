# Feature Tracker

Status of features shipped in Carbon Panel 2.x. Outstanding competitive
gaps are tracked separately in [GAP_TRACKER.md](GAP_TRACKER.md).

## Core panel

- Single static Rust binary (Axum) with embedded React UI, systemd unit (`packaging/carbon.service`)
- First-run web setup wizard with one-time loopback setup token; headless `carbon init`
- Argon2id auth, HMAC session cookies, TOTP 2FA + recovery codes, IP allowlist, session listing/revocation
- Live telemetry (SSE), history charts, system doctor/diagnostics, activity log
- Host management: hostname/timezone/power, packages, services, processes, journal logs, firewall editor (dry-run + lockout guard), ports/Wi-Fi/hardware views

## Containers & apps

- Docker containers (list/create/start/stop/restart/remove/inspect/logs/stats/upgrade), images, volumes, networks, registries, disk usage
- Compose stacks: deploy from YAML, write-only `.env` (0600), stack env/publish, YAML editor
- 44 curated app templates + custom templates (paste YAML or import from GitHub URL)
- Git auto-deploy pipelines: repo detection, branches picker, deploy keys, HMAC webhooks, sync/async trigger, live SSE logs, cancel, rollback, history

## Websites & TLS

- Nginx sites (static/proxy), config editor with `nginx -t` rollback, proxy rules, options (redirects, HTTPS force, HSTS, CORS, gzip, SPA fallback, basic auth)
- ZIP upload to docroot, access-log analytics
- Certificate store + Let's Encrypt ACME (HTTP-01/DNS-01), account management, renewal, revoke
- Panel-domain reverse proxy with auto-ACME, unified publish (direct/Tunnel), Cloudflare Tunnel publishing (discover/bootstrap/routes/DNS/quick tunnels)

## Data & operations

- 16 database engines (loopback-bound), databases/users/grants, password rotation, dump/restore, SQL query runner (read-only guard), tuning/stats/processes/slow-log, web admin UIs
- Local backups + policies, `rclone` cloud destinations (encrypted), migration export/import, backup verify on restore (unsafe-archive rejection)
- Uptime monitors + public `/status` page, cron scheduler, notifications (webhook/Discord/Slack/Gotify/ntfy/Telegram), multi-host registry
- File manager (browse/edit/upload/download/compress/extract/search/trash/chmod, protected system-path guards), PTY web terminal
- Security suite: WAF, Fail2ban, tamper watches + `chattr` lock, security audit + fixes, SSH hardening, SSH keys, VPN/Tailscale status

## MCP server

- Streamable-HTTP `/mcp` with OAuth 2.1 (PKCE S256, Dynamic Client Registration), pairing codes + `setup.sh`
- Scoped bearer tokens (`read/files/deploy/exec/admin`), approval gates, global pause, undo snapshots, async jobs, runbook, rate limiting
- In-panel self-update from GitHub Releases with SHA-256 verification and `.bak` rollback
