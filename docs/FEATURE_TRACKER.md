# Carbon Panel — Feature Plan & Tracker

> **Positioning (locked):** an elegant **single-operator sysadmin tool** with a unique **AI-agent
> angle**. One trusted human runs their own VPS / mini-PC / Arduino UNO Q, drives everything from one
> calm web UI, and lets AI agents (Claude Code, OpenCode, Cursor…) operate the same host safely over MCP.
> Think Cockpit's clarity + 1Panel/aaPanel breadth, stripped of everything multi-tenant.

## Non-goals (explicitly out, however aaPanel/cPanel sell them)

- No shared/reseller hosting: no customer accounts, packages/plans, quotas-for-clients, WHMCS, client portal.
- No bulk email marketing, no per-seat/per-server licensing, no Pro paywall features.
- No public-facing panel: access stays LAN / loopback / Cloudflare Tunnel + Access, by design.
- No enterprise fleet console. (Managing your *own* second/third box is a P2 nicety — see §17.)

## Design principles

1. **One operator, keyboard-first:** `Ctrl+K` command palette reaches every feature; global search spans files, containers, services, logs.
2. **Calm, elegant, fast:** Geist-style UI, instant pages, no clutter — if a feature isn't for the operator, it doesn't ship.
3. **Everything auditable:** every mutating action lands in the activity log; destructive actions confirm + support undo/dry-run where sensible.
4. **Everything agent-ready:** every feature ships an MCP tool/resource in the same PR (scoped tokens, approval gates for dangerous ops).
5. **Featherweight:** single static Rust binary, runs on a 3.6 GiB ARM board; no Node/Python runtime on the host.
6. **Secure by default:** Argon2id, 2FA, `0600` secrets, sandboxed paths, protected core processes, secrets never in process cmdline.
7. **Tested or it isn't done:** see [Definition of Done](#definition-of-done).

## How to read this tracker

| Field | Meaning |
|---|---|
| **Status** | `DONE` shipped · `PARTIAL` some capability exists · `TODO` · `IN-PROGRESS` · `IN-REVIEW` · `BLOCKED` |
| **Priority** | `P0` core of the product · `P1` expected by a sysadmin · `P2` polish/optional |
| **Size** | `S` ≤1 day · `M` few days · `L` 1–2 weeks · `XL` multi-week |
| **Test** | `U` unit · `I` integration · `E` end-to-end on a sandbox host · `SEC` security checks · `ARM` smoke on ARM64/UNO Q |

### Definition of Done (every feature)

Backend + validation/allowlists · UI in existing components · REST endpoint in `docs/API.md` · MCP tool/resource · audit-log entry · unit + integration tests green (`cargo test`, `npm run build`, musl cross-builds) · included in backups if stateful · tracker row updated in the same PR.

### Architecture decisions to lock early

| ID | Decision |
|---|---|
| ADR-01 | **WebEngine:** native Nginx (apt-managed) as default site engine; container proxy apps (Caddy/NPM) stay available. |
| ADR-02 | **State store:** SQLite + migrations for registries (sites, jobs, backups, metrics); JSON stays only for panel identity. *Interim shipped: all JSON writes atomic (temp+fsync+rename, dir fsync), append-only audit/metrics logs; SQLite migration still TODO.* |
| ADR-03 | **Distro abstraction:** apt/dpkg today → dnf/yum detector layer; firewall backends: iptables → nftables/ufw/firewalld. |
| ADR-04 | **Secrets vault:** one module for DB creds, ACME keys, tokens; `0600`, never logged, never in argv. |

---

## 01 · Command centre (Dashboard, search, notifications)

