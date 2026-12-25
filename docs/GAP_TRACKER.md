# Carbon Panel — Gap Tracker

> **Active backlog:** **26 remaining items**
> Rule: delete completed items immediately so only remaining work stays listed.

**Legend:** `P1` = major competitive gap · `P2` = strong differentiator / polish · `P3` = future scale | `S` ≤ 1 day · `M` 2–4 days · `L` 1–2 weeks

---

## P1 · Major Gaps (10 items)

### Quick & Medium (`S` / `M`)
- [ ] **`DEP-05` [P1 · M]** **Zero-Downtime Blue/Green Container Swap** — Build new container on temp port, wait for healthcheck HTTP 200, switch Nginx upstream atomically, drain & remove old container.
  - *Files:* `carbon-server/src/deploys.rs`, `carbon-server/src/sites.rs`
- [ ] **`DB-U04` [P1 · M]** **Per-Database Scheduled Automated Backups** — Quick **Schedule Backup** button on each database row (wires straight into Backup Policies with retention + optional cloud upload).
  - *Files:* `carbon-ui/src/pages/Databases.tsx`, `carbon-server/src/backups.rs`
- [ ] **`BKP-02` [P1 · M]** **1-Click "Auto-Backup Before Risky Action"** — Automatically snapshot a stack/database/site right before upgrading an image, restoring a dump, or editing critical config.
  - *Files:* `carbon-server/src/backups.rs`, `carbon-server/src/docker.rs`, `carbon-server/src/databases.rs`
- [ ] **`BKP-03` [P1 · M]** **Backup Verify / Dry-Run Restore Check** — Verify archive integrity, checksum, and decryption automatically after backup creation; alert immediately if corrupted or 0 bytes.
  - *Files:* `carbon-server/src/backups.rs`, `carbon-server/src/cloud_backup.rs`
- [ ] **`MON-04` [P1 · M]** **Unified Log Search (`SYS-05`)** — Single search page spanning `journalctl` + Docker container logs + Nginx access/error logs + Carbon audit log with severity chips & time range.
  - *Files:* `carbon-server/src/journal.rs`, `carbon-ui/src/pages/SystemPages.tsx`
- [ ] **`UX-02` [P1 · S]** **Consistent Dark Mode Audit Across Every Page** — Visually audit all pages in light & dark modes (contrast, borders, Recharts axes, xterm theme, drawer shadows, code blocks).
  - *Files:* `carbon-ui/src/index.css`, `carbon-ui/src/pages/*.tsx`

### Large (`L`)
- [ ] **`DEP-04` [P1 · L]** **PR / Branch Preview Deployments (`AUTO-05`)** — Spin up ephemeral preview containers + auto-subdomains (`pr-42.app.example.com`) on GitHub PR webhooks and tear them down when closed/merged.
  - *Files:* `carbon-server/src/deploys.rs`, `carbon-server/src/sites.rs`, `carbon-server/src/tunnel.rs`
- [ ] **`WEB-U06` [P1 · L]** **Managed WordPress Experience (`WEB-06`)** — 1-click WordPress + DB + SSL + WP-CLI dashboard (login-as-admin link, plugin/theme updates, backup/clone/staging, maintenance mode toggle).
  - *Files:* `carbon-server/src/sites.rs`, `carbon-ui/src/pages/Sites.tsx`
- [ ] **`ARC-01` [P1 · L]** **SQLite State Store Migration (`ADR-02`)** — Move mutable registries (sites, deploys, backups, monitors, crons, notifications, activity, sessions) from flat JSON files to embedded SQLite (`WAL` mode) with automatic migration on startup.
  - *Files:* `carbon-server/Cargo.toml`, new `carbon-server/src/db.rs`, all state modules
- [ ] **`ARC-02` [P1 · L]** **Distro & Firewall Abstraction (`ADR-03`)** — Support `dnf`/`yum` (AlmaLinux, Rocky, Fedora) alongside `apt`/`dpkg` (Debian, Ubuntu), plus `nftables`/`ufw`/`firewalld` alongside `iptables`.
  - *Files:* `carbon-server/src/packages.rs`, `carbon-server/src/network.rs`

---

## P2 · Polish & Differentiators (14 items)

### Quick (`S`)
- [ ] **`MON-06` [P2 · S]** **Web Push Notifications (`MOB-02`)** — Browser/PWA push alerts for critical incidents when installed on mobile.
  - *Files:* `carbon-ui/public/sw.js`, `carbon-server/src/notifications.rs`
- [ ] **`UX-04` [P2 · S]** **Mobile Responsive Drawer & Touch Targets Audit** — Test every table/drawer/modal at `390x844` so Carbon is genuinely usable from a phone when an alert fires.
  - *Files:* `carbon-ui/src/App.tsx`, `carbon-ui/src/pages/*.tsx`

