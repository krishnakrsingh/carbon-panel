# API Reference

All `/api/*` endpoints require a valid `carbon_session` cookie except `/healthz`, `/api/auth/login`, `/api/auth/logout`, `/api/auth/me`, and HMAC-verified `/api/hooks/deploy/{id}`.

## Health & Authentication

| Method | Path | Description |
|---|---|---|
| `GET` | `/healthz` | Returns service name, version, arch, status, PID |
| `POST` | `/api/auth/login` | `{ username, password, totp_code? }` — sets `carbon_session` cookie. When 2FA is enabled the first attempt (no code) returns `401 {"totp_required": true}`; resubmit with the 6-digit TOTP code or a single-use recovery code |
| `GET` | `/api/auth/totp` | `{ enabled, pending, recovery_codes_remaining }` (session required) |
| `POST` | `/api/auth/totp/setup` | Start enrolment: stores a pending secret, returns `{ secret, otpauth_uri }` (session required; deliberately not exposed via MCP) |
| `POST` | `/api/auth/totp/enable` | `{ code }` — confirm enrolment; returns one-time `recovery_codes[]` and rotates all sessions |
| `POST` | `/api/auth/totp/disable` | `{ password, code }` — verify password + second factor, then clears 2FA and rotates sessions |
| `POST` | `/api/auth/logout` | Clears session cookie |
| `GET` | `/api/auth/me` | Returns `{ authenticated, username }` |
| `POST` | `/api/auth/password` | `{ current_password, new_password }` |

## System Doctor

| Method | Path | Description |
|---|---|---|
| `GET` | `/api/system/doctor` | Read-only diagnostics: `{ generated_at, checks: [{ id, label, status: "ok"\|"warn"\|"err"\|"info", detail, hint? }], summary: { ok, warn, err, info } }` — memory, disk, load, uptime, thermals, Docker socket, failed systemd units, firewall readability, backup recency, panel bind exposure, config permissions |

## Telemetry & Activity

| Method | Path | Description |
|---|---|---|
| `GET` | `/api/telemetry` | Single system telemetry snapshot |
| `GET` | `/api/telemetry/stream` | 2s Server-Sent Events (SSE) stream |
| `GET` | `/api/telemetry/history?hours=1..168&max_points=400` | Persisted metric points from the 15s sampler (`metrics.jsonl`, 7-day retention), downsampled |
| `GET` | `/api/activity` | Latest 100 recorded audit events (newest first) |

## Docker, Stacks, App Store & Databases

| Method | Path | Description |
|---|---|---|
| `GET` | `/api/docker/containers` | List all containers |
| `POST` | `/api/docker/containers/create` | Create & run container from form fields |
| `POST` | `/api/docker/containers/{id}/{action}` | `start`, `stop`, `restart`, `remove` |
| `GET` | `/api/docker/containers/{id}/inspect` | Cleaned container metadata (env, mounts, state) |
| `GET` | `/api/docker/containers/{id}/stats` | Live CPU %, memory usage/limit, PIDs |
| `GET` | `/api/docker/containers/{id}/logs?tail=150` | Fetch recent logs (header-stripped) |
| `WS` | `/api/docker/containers/{id}/logs/ws` | Live container log stream |
| `GET` | `/api/docker/templates` | Curated 18-app Compose catalog with categories |
| `GET` | `/api/docker/stacks` | List deployed Compose stacks & YAML |
| `POST` | `/api/docker/compose/deploy` | `{ name, yaml }` — write and `docker compose up -d` |
| `DELETE` | `/api/docker/stacks/{name}` | Stop and remove stack |
| `GET` | `/api/docker/images` | List local Docker images |
| `POST` | `/api/docker/images/pull` | `{ image }` — pull image |
| `POST` | `/api/docker/images/prune` | Remove unused images |
| `DELETE` | `/api/docker/images/{id}` | Force-delete image |
| `GET` | `/api/docker/volumes` | List Docker volumes |
| `DELETE` | `/api/docker/volumes/{name}` | Delete volume |
| `GET` | `/api/docker/networks` | List Docker networks |
| `DELETE` | `/api/docker/networks/{id}` | Delete network |
| `GET` | `/api/databases` | Auto-detected running DB containers + URI templates |

## Websites & Certificates

Nginx vhosts are written to `CARBON_NGINX_DIR` (default `/etc/nginx/conf.d`), tested with `nginx -t` and reloaded; with Nginx absent the config is still written and the response's `note` says so.