| ID | Feature | Pri | Size | Test | Status |
|---|---|---|---|---|---|
| DASH-01 | Live overview: CPU/Mem/Disk/Net charts (2s SSE), storage bars, service health, top processes, recent activity | P0 | M | E | DONE (core) |
| DASH-02 | Historical metrics: 15s sampler -> `metrics.jsonl` (7d/60k bounded), `GET /api/telemetry/history`, Overview Live/1h/24h/7d ranges | P0 | L | U+I+E+ARM | DONE (core) |
| DASH-03 | Global search: `GET /api/search` across pages, sites, deploy pipelines, cron jobs, and backups inside `Ctrl+K` palette | P1 | M | U+I | DONE (core) |
| DASH-04 | Command palette actions for *every* page/feature + keyboard-shortcut help (`?`) | P1 | M | E | PARTIAL |
| DASH-05 | Favourites/pinned widgets, customisable dashboard cards | P2 | S | E | TODO |
| DASH-06 | Notification centre: in-panel inbox (`/api/notifications`), 60s checker rules (memory/disk/backup-age/exposure), 24h dedupe, mark-read | P0 | M | U+I+E+ARM | DONE (core) |
| DASH-07 | "Doctor" self-check (`GET /api/system/doctor`, Settings panel): memory/disk/load/uptime/thermals, Docker socket, failed units, firewall readability, backup recency, bind exposure, config perms. SMART + cert checks still TODO | P1 | M | U+I+E+ARM | DONE (core) |
| DASH-08 | Dark mode toggle in sidebar footer (persisted in `localStorage`) | P2 | S | E | DONE (core) |

## 02 · Websites (your own sites, LE/Container)

| ID | Feature | Pri | Size | Test | Status |
|---|---|---|---|---|---|
| WEB-01 | Site manager: create/list/enable/disable/delete sites, domains+aliases, docroot bootstrap, optional TLS pair (`sites.rs`) | P0 | L | U+I+E+ARM | DONE (core) |
| WEB-02 | Per-site config: rendered Nginx vhost (static or reverse-proxy, TLS redirect) with preview endpoint; in-UI rewrites/redirects editor still TODO | P0 | M | U+I+E | PARTIAL |
| WEB-03 | Reverse proxy UI: domain → local port/container, path rules, upstream pools + health check | P0 | M | E | PARTIAL (via NPM/Caddy apps + Tunnels) |
| WEB-04 | Site access/error log viewer + rotation policy | P1 | M | I | TODO |
| WEB-05 | Git-deploy a static/PHP site into a docroot (branch pick, post-deploy hook) | P1 | M | I+E | DONE (core: static + dockerfile + compose targets, branch picker via ls-remote, build command, per-pipeline env; PHP runtime itself still TODO §16) |
| WEB-06 | One-click WordPress for your own site: install, login-as-admin, plugin/theme updates, backup/clone | P1 | L | E | TODO |
| WEB-07 | Plain static-site hosting from a folder/zip (drop zip → live) | P1 | S | E | TODO |

## 03 · Domains, TLS & tunnels

| ID | Feature | Pri | Size | Test | Status |
|---|---|---|---|---|---|
| TLS-01 | ACME/Let's Encrypt v2 client (`acme.rs`): account email/key, newOrder, HTTP-01 (docroot token, ACME location on proxy vhosts) + DNS-01, CSR finalize, cert download, manual renew + 12h auto-renew for certs <30d (`CARBON_ACME_RENEW_INTERVAL_SECS`), stores cert in cert store + applies to matching site. Revoke still TODO; real CA round-trip needs a public domain. | P0 | XL | U+I+E+SEC | PARTIAL (no revoke) |
| TLS-02 | DNS-01 via Cloudflare API reusing tunnel credentials (`_acme-challenge` TXT create/cleanup) | P0 | M | I | DONE (core) |
| TLS-03 | Cert dashboard + store (`certs.rs`): upload/list/delete, PEM expiry parse (pure DER walk), SHA-256 fingerprint, expiry countdown/days-left + ACME badge, Renew / Renew-due actions, auto-renew status | P0 | S | U+I | DONE (core) |
| TLS-04 | Custom cert upload (cert store + per-site cert/key paths, auto HTTPS redirect in vhost); HSTS toggle still TODO | P1 | S | U+I | DONE (core) |
| TLS-05 | Panel's own HTTPS certificate management (`POST /api/system/panel-domain` creates Nginx proxy, auto-updates `public_url`, and triggers ACME HTTP-01 when DNS matches + `email` is provided) | P1 | M | E+SEC | DONE (core) |
| DOM-01 | Cloudflare Tunnel publisher: routes, DNS CNAME, Access app + 1-token discovery (`POST /api/tunnels/discover`), 1-click SHA-256-verified `cloudflared` bootstrap (`POST /api/tunnels/bootstrap`), and zero-account Quick Tunnel (`trycloudflare.com`) | P0 | M | I+E | DONE |
| DOM-02 | Domain→host binding wizard with DNS propagation checker (`GET /api/domains/check`, `dns_check.rs`) | P1 | M | U+I | DONE (core) |
| DOM-03 | Lightweight DNS zone editor (Cloudflare zones; own PowerDNS later) | P2 | L | I+E | TODO |

