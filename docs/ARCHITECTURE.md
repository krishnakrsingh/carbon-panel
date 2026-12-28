# Architecture

## Process model

`carbon` is one Tokio/Axum process. On startup it loads the config from `CARBON_CONFIG_DIR` (default `/etc/carbon-panel`), parses `CARBON_BIND` (or the configured bind; loopback in first-run setup mode), spawns background loops, installs the MCP state, and serves the router with `ConnectInfo` for IP allowlisting and rate limiting.

Background tasks: cron scheduler, metrics sampler, notification rule checker, backup policy scheduler, ACME renewer, and uptime monitor loop.

## Request flow

1. `security_headers` middleware applies CSP, HSTS and frame options to every response.
2. Public routes (`/livez`, `/healthz`, `/status`, `/api/auth/setup`, `/api/auth/login`, webhook, MCP/OAuth discovery) are registered on the outer router.
3. `protected` router holds all authenticated REST endpoints and the operator MCP token API, wrapped in `auth::require_auth` via `route_layer`:
   - CSRF origin check,
   - optional IP/CIDR allowlist,
   - `HttpOnly` HMAC-signed `carbon_session` cookie verification.
4. Unmatched paths go to `ui::static_handler`. Unknown `/api/*`, `/mcp/*`, and `/ws/*` paths return JSON `404` instead of the SPA shell; everything else serves embedded files from `carbon-ui/dist` with an `index.html` fallback for client-side routes.

## Frontend

React 19 + TypeScript SPA built with Vite and Tailwind CSS v4; `dist/` is embedded into the binary with `rust-embed` so the deployed surface is a single static binary. Live telemetry uses SSE, container logs/journal/terminal use WebSockets, and all other operations use JSON REST calls through `src/lib/api.ts`. A service worker (`public/sw.js`) caches content-hashed assets but always fetches the HTML shell and API responses from the network.

## State & security boundaries

- **Config/state:** `0600` JSON files under `CARBON_CONFIG_DIR` (auth config, MCP tokens, deploy/cron/backup registries, activity log). Bulk data (compose stacks, backups, site docroots) lives under `CARBON_DATA_DIR` or `$HOME/server-data`.
- **Secrets:** Argon2id password hashes, HMAC session secret, TOTP secret, and hashed single-use recovery codes. Compose `.env` files are write-only (`0600`) and never echoed through the API.
- **Sandboxing:** file operations reject traversal and protected roots; process signals refuse PID ≤ 2 and core daemons; MCP command execution is bounded by timeout, output cap, and a concurrency semaphore; firewall edits support dry-run and an SSH lockout guard.
- **First-run:** without `CARBON_ADMIN_PASSWORD` the panel binds to `127.0.0.1:18080` with a one-time setup token in the journal; setup locks permanently once initialized.

## External integrations

Docker Engine via `/var/run/docker.sock`, systemd/journald, Nginx, `apt`/`dpkg`, `iptables`, `fail2ban-client`, `rclone`, `cloudflared`/Cloudflare API, Let's Encrypt ACME v2 (HTTP-01 / DNS-01), and GitHub Releases (version check and verified self-update).
