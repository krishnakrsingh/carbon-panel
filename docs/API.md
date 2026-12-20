# API Reference

All `/api/*` endpoints require a valid `carbon_session` cookie except `/healthz`, `/api/auth/login`, `/api/auth/logout`, `/api/auth/me`, and HMAC-verified `/api/hooks/deploy/{id}`.

## Health & Authentication

| Method | Path | Description |
|---|---|---|
| `GET` | `/healthz` | Returns service name, version, arch, status, PID |
| `POST` | `/api/auth/login` | `{ username, password }` — sets `carbon_session` cookie |
| `POST` | `/api/auth/logout` | Clears session cookie |
| `GET` | `/api/auth/me` | Returns `{ authenticated, username }` |
| `POST` | `/api/auth/password` | `{ current_password, new_password }` |

## Telemetry & Activity

| Method | Path | Description |
|---|---|---|
| `GET` | `/api/telemetry` | Single system telemetry snapshot |
| `GET` | `/api/telemetry/stream` | 2s Server-Sent Events (SSE) stream |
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
