# Architecture

## Process model

`carbon` is one Tokio/Axum process. `src/main.rs` is bootstrap-only: it runs CLI subcommands (`app::cli`), loads `AuthState`, resolves the bind address (loopback `127.0.0.1:18080` in first-run setup mode), spawns background tasks (`app::tasks::spawn_all`), constructs `McpState` and `app::state::AppState`, and serves `app::router::build(state)` with `ConnectInfo`.

Background tasks: cron scheduler, metrics sampler, notification rule checker, backup policy scheduler, ACME renewer, and uptime monitor loop.

## Backend layout (`carbon-server/src/`)

- `app/` — composition & lifecycle: `cli`, `health`, `middleware`, `router`, `state` (`AppState`), `static_ui`, `tasks`.
- `core/` — feature-agnostic kernel: `error` (`CarbonError`), `exec` (bounded runner + UTF-8-safe truncation), `log` (structured JSON stderr), `time` (single `now_secs`/`now_millis`), `validate`.
- `platform/` — OS adapters: `paths` (env-overridable dirs, atomic `0600` writes, `flock`), `distro` (apt/dnf/yum/apk + firewall detection), `docker_client` (raw Unix socket HTTP + stream framing).
- `store/` — persistence: `state_db` (ACID embedded `redb` store with JSON mirrors, `update()` write lock + `Repository<T>`).
- `features/` — vertical slices, each owning its own `router()`: `backups`, `catalog`, `containers`, `databases`, `deploys`, `edge`, `host`, `identity`, `mcp`, `observability`, `security`, `sites`.

All legacy `main.rs` re-export shims have been removed; cross-module imports use canonical `crate::core::`, `crate::platform::`, `crate::store::`, and `crate::features::` paths.

## Request flow

1. `app::middleware::security_headers` applies CSP, HSTS (when secure), and frame/sniffing protections.
2. Public routes (`/livez`, `/healthz`, `/readyz`, `/status`, `/api/auth/setup`, `/api/auth/login`, deploy webhook, MCP/OAuth discovery) mount on the outer router.
3. Protected routes from every feature `router()` + `mcp::rest_router` mount behind `identity::auth::require_auth` (CSRF origin check, optional IP/CIDR allowlist, `HttpOnly` HMAC-signed `carbon_session` cookie).
4. Unmatched paths fall through to `app::static_ui::static_handler`: unknown `/api`, `/mcp`, and `/ws/*` paths return JSON `404`; content-hashed `assets/*` return `public, max-age=31536000, immutable`; unhashed static files revalidate; `index.html` returns `no-store` for SPA History API routing.

## Frontend (`carbon-ui/src/`)

React 19 + TypeScript SPA built with Vite and Tailwind CSS v4. `carbon-ui/dist/` is **untracked** and built fresh in CI and source installs before `cargo build` embeds it via `rust-embed`.

- `app/` — `nav.ts`, `router.ts` (History API URL routing), `useTelemetryStream.ts` (SSE), `ErrorBoundary.tsx`.
- `shared/api/errors.ts` — typed `ApiError`.
- `lib/api.ts` — JSON/text fetch wrapper with CSRF header and 401 session-expiry hook.
- `components/` — shared UI primitives, auth screens, CodeMirror editor, app logos.
- `pages/` — lazy-loaded per-page chunks (including split `ProcessesPage`, `SystemLogsPage`, `FirewallPage`, `ServicesPage`, `PackagesPage`, and `TerminalPage` with `ResizeObserver`, closeable tabs, and vendored xterm.js).
- `index.css` — semantic CSS custom properties for light/dark theming (no `!important` overrides).

## State & security boundaries

- **Primary store:** `<CARBON_CONFIG_DIR>/state.redb` (pre-created `0600` on Unix) with best-effort `0600` JSON mirrors for rollback and migration tooling.
- **Secrets:** Argon2id password hashes, HMAC session secret, TOTP secret, hashed single-use recovery codes, write-only Compose `.env` (`0600`).
- **Sandboxing:** path traversal and protected-root checks (including root `/` and `CARBON_CONFIG_DIR`), UTF-8-safe bounded subprocess output, `wp-cli.phar` SHA-512/SHA-256 verification before execution, positional shell args in `db_ops`, PID/daemon signal guards, MCP concurrency/timeout/rate limits, firewall dry-run + SSH lockout guard.
- **Contract & boundary gates:** `scripts/route_inventory.py --check-contract` enforces the frozen API/MCP contract (`docs/planning/baseline/CONTRACT.md`), and `scripts/check_boundaries.py` ratchets structural debt (`docs/planning/baseline/boundaries.json`).

## External integrations

Docker Engine (`/var/run/docker.sock`), systemd/journald, Nginx, `apt`/`dnf`/`yum`/`apk`, `iptables`/`nft`/`ufw`/`firewalld`, `fail2ban-client`, `rclone`, `cloudflared`/Cloudflare API, Let's Encrypt ACME v2 (HTTP-01 / DNS-01), and GitHub Releases.