## 04 · Apps & containers (Docker)

| ID | Feature | Pri | Size | Test | Status |
|---|---|---|---|---|---|
| APP-01 | Containers: create wizard, start/stop/restart/remove, inspect drawer (env, mounts, stats) | P0 | L | I+E | DONE (core) |
| APP-02 | Live logs (WS, filtered) + stats per container; log rotation policy | P0 | M | E | DONE (core) |
| APP-03 | Compose stacks: deploy YAML, editor, env-file support, lifecycle, recreate/update | P0 | M | I+E | PARTIAL (deploy/delete today) |
| APP-04 | Images (pull/prune/delete), volumes, networks, private registry auth | P1 | M | I+E | PARTIAL (no registry auth UI) |
| APP-05 | App Store catalogue v2: manifest with env-var schema → form wizard, healthchecks, update/rollback | P0 | L | U+I+E | PARTIAL (18 curated apps) |
| APP-06 | Catalogue growth to 100+ everyday apps (media, dashboards, dev tools, databases, monitoring) | P1 | XL (ongoing) | E per app | TODO |
| APP-07 | Update alerts for images/stacks (digest drift), one-click upgrade | P1 | M | I | TODO |
| APP-08 | Resource limits per container (CPU/mem), restart policies, autostart ordering | P1 | M | I | TODO |
| APP-09 | Env/secrets manager for stacks (vault-backed, ADR-04; never echoed into logs/UI after save) | P0 | M | U+SEC | PARTIAL (per-stack .env manager shipped: write-only 0600, --env-file injection, listings show keys only; inspect redaction + env-required DB templates shipped earlier; encryption vault still TODO) |

## 05 · Databases (for your apps)

| ID | Feature | Pri | Size | Test | Status |
|---|---|---|---|---|---|
| DB-01 | Engine lifecycle: install/upgrade/config for PostgreSQL, MariaDB/MySQL, Redis, MongoDB, SQLite (container or native) | P0 | XL | E | PARTIAL (one-click container engines via App Store) |
| DB-02 | Database + user CRUD with grants; password rotation; remote-access toggle (default off) | P0 | L | I+SEC | PARTIAL (database list/create/drop via in-container CLIs; user CRUD still TODO) |
| DB-03 | Bundled admin UIs as managed apps: Adminer/phpMyAdmin, pgAdmin, RedisInsight | P0 | M | E | TODO |
| DB-04 | Import/export dumps (`.sql`/`.sql.gz`), one-click restore into a DB | P0 | M | I+E | DONE (core: SQL dump download + .sql restore upload; .gz restore still TODO) |
| DB-05 | Process list + slow-query log viewer; table-size overview | P1 | M | I | TODO |
| DB-06 | Auto-discovery of running DB containers with connection URIs | P1 | S | U | DONE (detect-only) |

## 06 · Files & disks

