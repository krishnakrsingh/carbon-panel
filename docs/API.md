# API & MCP Reference

All endpoints are served by the single `carbon` binary on the configured bind address (default `127.0.0.1:18080`). JSON responses are returned with `application/json`.

## Authentication & session

| Method | Path | Notes |
|---|---|---|
| GET | `/api/auth/setup/status` | Public; reports whether first-run setup is required |
| POST | `/api/auth/setup` | Public; one-time setup token required when uninitialized, `409` once initialized |
| POST | `/api/auth/login` | Public; returns `{"totp_required": true}` when 2FA is enabled and no code was supplied |
| POST | `/api/auth/logout` | Public; revokes the `carbon_session` cookie |
| GET | `/api/auth/me` | Public; returns session identity / setup state |
| POST | `/api/auth/password` | Change password and/or username |
| GET/POST | `/api/auth/totp`, `/api/auth/totp/setup`, `/api/auth/totp/enable`, `/api/auth/totp/disable` | TOTP enrolment and management |
| GET/POST | `/api/auth/access` | IP/CIDR allowlist |
| GET | `/api/auth/sessions` | Active sessions |
| DELETE | `/api/auth/sessions/{id}` | Revoke one session |

Protected routes require a valid `HttpOnly` `carbon_session` cookie and pass CSRF origin checks (`Origin`/`Referer`/`Sec-Fetch-Site` for state-changing requests). WebSocket upgrades are authenticated from the same cookie.

## Health & public status

| Path | Notes |
|---|---|
| `/livez` | `200 {"status":"ok"}` while serving |
| `/healthz`, `/readyz` | `200` when initialized, `503` before setup completes |
| `/status`, `/status.xml` | Public uptime monitor status page / RSS feed |
| `/api/monitors/status-config` | Public configuration for the status page |
| `/api/hooks/deploy/{id}` | Public HMAC-verified GitHub deploy webhook |

## REST endpoints (protected)

| Group | Paths |
|---|---|
| Telemetry & activity | `GET /api/telemetry`, `GET /api/telemetry/stream`, `GET /api/telemetry/history`, `GET /api/activity` |
| Files | `/api/files/list`, `/read`, `/write`, `/upload`, `/mkdir`, `/rename`, `/search`, `/disk-usage`, `/download`, `/compress`, `/extract`, `/delete`, `/bulk-delete`, `/chmod`, `/trash`, `/trash/{id}`, `/trash/{id}/restore` |
| Docker | `/api/docker/containers`, `/containers/create`, `/containers/{id}/{action}`, `/containers/{id}/inspect`, `/stats`, `/logs`, `/logs/ws`, `/update`, `/upgrade`, `/containers/updates`; `/api/docker/stacks`, `/stacks/{name}`, `/stacks/{name}/env`, `/publish`, `/yaml`, `/{action}`; `/api/docker/images`, `/volumes`, `/networks`, `/registries`, `/templates`, `/compose/deploy`, `/system/df` |
| Sites | `GET/POST /api/sites`, `/api/sites/{id}/config`, `/rules`, `/options`, `/upload-zip`, `/{action}`, `/api/sites/{name}/analytics`, `/logs` |
| Databases | `/api/databases`, `/{id}/names`, `/{id}/databases`, `/{id}/dump`, `/restore`, `/users`, `/stats`, `/processes`, `/slow-log`, `/tuning`, `/query`, `/admin-ui` |
| Processes & logs | `/api/processes`, `/{pid}/signal`, `/api/logs/units`, `/api/logs/journal`, `/api/logs/journal/ws` |
| Network & firewall | `/api/network/ports`, `/firewall`, `/firewall/presets`, `/firewall/rule`, `/wifi` |
| Backups | `/api/backups`, `/create`, `/{name}`, `/{name}/download`, `/{name}/restore`, `/{name}/encrypt`, `/{name}/decrypt`, `/policies`, `/policies/{id}`, `/policies/{id}/run`, `/cloud`, `/cloud/{id}`, `/cloud/{id}/test`, `/cloud/{id}/files`, `/cloud/{id}/download`, `/cloud/{id}/upload`, `/migration/export`, `/migration/import` |
| Security | `/api/security/waf`, `/waf/block`, `/waf/hits`, `/fail2ban`, `/fail2ban/ban`, `/tamper`, `/audit`, `/audit/fix/{id}`, `/ssh`, `/api/vpn/status`, `/tailscale/up`, `/tailscale/down` |
| Certificates & ACME | `/api/certs`, `/certs/{id}`, `/api/certs/acme/account`, `/issue`, `/renew`, `/revoke`, `/api/domains/check` |
| Monitors, hosts, SSH keys | `/api/monitors`, `/{id}`, `/{id}/check`; `/api/hosts`, `/{id}`; `/api/ssh-keys`, `/ssh-keys/remove` |
| Notifications | `/api/notifications`, `/check`, `/test`, `/settings`, `/{id}/read` |
| Packages & system | `/api/packages/updates`, `/installed`, `/refresh`, `/install`, `/remove`; `/api/system/host`, `/hostname`, `/timezone`, `/power`, `/doctor`, `/diagnostics`, `/version`, `/update`, `/profile`, `/panel-domain`; `/api/publish`, `/api/search` |
| Deploys | `/api/deploys`, `/branches`, `/detect`, `/{id}`, `/{id}/trigger`, `/cancel`, `/deploy-key`, `/trigger/async`, `/logs/stream`, `/rollback` |
| Services & tunnels | `/api/services`, `/{name}/{action}`; `/api/tunnels/config`, `/test`, `/dns`, `/routes`, `/publish`, `/route`, `/discover`, `/bootstrap`, `/quick` |
| Crons & terminal | `/api/crons`, `/{id}`, `/{id}/toggle`, `/{id}/run`; `GET /api/terminal/ws` |

## MCP server

Streamable-HTTP endpoint: `/mcp`.

- Discovery: `/.well-known/oauth-authorization-server`, `/.well-known/oauth-protected-resource`
- OAuth 2.1 with PKCE (`S256`) and Dynamic Client Registration
- One-command pairing: `/mcp/setup.sh?code=<pairing-code>` (single-use, 5-minute TTL)
- Scoped bearer tokens managed under `/api/mcp/tokens` (or `carbon mcp-token ...`): `read`, `files`, `deploy`, `exec`, `admin`
- Privileged tool calls can require interactive approval; a global pause kill-switch and undo snapshots are available.

Every MCP tool delegates to the same domain handler as the corresponding UI action, with an independent scope check and activity logging. Query `tools/list` on `/mcp` for the live tool schemas visible to your token's scopes.
