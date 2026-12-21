<div align="center">

<img src="carbon-ui/public/logo.jpg" alt="Carbon Panel" width="76" height="76" style="border-radius:16px" />

# Carbon Panel

**Modern, lightweight self-hosted Linux server control panel.**

Manage containers, apps, databases, processes, systemd logs, firewall rules, files, backups, shell sessions, and Cloudflare Tunnels from one clean web interface.

[![UI: React + TypeScript](https://img.shields.io/badge/UI-React%2019%20%2B%20TypeScript-171717.svg)](carbon-ui)
[![Arch: ARM64 & AMD64](https://img.shields.io/badge/Arch-ARM64%20%2F%20AMD64-0070f3.svg)](#deployment)

</div>

---

## Overview

Carbon Panel pairs a **React 19 + TypeScript + Vite + Tailwind CSS v4 + Lucide + Recharts** web dashboard with a lean, single-binary Linux API server (`carbon-server`) that embeds the entire compiled frontend. It runs cleanly on full cloud VPS instances and low-power ARM64 boards alike with zero external runtime dependencies.

> **Live Verified Footprint** (Arduino UNO Q · Debian 13 Trixie `aarch64` · 3.6 GiB RAM):
> - **19 pages** across 5 workspace groups
> - **18 curated App Store apps** ready for one-click Docker Compose deploy
> - **~400 MiB total OS + Docker + Cloudflared + Carbon Panel RAM used** (`3.2 GiB` available)
> - **Content-hashed static bundle** — no stale CDN/browser cache mismatches

---

## Features

| Category | Capabilities |
|---|---|
| **Overview** | Real-time 2s SSE telemetry stream, interactive **Recharts** CPU/Memory & Network area charts (`1m`/`5m`), storage bars, service health ledger, live Top Processes preview, and recent activity feed. |
| **App Store** | 18 curated self-hosted apps (`Uptime Kuma`, `Vaultwarden`, `Dozzle`, `Homepage`, `Nginx Proxy Manager`, `Caddy`, `n8n`, `FileBrowser`, `PostgreSQL 16`, `MariaDB 11`, `Redis 7`, `SQLite Web`, `AdGuard Home`, `Stirling PDF`, `IT-Tools`, `Beszel`, `Gotify`, `Gitea`) with category filtering, search, installed detection, editable YAML drawer, and optional Cloudflare Tunnel publishing. |
| **Containers** | Form-based **Create Container** wizard, Start/Stop/Restart/Remove, slide-over Inspector Drawer (filtered live WebSocket logs, live CPU/RAM/PID stats, env & mounts inspect), plus **Compose Stacks**, **Images** (pull/prune/delete), **Volumes**, and **Networks**. |
| **Databases** | Auto-detects deployed database engines (`PostgreSQL`, `MariaDB`, `MySQL`, `Redis`, `MongoDB`, `SQLite Web`) with host port, status, and copyable connection URI templates. |
| **Deployments** | Git webhook auto-deploy pipelines with constant-time `X-Hub-Signature-256` HMAC verification, manual trigger, and build logs. |
| **Domains & Tunnels** | Cloudflare Tunnel route publisher using a scoped API token (`curl --config -` so tokens never appear in process arguments), connection test, and route removal. |
| **Processes** | Searchable, sortable Linux Task Manager (`ps`) with auto-refresh and safe signal controls (core daemons are protected). |
| **System Logs** | Structured `journalctl` viewer with systemd unit dropdown, severity filter, search, and live WebSocket tailing (`journalctl -f`). |
| **Firewall & Ports** | Live TCP/UDP listening sockets (`ss -tulpn`), active `iptables` rules reader, and firewall service status. |
| **Services** | Start, stop, and restart systemd services. |
| **Packages & Power** | Debian `apt` update checker, index refresh, searchable `dpkg-query` installed package browser, and controlled reboot/poweroff. |
| **Files** | Breadcrumb navigation, copy path, streaming drag-and-drop upload with progress bar (up to 256 MiB), multi-select bulk compress/delete, `.tar.gz`/`.zip` extract, `chmod`, image preview, and `Ctrl+S` editor. |
| **Backups** | Create timestamped `.tar.gz` snapshots of `/etc/carbon-panel`, Compose stacks, or custom paths with instant download and delete. |
| **Terminal** | Multi-tab interactive Linux PTY shell (`openpty` + `fork`) powered by vendored `xterm.js` with quick-command chips. |
| **Cron Jobs** | Create, run on demand, inspect output, and delete scheduled shell tasks. |
| **Hardware & Wi-Fi** | Network interfaces (`ip -br addr`), cached `nmcli` Wi-Fi list with signal levels, USB devices (`lsusb`), and `arduino-cli` detection. |
| **Activity & Settings** | Audit trail of panel actions, password rotation, Cloudflare API configuration, and global `Ctrl+K` command palette. |
| **AI Agents (MCP)** | Built-in **Model Context Protocol** server at `/mcp` (Streamable HTTP) so Claude Code, OpenCode, Antigravity and Cursor can deploy and operate the host. **66 tools**, **2 prompts** (`deploy_project`, `diagnose_host`) and a set of read-only **resources** (`carbon://system/…`), grouped by scoped bearer tokens (`read` / `files` / `deploy` / `exec` / `admin`); mutating calls audit-logged; guarded shell exec (timeout + output cap + concurrency limit); per-token rate limiting; paste-ready per-client connection snippets. |

---

## Architecture

```mermaid
flowchart LR
    Browser["Browser / Mobile"] --> CF["Cloudflare Tunnel + Access (optional)"]
    CF --> Server["carbon-server\n(Embedded React UI + REST/WS/SSE API)"]
    Browser -->|LAN| Server
    Server --> Docker["docker.sock\n(Containers, Stacks, Images, Logs, Stats)"]
    Server --> Linux["Linux Host\n(ps, journalctl, ss, iptables, apt, systemd, PTY)"]
    Server --> Config["/etc/carbon-panel/\n(0600 JSON configs & activity log)"]
```

For full details see [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

---

## AI Agents (MCP)

Carbon Panel ships a **Model Context Protocol** server inside the same binary, so an AI coding agent can inspect and operate the host directly — read telemetry and logs, write files, `docker compose up` a full project, register deploys and open Cloudflare Tunnel routes.

- **Transport** — Streamable HTTP at `POST/GET /mcp` (one server session per client).
- **Auth** — scoped bearer tokens (`Authorization: Bearer cbn_…`). Tokens are SHA-256 hashed at rest in `/etc/carbon-panel/mcp-tokens.json`, optionally expiring, and revocable at any time.
- **Scopes** — `read` (telemetry, containers, logs, packages, files-read), `files` (filesystem writes), `deploy` (compose, services, deploy pipelines, cron, backups, tunnels), `exec` (guarded `run_command`), `admin` (power, process signals). `admin` implies every scope; `tools/list` is filtered so a token only ever sees the tools it may call.
- **Safety** — every tool reuses the same hardened domain handlers the web UI calls (allowlists, path sandboxing, protected-process guards). Mutating calls are written to the panel activity log; `run_command` is bounded by a wall-clock timeout, output cap and a global concurrency semaphore, and killed by process group on timeout; the `/mcp` endpoint is rate-limited per token (default 120 req/min).
- **Situational awareness** — the `host_overview` tool returns a single aggregated snapshot (telemetry + counts of containers, stacks, deploy pipelines, cron jobs, backups, tunnel routes, ports and services), and `host_capabilities` reports installed runtimes and headroom, so an agent learns the VPS in one call instead of ten.
- **Prompts & resources** — beyond tools, tokens holding the `read` scope also get two agent-facing **prompts** (`deploy_project`, `diagnose_host`) that compose a tool-aware plan from their arguments, and a set of read-only **resources** (`carbon://system/overview`, `carbon://system/capabilities`, `carbon://system/telemetry`, `carbon://system/activity`, `carbon://system/services`, `carbon://system/ports`, `carbon://mcp/info`, plus the `carbon://journal/{unit}` template) that stream live host state as JSON. Non-`read` tokens receive an empty list and a `-32602` error on direct access.

### 1. Mint a token

From the panel, open **Admin → AI Agents**, or use the CLI:

```bash
sudo carbon mcp-token create --name opencode --scopes read,files,deploy,exec --days 90
# prints the cbn_… token exactly once — copy it now
sudo carbon mcp-token list
sudo carbon mcp-token revoke --id <token-id>
```

### 2. Connect a client

Point the client at `https://<your-panel-host>/mcp`. The **AI Agents** page renders ready-to-paste snippets; the essentials are:

| Client | Where | Key fields |
|---|---|---|
| **Claude Code** | `.mcp.json` | `{ "mcpServers": { "carbon": { "type": "http", "url": "…/mcp", "headers": { "Authorization": "Bearer cbn_…" } } } }` — or `claude mcp add --transport http carbon …/mcp --header "Authorization: Bearer cbn_…"` |
| **OpenCode** | `~/.config/opencode/opencode.json` | `{ "mcp": { "servers": { "carbon": { "type": "remote", "url": "…/mcp", "oauth": false, "headers": { "Authorization": "Bearer cbn_…" } } } } }` |
| **Antigravity** | `~/.gemini/config/mcp_config.json` | `{ "mcpServers": { "carbon": { "serverUrl": "…/mcp", "headers": { "Authorization": "Bearer cbn_…" } } } }` |
| **Cursor / other HTTP clients** | client config | `{ "mcpServers": { "carbon": { "url": "…/mcp", "headers": { "Authorization": "Bearer cbn_…" } } } }` |

### 3. Configuration

| Env var | Default | Purpose |
|---|---|---|
| `CARBON_MCP_WORKSPACE` | first of `/root`, `/home/arduino`, `/srv`, `/opt` | Default `run_command` working directory (agents deploy projects here) |
| `CARBON_MCP_EXEC_TIMEOUT` | `300` | Default command timeout (seconds) |
| `CARBON_MCP_EXEC_MAX_TIMEOUT` | `1800` | Hard ceiling a caller may request |
| `CARBON_MCP_EXEC_MAX_OUTPUT` | `1048576` | Max captured stdout/stderr bytes (1 MiB) |
| `CARBON_MCP_EXEC_CONCURRENCY` | `4` | Max concurrent `run_command` invocations |
| `CARBON_MCP_MAX_BODY` | `16777216` | Max MCP request body (16 MiB) |
| `CARBON_MCP_ALLOWED_HOSTS` | _unset_ | Comma-separated `Host` allowlist for DNS-rebinding protection when the panel is behind a domain (unset ⇒ validation disabled, bearer token is the sole gate) |
| `CARBON_MCP_RATE_LIMIT` | `120` | Max `/mcp` requests per minute per bearer token; set to `0` to disable |

See [docs/API.md](docs/API.md#ai-agents-mcp) for the token REST endpoints.

---

## Quick Start

### 1. Build Frontend & Server

```bash
# Build React + TypeScript UI into carbon-ui/dist/
cd carbon-ui
npm install
npm run build

# Run backend unit tests & build release binary
cd ../carbon-server
cargo test
cargo build --release
```

### 2. Cross-Compile for ARM64 (`aarch64-unknown-linux-musl`)

```bash
rustup target add aarch64-unknown-linux-musl
cd carbon-server
CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld \
  cargo build --release --target aarch64-unknown-linux-musl
```

### 3. Initialize & Run

```bash
sudo install -m 0755 target/release/carbon /usr/local/bin/carbon
sudo carbon init --user admin --password "strong-password" --bind 0.0.0.0:18080
sudo carbon serve
```

See [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md) for the systemd service unit, firewall hardening, and Cloudflare Tunnel setup.

---

## Documentation

- [Architecture](docs/ARCHITECTURE.md) — system layout, security model, and frontend/backend boundaries
- [API Reference](docs/API.md) — every REST, SSE, and WebSocket endpoint
- [Deployment Guide](docs/DEPLOYMENT.md) — systemd, Cloudflare Tunnel + Access, firewall, and backups
- [Development Guide](docs/DEVELOPMENT.md) — local setup, testing, cross-compilation, and UI workflow