| ID | Feature | Pri | Size | Test | Status |
|---|---|---|---|---|---|
| FILE-01 | Breadcrumbs, list/read/write, streaming upload (256 MiB) + progress, download, search | P0 | M | I+E | DONE (core) |
| FILE-02 | Editor: syntax highlighting, multi-tab, find/replace, `Ctrl+S`, unsaved-changes guard | P1 | M | E | PARTIAL (basic editor today) |
| FILE-03 | Compress/extract (`.tar.gz`/`.zip`), bulk ops, `chmod`/chown, rename/move | P0 | S | U+I | DONE (core) |
| FILE-04 | Recycle bin + undo delete/move | P1 | M | I | TODO |
| FILE-05 | Share links with expiry/password; remote storage browser (S3/SFTP/WebDAV) | P1 | L | I+E | TODO |
| FILE-06 | Disk-usage analyser (largest dirs/files, docker bloat report) | P1 | M | I | TODO |
| FILE-07 | Mounts & fstab manager; SMART disk-health view | P2 | M | I+ARM | TODO |

## 07 · Terminal & shell access

| ID | Feature | Pri | Size | Test | Status |
|---|---|---|---|---|---|
| TERM-01 | Multi-tab PTY over WebSocket, resize, `xterm-256color` | P0 | M | E | DONE |
| TERM-02 | Saved commands/snippets library + quick-command chips | P1 | S | E | PARTIAL (chips exist) |
| TERM-03 | Session recording (cast log) + replay; named sessions surviving reconnects | P1 | M | I+E | TODO |
| TERM-04 | SSH authorised_keys manager (list/add/remove, fingerprints, 0600) for current user; OS-user manager still TODO | P1 | M | U+I+SEC | PARTIAL |
| TERM-05 | SFTP/SSH info panel: connection commands for your own devices | P2 | S | E | TODO |

## 08 · System core (processes, services, logs, packages, power)

| ID | Feature | Pri | Size | Test | Status |
|---|---|---|---|---|---|
| SYS-01 | Process manager: search/sort/`ps`, signals with core-daemon protection | P0 | M | U+I+SEC | DONE |
| SYS-02 | Services: systemd list + start/stop/restart (allowlisted), failed-unit highlighting | P0 | M | I+E | DONE (core) |
| SYS-03 | Systemd unit editor for *your* services (view unit, enable/disable, masked state) | P1 | M | I | TODO |
| SYS-04 | Logs: `journalctl` structured query, unit/severity/search filters, live WS tail | P0 | M | I+E | DONE |
| SYS-05 | Unified log search across journal + container logs + panel audit | P1 | L | I+E | TODO |
| SYS-06 | Packages: updates list, refresh, installed browser, **install/remove UI** (strict name validation; upgrade-all still TODO) | P0 | M | U+I+E | DONE (core) |
| SYS-07 | Host settings: hostname + timezone read/apply (`hostnamectl`/`timedatectl`); locale/NTP status still TODO | P1 | S | U+I | DONE (core) |
| SYS-08 | Power: reboot/poweroff (confirm + audit) | P1 | S | I+SEC | DONE |
| SYS-09 | Kernel/boot info + reboot-required detection | P2 | S | I | TODO |

## 09 · Network & firewall

| ID | Feature | Pri | Size | Test | Status |
|---|---|---|---|---|---|
| NET-01 | Listening sockets (`ss -tulpn`) with owning process + port-conflict hints | P0 | S | U | DONE (core) |
| NET-02 | Firewall rule editor: allow/deny in/out, TCP/UDP, source CIDR, presets (ssh/http/https/panel); dry-run preview | P0 | L | I+E+SEC | DONE (core: single-rule ACCEPT add/remove + dry-run + SSH-lockout guard; deny rules/presets still TODO) |
| NET-03 | Interfaces: `ip addr` detail, MTU/MAC, link up/down, Wake-on-LAN send | P1 | M | I | PARTIAL (list exists) |
| NET-04 | Wi-Fi manager: scan/connect saved networks, AP/hotspot mode where supported | P1 | M | I+ARM | PARTIAL (scan exists) |
| NET-05 | VPN helper: install/configure WireGuard (and Tailscale detect/link) for private access | P2 | L | E | TODO |
| NET-06 | `/etc/hosts` editor + DNS resolver check (dig-style lookup panel) | P2 | S | I | TODO |