| Method | Path | Description |
|---|---|---|
| `GET` | `/api/sites` | `{ sites, nginx_installed, nginx_dir }` |
| `POST` | `/api/sites` | `{ name?, domains[], docroot?, proxy_to?, ssl_cert?, ssl_key? }` — validated; creates the docroot + index if missing |
| `GET` | `/api/sites/{id}/config` | Rendered vhost preview `{ file, dir, config }` |
| `POST` | `/api/sites/{id}/{action}` | `enable`, `disable` (removes vhost) or `delete` (docroot kept) |
| `GET` | `/api/certs` | Stored TLS certs `{ id, name, expiry_epoch, fingerprint_sha256, cert_path, key_path }` |
| `POST` | `/api/certs` | `{ name, cert_pem, key_pem }` — validates PEM blocks, parses expiry; stored `0600` under `<config-dir>/certs/` |
| `DELETE` | `/api/certs/{id}` | Delete a stored cert + key |
| `GET` | `/api/certs/acme/account` | ACME config status `{ configured, email, directory, account_url, has_key }` |
| `POST` | `/api/certs/acme/account` | `{ email, staging? }` — saves ACME contact email + directory (staging or production LE); creates the account key on first use |
| `POST` | `/api/certs/acme/issue` | `{ domains[], challenge?: "http-01"\|"dns-01", site_id?, staging? }` — runs the ACME v2 flow (OpenSSL keys/CSR + curl JWS), stores the issued cert + key in the cert store, applies it to the matching/specified site and reloads Nginx. HTTP-01 writes the token under the docroot's `.well-known/acme-challenge/` (proxy vhosts get an explicit ACME location); DNS-01 creates/cleans a `_acme-challenge` TXT record via the Cloudflare config |
| `POST` | `/api/certs/acme/renew` | `{ id?, force? }` — renew one ACME cert by id (forces), or all ACME certs expiring within 30 days when `id` is omitted. Successful renewals replace the old cert + site paths. Auto-renew also runs in the background every 12h (`CARBON_ACME_RENEW_INTERVAL_SECS` override) |

## System, Network & Hardware

| Method | Path | Description |
|---|---|---|
| `GET` | `/api/processes?q=&sort=cpu\|mem\|pid\|name` | Live process table |
| `POST` | `/api/processes/{pid}/signal` | Send `TERM`, `KILL`, `HUP`, `STOP`, `CONT` (protected daemons locked) |
| `GET` | `/api/logs/units` | List systemd service units |
| `GET` | `/api/logs/journal?unit=&priority=&lines=&q=` | Query structured `journalctl` entries |
| `WS` | `/api/logs/journal/ws?unit=` | Live `journalctl -f` stream |
| `GET` | `/api/network/ports` | Listening TCP/UDP sockets (`ss -tulpnH`) |
| `GET` | `/api/network/firewall` | Active `iptables` rules & firewall service status |
| `GET` | `/api/network/wifi` | Interfaces, cached Wi-Fi scan (`nmcli`), USB devices, `arduino-cli` |
| `GET` | `/api/services` | Allowlisted systemd unit status |
| `POST` | `/api/services/{name}/{action}` | `start`, `stop`, `restart` |
| `GET` | `/api/packages/updates` | Upgradable APT packages |
| `GET` | `/api/packages/installed?q=&limit=` | Installed packages (`dpkg-query`) |
| `POST` | `/api/packages/refresh` | Run `apt-get update` |
| `POST` | `/api/packages/install` | `{ name }` — validated package name, `apt-get install -y` |
| `POST` | `/api/packages/remove` | `{ name }` — `apt-get remove -y` |
| `GET` | `/api/system/host` | `{ hostname, timezone }` |
| `POST` | `/api/system/hostname` | `{ hostname }` — validated, `hostnamectl set-hostname` |
| `POST` | `/api/system/timezone` | `{ timezone }` — validated, `timedatectl set-timezone` |
| `GET/POST` | `/api/auth/access` | Panel bind + IP allowlist (exact/CIDR; loopback always allowed). POST `{ ip_allowlist, bind? }` returns `restart_required` when bind changes |
| `POST` | `/api/system/power` | `{ action: "reboot" \| "poweroff" }` |

## Files, Backups, Terminal, Cron, Deploys & Tunnels

