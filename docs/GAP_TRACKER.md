# Carbon Panel — Gap Tracker

> **Active backlog:** **19 remaining items**
> Rule: delete completed items immediately so only remaining work stays listed.

**Legend:** `P1` = major competitive gap · `P2` = strong differentiator / polish · `P3` = future scale | `S` ≤ 1 day · `M` 2–4 days · `L` 1–2 weeks

## Verification coverage (live-verified in Linux containers)

Auth/TOTP, deploys (streaming/concurrency/rollback), **blue/green swaps (DEP-05)**, **PR preview deployments (DEP-04)**, Docker + Compose lifecycle, MySQL/Postgres/MariaDB (dump/compressed/users/grants/rotation/restore), WAF/Fail2ban/nginx, rclone local + S3-compatible, encrypted backups, **pre-action safety backups (BKP-02)**, **log-rotation policy (DKR-12)**, migration export/import, monitors, notifications, packages **on apt + dnf**, **firewall editors on iptables/nftables/ufw/firewalld (ARC-02)**, cron, PTY caps, file-manager path guards, collection caps, ACME HTTP-01 + DNS-01 (Pebble + mock Cloudflare), nginx reload, **embedded redb state store (ARC-01)** — all registries + panel config are DB-authoritative in `state.redb` with JSON mirrors written best-effort for rollback; legacy JSON-only installs auto-migrate on first load. Deliberately not migrated: MCP token store (own locked cache), MCP approvals (fail-closed file semantics), activity/metrics append-only logs, and live sessions (memory-only by design).

Externally blocked (cannot be completed without real credentials/infrastructure):
- **Tunnel publish to real Cloudflare** — needs a Cloudflare account + zone + API token with Tunnel Edit; mock-verified up to the API boundary.
- **Real S3/R2/MinIO** — MinIO removed its public images/binaries (401/410); verified against SeaweedFS speaking the same S3 API.
- **systemd service control** — verified error paths + allowlist; real `systemctl` requires a systemd host (systemd-in-Docker is blocked by Docker Desktop nested cgroups v2).
- **Tailscale up/down** — needs a Tailscale account + `tailscaled` on the host.
- **Real Let's Encrypt issuance** — needs a publicly resolvable domain on :80 (HTTP-01) / zone control (DNS-01); fully exercised against Pebble instead.


---

## P1 · Major Gaps (4 items)

### Quick & Medium (`S` / `M`)
- [ ] **`DB-U04` [P1 · M]** **Per-Database Scheduled Automated Backups** — Quick **Schedule Backup** button on each database row (wires straight into Backup Policies with retention + optional cloud upload).
  - *Files:* `carbon-ui/src/pages/Databases.tsx`, `carbon-server/src/features/backups/local.rs`
- [ ] **`MON-04` [P1 · M]** **Unified Log Search (`SYS-05`)** — Single search page spanning `journalctl` + Docker container logs + Nginx access/error logs + Carbon audit log with severity chips & time range.
  - *Files:* `carbon-server/src/features/observability/journal.rs`, `carbon-ui/src/pages/SystemPages.tsx`
- [ ] **`UX-02` [P1 · S]** **Consistent Dark Mode Audit Across Every Page** — Visually audit all pages in light & dark modes (contrast, borders, Recharts axes, xterm theme, drawer shadows, code blocks).
  - *Files:* `carbon-ui/src/index.css`, `carbon-ui/src/pages/*.tsx`

### Large (`L`)
- [ ] **`WEB-U06` [P1 · L]** **Managed WordPress Experience (`WEB-06`)** — 1-click WordPress + DB + SSL + WP-CLI dashboard (login-as-admin link, plugin/theme updates, backup/clone/staging, maintenance mode toggle).
  - *Files:* `carbon-server/src/features/sites/vhosts.rs`, `carbon-ui/src/pages/Sites.tsx`

---

## P2 · Polish & Differentiators (13 items)

### Quick (`S`)
- [ ] **`MON-06` [P2 · S]** **Web Push Notifications (`MOB-02`)** — Browser/PWA push alerts for critical incidents when installed on mobile.
  - *Files:* `carbon-ui/public/sw.js`, `carbon-server/src/features/observability/notifications.rs`
- [ ] **`UX-04` [P2 · S]** **Mobile Responsive Drawer & Touch Targets Audit** — Test every table/drawer/modal at `390x844` so Carbon is genuinely usable from a phone when an alert fires.
  - *Files:* `carbon-ui/src/App.tsx`, `carbon-ui/src/pages/*.tsx`

### Medium (`M`)
- [ ] **`DKR-09` [P2 · M]** **Container Clone / Duplicate & Export as Compose YAML** — Turn any manually run container into a clean, editable `docker-compose.yml` stack in one click.
  - *Files:* `carbon-server/src/features/containers/lifecycle.rs`, `carbon-ui/src/pages/Containers.tsx`
