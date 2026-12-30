# Architecture

## Shape

One Rust binary (`carbon`) serves:

- the REST API under `/api/*` (cookie-authenticated),
- the Streamable-HTTP MCP endpoint at `/mcp` (bearer-token authenticated),
- the embedded React SPA and static assets,
- health probes (`/livez`, `/readyz`, `/healthz`).

State lives in a `0600` directory (`/etc/carbon-panel` by default, override `CARBON_CONFIG_DIR`): `redb` (`state.redb`) is authoritative for JSON-shaped config, with best-effort JSON mirrors for migration/rollback. Activity/metrics logs are append-only. Separate `0600` JSON files hold MCP tokens (hashed), approvals, and pause settings.

## Source layout (`carbon-server/src`)

| Path | Role |
| --- | --- |
| `main.rs` | Bootstrap only: CLI, load auth, bind, spawn tasks, build router, serve. |
| `app/` | Router assembly, `AppState`, middleware (security headers), health, startup tasks, CLI. |
| `core/` | `error` (`CarbonError`), `exec` (bounded command runner), `time`, `validate`, `log`. |
| `platform/` | `paths` (env-overridable dirs, file locks, atomic writes), `distro`, `docker_client` (raw Unix-socket HTTP client). |
| `store/` | `state_db` repository over `redb` + JSON mirrors. |
| `features/` | Domain modules; each owns its routes and handlers. |

Feature modules:

- `identity` — admin auth (Argon2id), sessions, TOTP, IP allowlist, SSH keys, CSRF/origin checks.
- `mcp` — the agent control plane: bearer tokens, OAuth 2.1 + PKCE, pairing, presets/toolsets, approvals, pause switch, async jobs, guarded `exec`, undo snapshots, tool handlers + resources.
- `deploys` — Git deploy pipelines (detect, build, stream logs, webhooks), GitHub integration, rollback.
- `containers` — Docker lifecycle, Compose stacks, images, networks, volumes, registries.
- `databases` — engine provisioning, users/grants, dumps/restores (loopback-bound by default).
- `sites` / `edge` — Nginx vhosts, Let's Encrypt (HTTP-01 + DNS-01), Cloudflare DNS/zone/tunnel helpers.
- `backups` — local + rclone cloud backups, policies, encryption, host migration.
- `security` — WAF snippets, Fail2ban, tamper flags, firewall editors, SSH hardening, audit.
- `observability` — telemetry metrics, monitors, notifications, journal viewer, activity log, doctor.
- `host` — files, processes, services, packages, cron, PTY terminal, hardware/network info.
- `catalog` — app templates.

The UI (`carbon-ui/src`) is React 19 + Vite + Tailwind + CodeMirror/xterm, built to `carbon-ui/dist` and embedded with `rust-embed` at compile time.

## Request flow

1. `app/router.rs` merges public routes, the protected router, CLI/REST MCP management, and the MCP endpoint.
2. Protected routes pass through `identity::auth::require_auth`: origin/CSRF check, optional IP allowlist, cookie session verification.
3. `/mcp` passes through `mcp::require_mcp_auth`: global pause check, bearer verification (SHA-256 hash + revocation/expiry), per-token rate limit, session tracking, and attaches an `McpAuth` principal to request extensions.
4. Tool calls run through `guard!` / `guard_tool!` (scope + preset/toolset check), optional `approval_gate!`, then the same domain logic the UI uses; mutating calls are recorded in the activity log.

## MCP tools and presets

Tools are defined with `rmcp` `#[tool]` handlers. `toolsets.rs` maps tools to domains and defines presets (`launchpad` default ~20 tools, `observer`, `deployer`, `files`, `operator`, `full`). A token's preset/toolsets filter `tools/list`; connection query parameters can only narrow further. Each tool declares its required scope in `tools_support::required_scope`.

## Execution safety

`mcp/exec.rs` runs `run_command` through `/bin/sh -lc` with: absolute traversal-free cwd validation, wall-clock timeout with process-group kill, stdout/stderr byte caps, global concurrency semaphore, and a hard deny-list checked before spawn for catastrophic commands.

## Launch orchestration (`launch_app`)

`launch_app` sequences existing domain handlers and records one composite undo entry:

1. `detect_repo_url` inspects the repo (clone, stack detect, port).
2. If a database is requested: `docker network create carbon-apps` (shared user-defined network), one DB container bound on host loopback with its engine-specific data volume path, connected to `carbon-apps`, and a connection URL using the DB **container hostname** injected into the pipeline's `0600` `.env`. App containers join `carbon-apps` (`docker run --network` for Dockerfiles; generated compose override setting `default` to external `carbon-apps`), so the hostname resolves while host tooling still reaches the DB via `127.0.0.1:<port>`.
3. Deploy pipeline is created and triggered; publish/SSL/backup-policy steps run through the same handlers the UI uses.
4. Composite undo (replayed in reverse) removes the app container, DB container, DB volume, nginx site, backup policy, DNS record/webhook/tunnel route, and pipeline record. It does not snapshot database *contents* – use `create_backup` (`db:<container_id>:<db_name>`) + `restore_db_backup` for data restores.

## Build

- Server: Rust 2021, Axum 0.8, Tokio, `rmcp`, `redb`, `argon2`.
- Release profile: `opt-level = "z"`, LTO, panic abort, stripped.
- CI builds static musl binaries for `x86_64` and `aarch64`.