| Method | Path | Description |
|---|---|---|
| `GET` | `/api/files/list?path=` | List directory |
| `GET` | `/api/files/read?path=` | Read text file |
| `POST` | `/api/files/write` | Write text file |
| `POST` | `/api/files/upload?dir=&name=` | Raw streaming upload (max 256 MiB) |
| `POST` | `/api/files/mkdir` | Create directory |
| `POST` | `/api/files/rename` | Rename/move path |
| `GET` | `/api/files/search?path=&q=` | Search filenames |
| `GET` | `/api/files/download?path=` | Download file |
| `POST` | `/api/files/compress` | Create `.tar.gz` or `.zip` |
| `POST` | `/api/files/extract` | Extract archive |
| `POST` | `/api/files/chmod` | `{ path, mode }` — octal permissions |
| `DELETE` | `/api/files/delete?path=` | Delete file/dir (protected paths blocked) |
| `POST` | `/api/files/bulk-delete` | `{ paths }` — delete multiple paths |
| `GET` | `/api/backups` | List backup snapshots |
| `POST` | `/api/backups/create` | `{ target: "config" \| "compose" \| "/abs/path", label }` |
| `GET` | `/api/backups/{name}/download` | Download backup archive |
| `DELETE` | `/api/backups/{name}` | Delete backup archive |
| `POST` | `/api/backups/{name}/restore` | `{ target_dir }` — validate tar entries (no absolute/`..` paths), extract into target dir |
| `GET/POST` | `/api/backups/policies` | List or create a backup policy `{ name, target, label?, interval: daily\|weekly, retention, destination? (scp user@host:/path), enabled? }` |
| `DELETE` | `/api/backups/policies/{id}` | Delete policy |
| `POST` | `/api/backups/policies/{id}/run` | Run policy now (archive + optional remote copy + retention prune) |
| `GET` | `/api/notifications` | Inbox, newest first |
| `POST` | `/api/notifications/check` | Run alert rules now — `{ created }` |
| `POST` | `/api/notifications/test` | Send a test alert via configured channels — `{ sent_via }` |
| `GET/POST` | `/api/notifications/settings` | Webhook/Telegram channel config (token never returned; empty token on save = keep existing) |
| `POST` | `/api/notifications/{id}/read` | Mark notification read |
| `GET/POST` | `/api/ssh-keys` | List (with fingerprints) or add `{ key_line }` to `~/.ssh/authorized_keys` |
| `POST` | `/api/ssh-keys/remove` | `{ key_blob }` — remove by public-key blob |
| `WS` | `/api/terminal/ws` | Interactive PTY shell |
| `GET/POST` | `/api/crons` | List or create scheduled jobs |
| `POST` | `/api/crons/{id}/run` | Run job immediately |
| `DELETE` | `/api/crons/{id}` | Delete job |
| `GET/POST` | `/api/deploys` | List or create Git webhook pipelines |
| `POST` | `/api/deploys/{id}/trigger` | Run pipeline manually |
| `DELETE` | `/api/deploys/{id}` | Delete pipeline |
| `POST` | `/api/hooks/deploy/{id}` | Public GitHub webhook (`X-Hub-Signature-256`) |
| `GET/POST` | `/api/tunnels/config` | Read (token redacted) or save Cloudflare config |
| `POST` | `/api/tunnels/test` | Verify Cloudflare API connectivity |
| `GET` | `/api/tunnels/routes` | List tunnel ingress routes |
| `POST` | `/api/tunnels/publish` | Add ingress route + DNS CNAME (+ optional Access app) |
| `DELETE` | `/api/tunnels/route?hostname=` | Remove tunnel route |

## AI Agents (MCP)

Carbon Panel embeds a **Model Context Protocol** server (official `rmcp` SDK) at the root path `/mcp`, using the **Streamable HTTP** transport. It is authenticated independently of the panel session by a scoped bearer token (`Authorization: Bearer cbn_…`); unauthenticated or expired requests receive `401` with a `WWW-Authenticate: Bearer` header before any session is created. Tools are grouped by scope and `tools/list` is filtered to the calling token's entitlements.

| Method | Path | Description |
|---|---|---|
| `POST`/`GET` | `/mcp` | MCP Streamable HTTP endpoint (bearer-token authenticated) |

### Token management (session-authenticated)

These endpoints require the normal `carbon_session` cookie — only a logged-in operator can mint or revoke agent credentials. The plaintext token is returned exactly once, on creation.

| Method | Path | Description |
|---|---|---|
| `GET` | `/api/mcp/info` | Endpoint URL, transport, scopes, workspace, exec limits |
| `GET` | `/api/mcp/tokens` | List tokens (never returns the secret or its hash) |
| `POST` | `/api/mcp/tokens` | `{ name, scopes: ["read","deploy",…], expires_days? }` → `201 { token, record }` |
| `DELETE` | `/api/mcp/tokens/{id}` | Revoke a token by id |

### CLI

```bash
carbon mcp-token create --name opencode --scopes read,files,deploy,exec --days 90
carbon mcp-token list
carbon mcp-token revoke --id <token-id>
```

### Scopes

