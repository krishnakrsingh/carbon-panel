<div align="center">

<img src="docs/assets/banner.svg" alt="Carbon Panel — one binary, your whole server, your agents at the wheel" width="880" />

# Carbon Panel

**A featherweight, self-hosted Linux control panel in a single Rust binary.**

Manage containers, apps, sites, databases, logs, firewall, files, backups, shell sessions and Cloudflare Tunnels from one calm web UI — and let AI agents operate the same host safely over MCP.

[![License: MIT](https://img.shields.io/badge/License-MIT-171717.svg)](LICENSE)
[![Backend: Rust](https://img.shields.io/badge/Backend-Rust%20%C2%B7%20Axum-000000.svg)](carbon-server)
[![UI: React 19 + TypeScript](https://img.shields.io/badge/UI-React%2019%20%2B%20TypeScript-171717.svg)](carbon-ui)
[![Platform: Linux ARM64 / AMD64](https://img.shields.io/badge/Platform-Linux%20ARM64%20%2F%20AMD64-0070f3.svg)](#quick-start)
[![AI: MCP ready](https://img.shields.io/badge/AI-MCP%20ready-6f42c1.svg)](#ai-agents-mcp)
[![CI](https://github.com/krishnakrsingh/carbon-panel/actions/workflows/build.yml/badge.svg)](https://github.com/krishnakrsingh/carbon-panel/actions/workflows/build.yml)
[![Latest release](https://img.shields.io/github/v/release/krishnakrsingh/carbon-panel?color=00c48c)](https://github.com/krishnakrsingh/carbon-panel/releases)

</div>

---

## Why Carbon?

Most control panels assume a big x86 VPS, a LAMP stack and a public login page. Carbon assumes **one operator, one host, and no wasted resources**:

- **One static binary.** The React UI is compiled into `carbon-server`. No Node or Python runtime on the host, no reverse-proxy hop, no asset drift.
- **Runs on the edge.** Verified on an Arduino UNO Q (ARM64, Debian 13, 3.6 GiB RAM): ~400 MiB for the whole OS + Docker + cloudflared + panel.
- **Agent-native.** A built-in MCP server with scoped bearer tokens lets Claude Code, OpenCode, Cursor or Antigravity inspect and operate the host through the same hardened handlers as the UI.
- **Private by default.** Designed for LAN, loopback, or Cloudflare Tunnel + Access — not a public panel.
- **Docker-first.** Containers, Compose stacks, an app store, and Cloudflare Tunnel publishing instead of a legacy LAMP installer.
- **MIT licensed.** No Pro tier, no seat counting, no feature paywall.

## Get started in 2 minutes

```bash
# 1 · Install (checksum-verified, keeps a rollback copy of any previous binary)
curl -fsSL https://raw.githubusercontent.com/krishnakrsingh/carbon-panel/main/packaging/install.sh | sudo CARBON_REPO=krishnakrsingh/carbon-panel bash
```

```text
2 · Open http://<your-vps>:18080 — the first-run setup wizard creates your admin
      (it closes forever once an account exists; the panel refuses insecure defaults)
3 · Put it behind Cloudflare Tunnel + Access — no open panel port, free HTTPS,
      and a second login layer before anyone reaches Carbon (docs/DEPLOYMENT.md)
4 · Connect your agent (Claude Code / OpenCode / Cursor) with a scoped MCP token —
      see [AI Agents](#ai-agents-mcp) below, then tell it: "deploy my repo"
```

That's the whole loop: **buy a VPS → tunnel it → connect your agent → ship projects.** Everything else in the feature map is depth on top of that path.

## Feature map

| Area | What you get |
|---|---|
| **Overview** | 2s SSE telemetry, CPU/memory/network charts, storage bars, service health, top processes, activity feed |
| **App Store** | 18 curated self-hosted apps (Uptime Kuma, Vaultwarden, Dozzle, Homepage, Nginx Proxy Manager, Caddy, n8n, FileBrowser, PostgreSQL 16, MariaDB 11, Redis 7, SQLite Web, AdGuard Home, Stirling PDF, IT-Tools, Beszel, Gotify, Gitea) with one-click Compose deploy |
| **Containers** | Create wizard, start/stop/restart/remove, live logs + CPU/RAM/PID stats, inspect drawer, Compose stacks with per-stack `.env` manager (write-only secrets) and one-click domain publish, images, volumes, networks |
| **Sites & TLS** | Nginx vhosts, Let's Encrypt ACME (HTTP-01 / DNS-01), certificate store with expiry tracking and auto-renew |
| **Domains & Tunnels** | Cloudflare Tunnel route publishing with scoped API tokens, connection test, route removal |
| **Databases** | Auto-detects PostgreSQL/MariaDB/MySQL/Redis/MongoDB/SQLite Web containers, plus SQL database list/create/drop and SQL dump-download / restore-upload (DB credentials never leave the container) |
| **Deployments** | Git pipelines (Compose / Dockerfile / static targets, branch picker, build command, per-pipeline env) with constant-time `X-Hub-Signature-256` HMAC webhooks, manual trigger and logs |
| **Files** | Breadcrumbs, streaming drag-and-drop upload (256 MiB), multi-select compress/delete, `.tar.gz`/`.zip` extract, `chmod`, previews and `Ctrl+S` editor |
| **Backups** | Manual snapshots plus scheduled policies with retention, restore with tar-entry safety validation, download and delete |
| **Terminal** | Multi-tab PTY over WebSocket (`xterm-256color`) with quick-command chips |
| **System** | Process manager with protected daemons, systemd services, structured `journalctl` viewer with live tail, APT/DPKG, power actions |
| **Network** | Listening sockets (`ss -tulpn`), iptables rule reader, firewall status, Wi-Fi scan, USB devices |
| **Cron & SSH** | Scheduled shell jobs with on-demand runs and output, authorised-keys manager |
| **Security** | Argon2id (12+ chars, fail-closed config — no default credentials), revocable server-side sessions, TOTP 2FA, per-IP login throttling, CSRF/origin guard, CSP + security headers, IP allowlists, `0600` secrets, atomic state writes |
| **Operations** | Doctor self-check, notification centre (Telegram / webhook), historical metrics, audit trail, `Ctrl+K` palette |
| **AI Agents** | MCP server at `/mcp` with 72 tools, 2 prompts, read-only resources, scoped tokens and operator approval gates |

Everything in progress or planned lives in the [Feature Tracker](docs/FEATURE_TRACKER.md).

## Architecture

```mermaid
flowchart LR
    Browser["Browser / Mobile"] --> CF["Cloudflare Tunnel + Access (optional)"]
    CF --> Server["carbon-server<br/>Embedded React UI + REST / WS / SSE / MCP"]
    Browser -->|LAN| Server
    Server --> Docker["docker.sock<br/>containers, stacks, images, logs, stats"]
    Server --> Linux["Linux host<br/>ps, journalctl, ss, iptables, apt, systemd, PTY"]
    Server --> Config["/etc/carbon-panel/<br/>0600 JSON configs and activity log"]
```

Single process, no sidecar runtime: `main.rs` wires one Axum router that serves the API, the WebSocket channels, the MCP endpoint and the embedded frontend. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the module layout and security boundaries.

### Real-time channels

| Channel | Transport | Source |
|---|---|---|
| Telemetry | SSE, 2s snapshots | `/proc/stat`, `/proc/meminfo`, `/proc/loadavg`, `/proc/net/dev`, thermal zones, `statvfs` |
| Container logs | WebSocket | `docker logs -f --tail 120` |
| System logs | WebSocket | `journalctl -f` |
| Shell | WebSocket | Linux PTY (`openpty` + `fork`) |

## AI Agents (MCP)

Carbon ships a **Model Context Protocol** server inside the same binary, so a coding agent can read telemetry and logs, write files, `docker compose up` a project, register deploys and open Cloudflare Tunnel routes.

- **Transport** — Streamable HTTP at `POST/GET /mcp` (one server session per client).
- **Auth** — scoped bearer tokens (`Authorization: Bearer cbn_…`), SHA-256 hashed at rest in `/etc/carbon-panel/mcp-tokens.json`, optionally expiring and revocable.
- **Scopes** — `read` · `files` · `deploy` · `exec` · `admin` (`admin` implies all; `tools/list` is filtered per token).
- **Safety** — every tool reuses the hardened domain handlers (allowlists, path sandbox, protected processes). Mutations are audit-logged; `run_command` is bounded by a wall-clock timeout, output cap and concurrency semaphore, and killed by process group. `/mcp` is rate-limited per token (default 120 req/min).
- **Situational awareness** — `host_overview` aggregates telemetry and counts in one call; `host_capabilities` reports installed runtimes and headroom.
- **Prompts & resources** — `deploy_project`, `diagnose_host`, plus `carbon://system/*` resources streaming live host state as JSON.

### 1. Mint a token

From **Admin → AI Agents**, or the CLI:

```bash
sudo carbon mcp-token create --name opencode --scopes read,files,deploy,exec --days 90
sudo carbon mcp-token list
sudo carbon mcp-token revoke --id <token-id>
```

The `cbn_…` token is printed exactly once.

### 2. Connect a client

Point the client at `https://<your-panel-host>/mcp`. The AI Agents page renders paste-ready snippets.

| Client | Config file | Key fields |
|---|---|---|
| **Claude Code** | `.mcp.json` | `{ "mcpServers": { "carbon": { "type": "http", "url": "…/mcp", "headers": { "Authorization": "Bearer cbn_…" } } } }` |
| **OpenCode** | `~/.config/opencode/opencode.json` | `{ "mcp": { "servers": { "carbon": { "type": "remote", "url": "…/mcp", "oauth": false, "headers": { "Authorization": "Bearer cbn_…" } } } } }` |
| **Antigravity** | `~/.gemini/config/mcp_config.json` | `{ "mcpServers": { "carbon": { "serverUrl": "…/mcp", "headers": { "Authorization": "Bearer cbn_…" } } } }` |
| **Cursor / other HTTP clients** | client config | `{ "mcpServers": { "carbon": { "url": "…/mcp", "headers": { "Authorization": "Bearer cbn_…" } } } }` |

### 3. Configuration

| Env var | Default | Purpose |
|---|---|---|
| `CARBON_MCP_WORKSPACE` | first of `/root`, `/home/arduino`, `/srv`, `/opt` | Default `run_command` working directory |
| `CARBON_MCP_EXEC_TIMEOUT` | `300` | Default command timeout (seconds) |
| `CARBON_MCP_EXEC_MAX_TIMEOUT` | `1800` | Hard ceiling a caller may request |
| `CARBON_MCP_EXEC_MAX_OUTPUT` | `1048576` | Max captured stdout/stderr bytes |
| `CARBON_MCP_EXEC_CONCURRENCY` | `4` | Max concurrent `run_command` invocations |
| `CARBON_MCP_MAX_BODY` | `16777216` | Max MCP request body (16 MiB) |
| `CARBON_MCP_ALLOWED_HOSTS` | _unset_ | Comma-separated `Host` allowlist for DNS-rebinding protection |
| `CARBON_MCP_RATE_LIMIT` | `120` | `/mcp` requests per minute per token; `0` disables |

See [docs/API.md](docs/API.md#ai-agents-mcp) for the token REST endpoints.

## Build from source

### Build

```bash
# Frontend -> carbon-ui/dist (embedded at compile time)
cd carbon-ui
npm install
npm run build

# Backend
cd ../carbon-server
cargo test
cargo build --release
```

### Cross-compile for ARM64

```bash
rustup target add aarch64-unknown-linux-musl
cd carbon-server
CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld \
  cargo build --release --target aarch64-unknown-linux-musl
```

### Install and run

```bash
sudo install -m 0755 target/release/carbon /usr/local/bin/carbon
sudo carbon init --user admin --password "12+-character-password" --bind 127.0.0.1:18080   # loopback by default; widen behind a firewall/tunnel
# …or skip init: with no config the panel starts in setup mode and the web UI shows a first-run wizard
sudo carbon serve
```

Or use the one-line installer (`packaging/install.sh`, checksum-verified with rollback). For systemd, firewall hardening and Cloudflare Tunnel setup, see [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md).

## Project layout

```text
carbon-panel/
├── carbon-server/     # Rust backend: API, WebSockets, MCP, embedded UI
├── carbon-ui/         # React 19 + TypeScript + Vite + Tailwind v4
├── docs/              # Architecture, API, deployment, development, tracker
└── .github/           # CI, issue/PR templates, labels
```

## Documentation

| Doc | Contents |
|---|---|
| [Architecture](docs/ARCHITECTURE.md) | Module layout, real-time channels, caching, security boundaries |
| [API Reference](docs/API.md) | Every REST, SSE, WebSocket and MCP endpoint |
| [Deployment](docs/DEPLOYMENT.md) | systemd, Cloudflare Tunnel + Access, firewall, backups |
| [Development](docs/DEVELOPMENT.md) | Local setup, testing, cross-compilation, UI workflow |
| [Feature Tracker](docs/FEATURE_TRACKER.md) | Every feature area with priority, test criteria and live status |
| [Competitive Analysis](docs/COMPETITIVE.md) | Carbon vs 1Panel / aaPanel / Coolify / Dokploy — where we win, where we don't |

## Contributing

Issues and pull requests are welcome. Use the issue templates, keep changes focused, and run `cargo test` plus `npm run build` before opening a PR. Labels follow `type:*`, `priority:*`, `area:*` and `status:*` conventions (see [`.github/labels.yml`](.github/labels.yml)).

## License

[MIT](LICENSE) © Krishna Kumar Singh
