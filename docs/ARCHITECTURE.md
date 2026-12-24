# Carbon Panel Architecture

Carbon Panel is a **single static Rust binary** (~5–6 MB stripped musl) embedding a code-split **React 19 + Vite + Tailwind CSS v4** frontend via `rust-embed`. No Node, Python, or PHP runtime is required on the host.

## High-Level Layers

```text
Browser (React 19 SPA)   ──cookie/CSRF──▶  Axum HTTP / WS / SSE Router
AI Agents (/mcp)         ──OAuth/Bearer─▶  MCP Layer (Policy, Rate Limit, Approvals, Audit)
                                                 │
                                    Shared Hardened Domain Handlers
                                                 │
                    Host/Container Tools (docker, nginx, acme, iptables, fail2ban,
                         rclone, openssl, chattr, sshd, curl, journalctl)
```

## Backend Module Map (`carbon-server/src/`)

### Core & Security
- `main.rs` — CLI (`serve`, `init`, `reset-password`, `mcp-token`), router, security headers, background loops.
- `auth.rs` — Argon2id, one-time setup token, TOTP 2FA, per-session revocation, trusted-proxy checks, persistent IP ban enforcement.
- `totp.rs` — RFC 4226/6238 TOTP & single-use recovery codes.
- `paths.rs` — atomic `fsync` writes, `0600` permissions, `libc::flock` cross-process locking.
- `activity.rs`, `log.rs` — structured logging & append-only audit trail.

### Edge, Sites & Deploys
- `profile.rs`, `publish.rs`, `dns_check.rs` — dual-mode (`direct` | `tunnel`) + independent `cloudflare_enabled` toggle, Panel HTTPS, DNS readiness, unified publish.
- `sites.rs`, `site_analytics.rs` — Nginx vhosts, TLS, combined-log analytics, site log tailer.
- `certs.rs`, `acme.rs` — DER cert store + ACME HTTP-01/DNS-01 with 12h auto-renew.
- `tunnel.rs` — Cloudflare Tunnel 1-token discovery, SHA-256-verified `cloudflared` install, Quick Tunnels.
- `detect.rs`, `deploys.rs` — pure stack detector, `Dockerfile.carbon` generator, Git webhook deploys, health probes, `:prev` rollback.

### Databases & App Store
- `catalog.rs` — App Store v2 manifests (44 templates, typed `env_schema`, 16 loopback-bound DB engines, 5 DB Admin UIs).
- `docker.rs` — Unix-socket Docker client, Compose stacks, write-only `0600` `.env` manager, log redaction.
- `databases.rs` — engine detection, `.sql`/`.sql.gz` streaming dump/restore, `dump_database_to_file`.
- `db_ops.rs` — user/role/grant CRUD, CSPRNG password rotation (stdin/env), table stats, process kill, slow log, SQL console, RAM tuning.

### Pro Security Center
- `waf.rs` — native Nginx WAF & rate-limit generator with `nginx -t` auto-rollback and hit-log parser.
- `fail2ban.rs` — `fail2ban-client` manager + restart-safe persistent panel ban list.
- `tamper.rs` — SHA-256 file integrity watch + optional Linux `chattr +i` lock.
- `security_audit.rs` — 0–100 security posture score & remediations.
- `ssh_hardening.rs` — `/etc/ssh/sshd_config.d/99-carbon.conf` with `authorized_keys` lockout guard & `sshd -t` rollback.

### Ops, Monitoring, Backups & Multi-Host
- `monitors.rs` — HTTP/HTTPS/TCP uptime probes, bounded JSONL history, public read-only `/status`.
- `backups.rs`, `cloud_backup.rs`, `migration.rs` — local/scp/`db:` policies, `rclone` cloud destinations, OpenSSL AES-256 encryption (passphrase via env), checksummed migration bundles.
- `notifications.rs`, `doctor.rs`, `telemetry.rs`, `metrics.rs` — alerts (webhook/Telegram), self-check, live SSE telemetry, 7d history.
- `files.rs`, `cron.rs`, `terminal.rs`, `processes.rs`, `services.rs`, `packages.rs`, `journal.rs`, `network.rs`, `sshkeys.rs`, `search.rs`, `hosts.rs`.

### MCP Control Plane (`carbon-server/src/mcp/`)
- `mod.rs` — Streamable HTTP `/mcp` mount, global `503` kill-switch, bearer verification, rate limiting.
- `oauth.rs` — OAuth 2.1 + PKCE (`S256`) + Dynamic Client Registration (`/.well-known/*`, `/mcp/oauth/*`).
- `pair.rs` — single-use 6-char pairing codes & `/mcp/setup.sh` auto-config script.
- `tokens.rs`, `policy.rs` — hashed-at-rest scoped tokens, default-on approval flags, policy model, live session tracker.
- `approvals.rs` — digest-bound one-time passes, 15m per-tool grants, SSE event stream, `Notify` wakeup helper.
- `exec.rs`, `jobs.rs` — resource-limited shell runner + async background jobs.
- `undo.rs`, `runbook.rs` — reversible file snapshots + persistent `carbon://agent/runbook` memory.
- `tools.rs`, `rest.rs` — **104 MCP tools**, **12 live resources**, and REST management routes.