| Scope | Grants |
|---|---|
| `read` | Telemetry, containers/stacks/images/volumes/networks/stats/logs, processes, journal, ports, firewall, services list, packages, databases, deploy/cron/backup/tunnel listings, activity |
| `files` | Directory listing, file read/search, and all filesystem mutations (write, mkdir, move, delete, chmod, compress, extract) |
| `deploy` | Compose deploy, image pull, container create/action, service action, deploy pipelines, cron jobs, backups, apt index refresh, tunnel route publish/remove |
| `exec` | `run_command` (guarded shell, timeout + output cap + concurrency limit) |
| `admin` | `signal_process`, `system_power`; implies every other scope |

`whoami` is available to any authenticated token. Every mutating tool call is written to the panel activity log with the token name.

### Prompts & resources

Tokens holding the `read` scope also expose an agent-facing **prompt** surface and a set of read-only **resources**. Both are advertised during the MCP handshake; a token without `read` receives empty lists from `prompts/list` / `resources/list` and an `invalid_request` (`-32602`) error on a direct `prompts/get` or `resources/read`.

**Prompts** (`prompts/list`, `prompts/get`) compose a tool-aware plan from their arguments:

| Prompt | Arguments | Purpose |
|---|---|---|
| `deploy_project` | `path`, `runtime?` (`auto`/`docker`/`compose`/`node`/`python`/`systemd`), `port?`, `notes?` | Plan a deployment of a local project or git repository onto this host: inspect manifests → choose runtime → deploy → verify → publish a tunnel route → report. |
| `diagnose_host` | `target?`, `symptom?` | Evidence-first investigation of a service/container/port/performance problem, returning ranked hypotheses with the evidence gathered. |

**Resources** (`resources/list`, `resources/templates/list`, `resources/read`) expose live host state as JSON:

| Resource URI | Returns |
|---|---|
| `carbon://system/telemetry` | Live CPU / RAM / disk / network telemetry |
| `carbon://system/activity` | Recent panel activity log entries |
| `carbon://system/services` | systemd service list |
| `carbon://system/ports` | Listening TCP/UDP ports |
| `carbon://mcp/info` | Server name/version, scopes, workspace, exec limits |
| `carbon://journal/{unit}` _(template)_ | Last 200 journal lines for a systemd unit (`resources/templates/list`) |



## v3 Dual-Mode Profile, Edge & Zero-Config Deploy Endpoints

- `GET /api/system/profile` — Returns `exposure_mode` (`direct` | `tunnel`), independent `cloudflare_enabled` toggle, `public_url`, `public_ip_v4`, `panel_https_configured`, `onboarding_done`, and host capabilities (`nginx_installed`, `docker_ready`, `cloudflared_installed`, `cloudflared_active`, `cf_configured`).
- `POST /api/system/profile` — Update `exposure_mode`, `cloudflare_enabled`, `public_url`, or `onboarding_done`.
- `POST /api/system/panel-domain` — Create/update Nginx reverse proxy for the panel itself (`127.0.0.1:<port>`), set `public_url`, and trigger ACME HTTP-01 issuance automatically when `email` is supplied and DNS matches.
- `GET /api/domains/check?host=<domain>` — Resolve A/AAAA records, compare against host public IPv4, detect Cloudflare-proxied IPs, and return actionable hints.
- `GET /api/publish` — List available publishing modes based on `cloudflare_enabled`.
- `POST /api/publish` — Unified publish routing to Direct VPS (Nginx) or Cloudflare Tunnel (with optional Access OTP policy).
- `POST /api/tunnels/discover` — 1-token Cloudflare account, zone, and tunnel auto-discovery with permission hints.
- `POST /api/tunnels/bootstrap` — 1-click SHA-256-verified `cloudflared` install, named tunnel creation/reuse, `0600` `cloudflared.env` + systemd service, and optional panel exposure with Cloudflare Access OTP.
- `GET /api/tunnels/quick` · `POST /api/tunnels/quick` · `DELETE /api/tunnels/quick/{id}` — Supervised zero-account ephemeral `trycloudflare.com` preview tunnels (max 3 concurrent).
- `POST /api/deploys/detect` — Shallow-clone a Git repo and auto-detect stack (`compose`, `dockerfile`, `node`/Next.js/Vite, `python`/FastAPI/Flask/Django, `go`, `static`), port, and safe non-root `Dockerfile.carbon`.
- `POST /api/deploys/{id}/rollback` — Roll back a deploy pipeline to its retained `:prev` image tag with HTTP health probe.

### New v3 MCP Tools

| Tool | Scope | Approval Gate |
|---|---|---|
| `get_server_profile` | `read` | No |
| `set_exposure_mode` | `admin` | Yes |
| `check_dns_propagation` | `read` | No |
| `publish_app` | `deploy` | Yes |
| `detect_repo_stack` | `read` | No |
| `rollback_deploy` | `deploy` | Yes |
| `tunnel_bootstrap` | `admin` | Yes |