### Medium (`M`)
- [ ] **`DKR-09` [P2 · M]** **Container Clone / Duplicate & Export as Compose YAML** — Turn any manually run container into a clean, editable `docker-compose.yml` stack in one click.
  - *Files:* `carbon-server/src/docker.rs`, `carbon-ui/src/pages/Containers.tsx`
- [ ] **`DKR-12` [P2 · M]** **Log Rotation Policy Default & Editor** — Prevent Docker JSON logs from filling VPS disks silently; allow setting `max-size` / `max-file` defaults.
  - *Files:* `carbon-server/src/docker.rs`, `carbon-ui/src/pages/SettingsPage.tsx`
- [ ] **`DEP-07` [P2 · M]** **GitHub / GitLab OAuth Repo Picker** — Optional connected Git account so users pick repos from a dropdown instead of pasting URLs.
  - *Files:* `carbon-server/src/deploys.rs`, `carbon-ui/src/pages/ProjectsPage.tsx`
- [ ] **`DEP-08` [P2 · M]** **Multi-Service Monorepo Root Directory & Watch Paths** — Allow setting a root subdirectory (`apps/web`) and trigger rebuilds only when matching paths change.
  - *Files:* `carbon-server/src/deploys.rs`, `carbon-ui/src/pages/ProjectsPage.tsx`
- [ ] **`WEB-U07` [P2 · M]** **IP / Country Block, Rate Limiting & Hotlink Protection per Site** — Visual sliders right inside the site's Security tab.
  - *Files:* `carbon-server/src/waf.rs`, `carbon-ui/src/pages/Sites.tsx`
- [ ] **`FIL-07` [P2 · M]** **SMART Disk Health & Mounts/`fstab` Viewer (`FILE-07`)** — Read-only SMART wear/temperature/bad-sector report + mounted partitions summary.
  - *Files:* `carbon-server/src/telemetry.rs`, `carbon-ui/src/pages/HardwarePage.tsx`
- [ ] **`FIL-08` [P2 · M]** **Temporary Share Links (`FILE-05`)** — Generate signed expiring download URLs (with optional password) for sharing a file/backup directly from the panel.
  - *Files:* `carbon-server/src/files.rs`, `carbon-ui/src/pages/FilesPage.tsx`
- [ ] **`SEC-U04` [P2 · M]** **Passkeys / WebAuthn Login** — Touch ID / Face ID / YubiKey passwordless login alongside Argon2id + TOTP.
  - *Files:* `carbon-server/src/auth.rs`, `carbon-ui/src/components/AuthScreen.tsx`, `carbon-ui/src/pages/SettingsPage.tsx`
- [ ] **`SEC-U06` [P2 · M]** **Optional Lightweight Collaborator / Read-Only Role** — Allow inviting read-only or deploy-only users without giving root shell/admin access.
  - *Files:* `carbon-server/src/auth.rs`, `carbon-ui/src/pages/SettingsPage.tsx`
- [ ] **`TRM-02` [P2 · M]** **Named Persistent Terminal Sessions** — Optional `tmux`/PTY keep-alive so refreshing the browser doesn't kill a long-running script or upgrade.
  - *Files:* `carbon-server/src/terminal.rs`, `carbon-ui/src/pages/TerminalPage.tsx`
- [ ] **`ARC-04` [P2 · M]** **Real Systemd Unit Editor (`SYS-03`) & Upgrade-All Button (`SYS-06`)** — Inspect unit files, toggle enable-on-boot, highlight masked units, and run safe `apt upgrade` with live streaming output.
  - *Files:* `carbon-server/src/services.rs`, `carbon-server/src/packages.rs`, `carbon-ui/src/pages/SystemPages.tsx`

### Large (`L`)
- [ ] **`ARC-06` [P2 · L]** **Optional Native App Runtimes (`RUN-02` / `RUN-03` / `RUN-04`)** — Systemd service generators for bare-metal Node (NVM), Python (venv + uvicorn/gunicorn), and Go binaries when users skip Docker.
  - *Files:* new `carbon-server/src/runtimes.rs`

---

## P3 · Future Scale (2 items)

- [ ] **`TRM-05` [P3 · M]** **Session Recording & Cast Replay (`TERM-03`)** — Optional asciinema-compatible session audit recording for compliance/AI-exec review.
  - *Files:* `carbon-server/src/terminal.rs`
- [ ] **`ARC-07` [P3 · M]** **Fleet Mini-Overview Across Your Hosts (`HOST-03`)** — Combined CPU/RAM/disk/alert summary across all hosts registered in `/api/hosts`.
  - *Files:* `carbon-ui/src/pages/Overview.tsx`, `carbon-server/src/hosts.rs`

---

## Verification Commands

```powershell
cargo fmt --manifest-path 1panel\carbon-server\Cargo.toml --check
cargo clippy --manifest-path 1panel\carbon-server\Cargo.toml --locked --all-targets -- -D warnings
cargo test --manifest-path 1panel\carbon-server\Cargo.toml --locked
npm --prefix 1panel\carbon-ui test
npm --prefix 1panel\carbon-ui run build
```