## 10 · Security hardening

| ID | Feature | Pri | Size | Test | Status |
|---|---|---|---|---|---|
| SEC-01 basics | Argon2id, HMAC session cookie, login rate-limit, `0600` configs, sandboxed file paths, webhook HMAC | P0 | — | SEC | DONE |
| SEC-02 | TOTP 2FA + single-use recovery codes (RFC 4226/6238, `totp.rs`); WebAuthn/passkey still optional-later. Management is session-only, never via MCP | P0 | M | U+E+SEC | DONE (core) |
| SEC-03 | Session manager (list/revoke), idle timeout, login history + alert on new-IP login. Login success/failure events now recorded in the activity log; logout + password reset now revoke all sessions server-side (session_version); per-session list/revoke + idle timeout still TODO | P0 | M | I+SEC | PARTIAL |
| SEC-04 | Panel exposure guardrails: IP allowlist (exact+CIDR, loopback always allowed) + bind setting via `/api/auth/access`; Secure cookies (forwarded-proto/env), CSRF Origin guard, CSP/security headers shipped; secret entrance path + BasicAuth still TODO | P0 | M | U+I+SEC | PARTIAL |
| SEC-05 | Fail2ban manager (sshd/panel jails, ban/unban, log) | P1 | M | I+E | TODO |
| SEC-06 | SSH hardening panel: key-only auth, root-login toggle, port, allowed users | P1 | M | I+SEC | TODO |
| SEC-07 | One-click security scan + fix list (exposed ports, stale pkgs, weak perms, panel reachability) | P1 | L | I+SEC | TODO |
| SEC-08 | Web WAF for your sites (ModSecurity/Lua rulesets, per-site toggle, hit log) | P1 | XL | E+SEC | TODO |
| SEC-09 | File-integrity watch on chosen dirs (hash-change alerts) | P2 | M | I+SEC | TODO |

## 11 · Backups, restore & moving hosts

| ID | Feature | Pri | Size | Test | Status |
|---|---|---|---|---|---|
| BACK-01 | Manual snapshots (`/etc/carbon-panel`, compose stacks, custom paths) + download/delete | P0 | M | I | DONE (core, local only) |
| BACK-02 | Backup policies & schedules with retention (daily/weekly, keep-N pruning, 60s scheduler) | P0 | L | U+I+E+ARM | DONE (core) |
| BACK-03 | Destinations: local + remote copy via scp (`user@host:/path`); S3/WebDAV/rclone still TODO | P0 | L | U+I+E | PARTIAL |
| BACK-04 | One-click restore with tar-entry safety validation (no absolute/`..` paths) into a chosen dir | P0 | L | U+E+ARM | DONE (core) |
| BACK-05 | Encrypted backups (age/gpg) + key vault (ADR-04) | P1 | M | U+SEC | TODO |
| BACK-06 | Whole-host migration export/import (move panel + apps to a new VPS/board) | P1 | L | E+ARM | TODO |
| BACK-07 | Backup-age health in Doctor/alerts (DASH-06/07) | P1 | S | I | DONE (core: Doctor + notification rule report backup age) |

## 12 · Automation (jobs, webhooks, deploys)

| ID | Feature | Pri | Size | Test | Status |
|---|---|---|---|---|---|
| AUTO-01 | Cron jobs: create/run-now/inspect-output/delete (shell) | P0 | M | I+E | DONE (core) |
| AUTO-02 | Job types beyond shell: HTTP ping, backup run, log-rotate, cert-renew hook; cron-expression builder UI | P1 | L | I+E | TODO |
| AUTO-03 | Job history, persistent output store, failure alerts | P1 | M | I | PARTIAL |
| AUTO-04 | Git deploys: HMAC webhook, manual trigger, build logs (compose target today) | P0 | M | I+E | DONE (core) |
| AUTO-05 | Deploys v2: branch selection, native/static targets, zero-config stack detector + `Dockerfile.carbon` generator (`detect.rs`), commit SHA capture, deploy history (last 10), HTTP health probe, `auto_publish`, and 1-click rollback (`:prev`). PR preview deployments still TODO | P1 | L | U+I+E | PARTIAL (preview deploys TODO) |
| AUTO-06 | Webhooks: inbound triggers (signed) + outbound event notifications | P1 | M | I+SEC | TODO |
| AUTO-07 | Notification channels: generic **webhook + Telegram** via curl (secrets off argv); email/Discord/Slack still TODO | P0 | M | U+I+E | PARTIAL |