- [ ] **`DEP-07` [P2 · M]** **GitHub / GitLab OAuth Repo Picker** — Optional connected Git account so users pick repos from a dropdown instead of pasting URLs.
  - *Files:* `carbon-server/src/features/deploys/pipelines.rs`, `carbon-ui/src/pages/ProjectsPage.tsx`
- [ ] **`DEP-08` [P2 · M]** **Multi-Service Monorepo Root Directory & Watch Paths** — Allow setting a root subdirectory (`apps/web`) and trigger rebuilds only when matching paths change.
  - *Files:* `carbon-server/src/features/deploys/pipelines.rs`, `carbon-ui/src/pages/ProjectsPage.tsx`
- [ ] **`WEB-U07` [P2 · M]** **IP / Country Block, Rate Limiting & Hotlink Protection per Site** — Visual sliders right inside the site's Security tab.
  - *Files:* `carbon-server/src/features/security/waf.rs`, `carbon-ui/src/pages/Sites.tsx`
- [ ] **`FIL-07` [P2 · M]** **SMART Disk Health & Mounts/`fstab` Viewer (`FILE-07`)** — Read-only SMART wear/temperature/bad-sector report + mounted partitions summary.
  - *Files:* `carbon-server/src/features/observability/telemetry.rs`, `carbon-ui/src/pages/HardwarePage.tsx`
- [ ] **`FIL-08` [P2 · M]** **Temporary Share Links (`FILE-05`)** — Generate signed expiring download URLs (with optional password) for sharing a file/backup directly from the panel.
  - *Files:* `carbon-server/src/features/host/files.rs`, `carbon-ui/src/pages/FilesPage.tsx`
- [ ] **`SEC-U04` [P2 · M]** **Passkeys / WebAuthn Login** — Touch ID / Face ID / YubiKey passwordless login alongside Argon2id + TOTP.
  - *Files:* `carbon-server/src/features/identity/auth.rs`, `carbon-ui/src/components/AuthScreen.tsx`, `carbon-ui/src/pages/SettingsPage.tsx`
- [ ] **`SEC-U06` [P2 · M]** **Optional Lightweight Collaborator / Read-Only Role** — Allow inviting read-only or deploy-only users without giving root shell/admin access.
  - *Files:* `carbon-server/src/features/identity/auth.rs`, `carbon-ui/src/pages/SettingsPage.tsx`
- [ ] **`TRM-02` [P2 · M]** **Named Persistent Terminal Sessions** — Optional `tmux`/PTY keep-alive so refreshing the browser doesn't kill a long-running script or upgrade.
  - *Files:* `carbon-server/src/features/host/terminal.rs`, `carbon-ui/src/pages/TerminalPage.tsx`
- [ ] **`ARC-04` [P2 · M]** **Real Systemd Unit Editor (`SYS-03`) & Upgrade-All Button (`SYS-06`)** — Inspect unit files, toggle enable-on-boot, highlight masked units, and run safe `apt upgrade` with live streaming output.
  - *Files:* `carbon-server/src/features/host/services.rs`, `carbon-server/src/features/host/packages.rs`, `carbon-ui/src/pages/SystemPages.tsx`

### Large (`L`)
- [ ] **`ARC-06` [P2 · L]** **Optional Native App Runtimes (`RUN-02` / `RUN-03` / `RUN-04`)** — Systemd service generators for bare-metal Node (NVM), Python (venv + uvicorn/gunicorn), and Go binaries when users skip Docker.
  - *Files:* new `carbon-server/src/features/host/runtimes.rs`

---

## P3 · Future Scale (2 items)

- [ ] **`TRM-05` [P3 · M]** **Session Recording & Cast Replay (`TERM-03`)** — Optional asciinema-compatible session audit recording for compliance/AI-exec review.
  - *Files:* `carbon-server/src/features/host/terminal.rs`
- [ ] **`ARC-07` [P3 · M]** **Fleet Mini-Overview Across Your Hosts (`HOST-03`)** — Combined CPU/RAM/disk/alert summary across all hosts registered in `/api/hosts`.
  - *Files:* `carbon-ui/src/pages/Overview.tsx`, `carbon-server/src/features/host/hosts.rs`

---

## Verification Commands

```powershell
cargo fmt --manifest-path carbon-server\Cargo.toml --check
cargo clippy --manifest-path carbon-server\Cargo.toml --locked --all-targets -- -D warnings
cargo test --manifest-path carbon-server\Cargo.toml --locked
npm --prefix carbon-ui test
npm --prefix carbon-ui run build
python scripts\route_inventory.py --check-contract
python scripts\check_boundaries.py
```