## 13 · AI agents (the unique angle)

| ID | Feature | Pri | Size | Test | Status |
|---|---|---|---|---|---|
| AI-01 | MCP server (`/mcp`, Streamable HTTP): 72 tools, 2 prompts, resources, scoped bearer tokens | P0 | XL | U+SEC | DONE |
| AI-02 | MCP parity rule (process): every feature above ships MCP tools/resources in its PR; coverage listed per section in `docs/API.md` | P0 | S | U+I | PARTIAL (process note) |
| AI-03 | Approval gates: dangerous tools (`exec`, power, firewall write) can require panel-side confirmation; full transcript in audit log | P0 | M | U+SEC | DONE (core: per-token require_approval, pending inbox in Admin → AI Agents, one-time 10-min pass bound to the identical call digest, gated tools listed in approvals.rs) |
| AI-04 | In-panel AI assistant (BYO-key, OpenAI-compatible): explain logs, draft cron/compose, "why is disk full?" analysis | P1 | L | I+SEC | TODO |
| AI-05 | Token hygiene UX: expiry, last-used, scope presets (read-only observer, deployer, full), one-click revoke | P1 | S | U | DONE (core: presets Observer/Deployer/Operator/Full, last-used column, expiry, require-approval flag) |
| AI-06 | Guided prompts gallery: deploy-project, diagnose-host, verify-backups, cert-expiry sweep | P1 | M | U | PARTIAL (2 prompts today) |

## 14 · Hardware & edge (UNO Q / ARM boards — Carbon-unique)

| ID | Feature | Pri | Size | Test | Status |
|---|---|---|---|---|---|
| EDGE-01 | Board dashboard: SoC/model, temps, throttling, `arduino-cli` version + cores/boards | P1 | M | I+ARM | PARTIAL (detection today) |
| EDGE-02 | Sketch workflow: upload/compile/flash via `arduino-cli`, serial monitor in Terminal | P1 | L | E+ARM | TODO |
| EDGE-03 | GPIO/pin explorer with safe-state guards | P2 | L | E+ARM | TODO |
| EDGE-04 | USB device list/detail; Wi-Fi AP/client (NET-04); thermal/power status | P2 | S | I+ARM | PARTIAL (lists today) |

## 15 · Panel settings & account (single operator)

| ID | Feature | Pri | Size | Test | Status |
|---|---|---|---|---|---|
| SET-01 | Single admin account: username, Argon2id password, change-password flow | P0 | S | U+SEC | DONE |
| SET-02 | Appearance/session prefs (§01 DASH-08, SEC-03) + panel port/bind settings | P1 | M | I+E | PARTIAL |
| SET-03 | Cloudflare API token config (tunnels, DNS-01) — redacted at rest, stdin-piped | P0 | S | SEC | DONE |
| SET-04 | Audit/activity viewer + export (exists: latest-100 feed) | P1 | M | I | PARTIAL |
| SET-05 | Diagnostics bundle export (redacted logs/config/health) for sharing when asking for help | P1 | S | U+SEC | TODO |

## 16 · Your apps' runtimes (when not using Docker)

| ID | Feature | Pri | Size | Test | Status |
|---|---|---|---|---|---|
| RUN-01 | PHP multi-version (your sites): install versions, per-site FPM pool, php.ini editor | P1 | XL | E | TODO |
| RUN-02 | Node apps: version manager, PM2/systemd supervision, env editor | P1 | L | E | TODO |
| RUN-03 | Python apps: versions + venv, gunicorn/uvicorn unit generator | P2 | L | E | TODO |
| RUN-04 | Go/Java: build-or-binary → systemd unit generator | P2 | M | I+E | TODO |

## 17 · Your other machines (optional, single-operator scale)

| ID | Feature | Pri | Size | Test | Status |
|---|---|---|---|---|---|
| HOST-01 | Register your other hosts (VPS, Pi, UNO Q) with per-host tokens; switch context in UI | P2 | L | I+E+ARM | TODO |
| HOST-02 | Push a one-time backup/restore between your hosts (uses BACK-06) | P2 | M | E | TODO |
| HOST-03 | Fleet mini-overview (uptime/disk/alerts across *your* hosts — no tenants, no billing) | P2 | M | I | TODO |

## 18 · Mobile & PWA (operator on the couch)

| ID | Feature | Pri | Size | Test | Status |
|---|---|---|---|---|---|
| MOB-01 | Responsive UI (exists) + installable PWA with offline shell | P2 | M | E | DONE (core: webmanifest + service-worker app-shell cache, API never cached) |
| MOB-02 | Push notifications for DASH-06 alerts | P2 | M | I+SEC | TODO |

## 19 · Installer, updates & distros

| ID | Feature | Pri | Size | Test | Status |
|---|---|---|---|---|---|
| DIST-01 | One-line installer + first-run wizard (admin, bind, 2FA offer); clean uninstaller | P0 | L | E+ARM | DONE (core: `packaging/install.sh` sha256-verified install + rollback backup + hardened unit, web setup wizard in-panel when uninitialized, loopback default; uninstaller still TODO) |
| DIST-02 | Distro matrix: Debian/Ubuntu now → Rocky/Alma (dnf) → OpenEuler; x86_64 + ARM64 musl builds + CI | P0 | L | E | PARTIAL (2 arches today) |
| DIST-03 | Self-update with signature check + rollback; version banner in UI | P1 | L | I+E+ARM | PARTIAL (tagged releases published with SHA-256 checksums; installer keeps rollback binary; in-panel self-update + signatures still TODO) |
| DIST-04 | Official panel-in-Docker image (documented privileged mode) | P2 | M | E | TODO |

## Appendix A — Testing gates (starts immediately, applies to every section)

| ID | Item | Pri | Size | Test | Status |
|---|---|---|---|---|---|
| TEST-01 | Injectable command-runner seam (fake systemd/apt/nmcli/docker in tests) | P0 | M | U | TODO |
| TEST-02 | Integration harness: temp-dir sandboxes, fake docker.sock, in-process router tests | P0 | L | I | PARTIAL (CI now builds UI, enforces fmt/clippy -D warnings + cargo audit and runs unit tests; in-process router/e2e harness still TODO) |
| TEST-03 | E2E golden path on a sandbox Debian VM: login → site → TLS → DB → backup → restore | P0 | L | E | TODO |
| TEST-04 | Security pack: path traversal, cmdline secret leaks, webhook HMAC, authz, rate-limit | P0 | M | SEC | PARTIAL (unit guards in `files.rs`/`tokens.rs`) |
| TEST-05 | ARM device-lab smoke script (deploy to UNO Q, run checks) | P1 | M | ARM | TODO |
| TEST-06 | Release guardrails: binary ≤5 MB, idle-RAM note in release notes | P2 | S | I | TODO |

## Appendix B — Build order (feature-wise, not tier-wise)

1. **Make the core trustworthy:** TEST-01/02, ADR-02, SEC-02/03/04, APP-09, DASH-02/06/07.
2. **Own-site hosting:** WEB-01…04, TLS-01…03, DB-01…04, BACK-02…04.
3. **Sysadmin depth:** NET-02, SYS-05/06/07, TERM-03/04, SEC-05…08, AUTO-02/05/07.
4. **AI depth:** AI-03/04/06.
5. **Polish & edge:** RUN-01/02, EDGE-02, HOST-*, MOB-*, APP-06 catalogue growth (continuous).

*Status reviewed at each release. A `PARTIAL` gets split into rows rather than lingering.*
