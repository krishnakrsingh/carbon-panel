# File Map — Current → Destination

Every source file accounted for. Tick the row (in TRACKER.md, per task) when
its move commit lands. Paths are relative to repo root. Registry keys /
filenames / URLs do **not** change in any move (ADR-004).

## Backend (`carbon-server/src/` → `features/…` etc.)

| Current | Destination | Phase |
|---|---|---|
| `main.rs` | `main.rs` (thin) + `app/{router,tasks,health,middleware,cli}.rs` | 2 |
| `ui.rs` | `app/static_ui.rs` | 1 |
| `log.rs` | `core/log.rs` | 1 |
| `paths.rs` | `platform/paths.rs` | 1 |
| `state_db.rs` | `store/state_db.rs` | 1 |
| `distro.rs` | `platform/distro.rs` (pure cmd builders) | 1 (move), 4 (trait) |
| `auth.rs` | `features/identity/{routes,service,session,access}.rs` | 1 → split 3 |
| `totp.rs` | `features/identity/totp.rs` | 1 |
| `sshkeys.rs` | `features/identity/ssh_keys.rs` | 1 |
| `docker.rs` | `platform/docker_client.rs` + `features/containers/{containers,images,stacks,networks,volumes,registries,log_rotation}.rs` | 1 → split 3 |
| `catalog.rs` | `features/catalog/{templates,custom_templates}.rs` (+ DB engine catalog → `features/databases/engines.rs` data) | 1 → 3 |
| `deploys.rs` | `features/deploys/{pipelines,engine,webhook,live_logs}.rs` | 1 → split 3 |
| `detect.rs` | `features/deploys/detect.rs` | 1 |
| `sites.rs` | `features/sites/{sites,nginx_render,options,uploads}.rs` | 1 → split 3 |
| `site_analytics.rs` | `features/sites/analytics.rs` | 1 |
| `wordpress.rs` | `features/sites/wordpress.rs` | 1 |
| `acme.rs` | `features/edge/acme/{client,service}.rs` | 1 → split 3 |
| `certs.rs` | `features/edge/certs.rs` | 1 |
| `dns_check.rs` | `features/edge/dns.rs` | 1 |
| `tunnel.rs` | `features/edge/tunnel.rs` (+ `cloudflare.rs` extracted in 3) | 1 → 3 |
| `profile.rs` | `features/edge/panel_domain.rs` | 1 |
| `publish.rs` | `features/edge/publish.rs` | 1 |
| `databases.rs` | `features/databases/engines.rs` | 1 |
| `db_ops.rs` | `features/databases/ops.rs` (+ tuning/stats split in 3) | 1 → 3 |
| `waf.rs` | `features/security/waf.rs` | 1 |
| `fail2ban.rs` | `features/security/fail2ban.rs` | 1 |
| `tamper.rs` | `features/security/tamper.rs` | 1 |
| `security_audit.rs` | `features/security/audit.rs` | 1 |
| `ssh_hardening.rs` | `features/security/ssh_hardening.rs` | 1 |
| `network.rs` | `features/security/firewall.rs` (firewall/ports rules) + `features/host/network.rs` (ports/wifi views) | 1 (decide split at move time, note here) |
| `backups.rs` | `features/backups/local.rs` | 1 |
| `cloud_backup.rs` | `features/backups/cloud.rs` | 1 |
| `migration.rs` | `features/backups/migration.rs` | 1 |
| `telemetry.rs` + `metrics.rs` | `features/observability/metrics.rs` (sampler+history+SSE merged) | 1 → merge 3 |
| `activity.rs` | `features/observability/activity.rs` | 1 |
| `journal.rs` | `features/observability/journal.rs` | 1 |
| `monitors.rs` | `features/observability/monitors.rs` | 1 |
| `notifications.rs` | `features/observability/notifications.rs` | 1 |
| `search.rs` | `features/observability/search.rs` | 1 |
| `doctor.rs` | `features/observability/doctor.rs` | 1 |
| `packages.rs` | `features/host/packages.rs` | 1 |
| `services.rs` | `features/host/services.rs` | 1 |
| `processes.rs` | `features/host/processes.rs` | 1 |
| `cron.rs` | `features/host/cron.rs` | 1 |
| `terminal.rs` | `features/host/terminal.rs` | 1 |
| `files.rs` | `features/host/files.rs` | 1 |
| `hosts.rs` | `features/host/hosts.rs` | 1 |
| `updater.rs` | `features/host/updater.rs` | 1 |
| `vpn.rs` | `features/host/vpn.rs` | 1 |
| `mcp/mod.rs` | `features/mcp/mod.rs` (+ `AppState` wiring in Phase 2) | 1–2 |
| `mcp/tools.rs` | `features/mcp/tools/<domain>.rs` (9 domain files) | 1 → split 3 |
| `mcp/{oauth,tokens,pair,policy,approvals,jobs,undo,runbook,rest,exec}.rs` | `features/mcp/<same>.rs` | 1 |

## Frontend (`carbon-ui/src/` → `features/…` etc.)

| Current | Destination | Phase |
|---|---|---|
| `main.tsx` | `main.tsx` (providers wired here) | 1/5 |
| `App.tsx` | `app/App.tsx` (shell only) + `app/{nav,providers,router}.ts(x)` extracted | 1 → slim 5 |
| `index.css` | stays (split by feature only if it grows) | — |
| `vite-env.d.ts` | stays | — |
| `lib/api.ts` | `shared/api/client.ts` + `shared/utils/` (fmt*) + per-feature `api.ts`/`types.ts` | 1 → 5 |
| `lib/utils.test.ts` | `shared/utils/utils.test.ts` | 1 |
| `components/UI.tsx` | `shared/ui/<OneComponentPerFile>.tsx` | 1 → 5 |
| `components/AuthScreen.tsx` | `features/identity/components/AuthScreen.tsx` | 1 |
| `components/CodeEditor.tsx` | `shared/ui/CodeEditor.tsx` (used by files/sites) | 1 |
| `components/AppLogo.tsx` | `shared/ui/AppLogo.tsx` | 1 |
| `pages/Overview.tsx` | `features/observability/pages/Overview.tsx` | 1 |
| `pages/ActivityPage.tsx` | `features/observability/pages/ActivityPage.tsx` | 1 |
| `pages/MonitorsPage.tsx` | `features/observability/pages/MonitorsPage.tsx` | 1 |
| `pages/SystemPages.tsx` → logs | `features/observability/pages/SystemLogsPage.tsx` | 1 (split first) |
| `pages/SystemPages.tsx` → processes/services/packages | `features/host/pages/<Same>Page.tsx` | 1 |
| `pages/SystemPages.tsx` → firewall | `features/security/pages/FirewallPage.tsx` | 1 |
| `pages/HardwarePage.tsx` | `features/host/pages/HardwarePage.tsx` | 1 |
| `pages/FilesPage.tsx` | `features/host/pages/FilesPage.tsx` | 1 |
| `pages/TerminalPage.tsx` | `features/host/pages/TerminalPage.tsx` | 1 |
| `pages/CronPage.tsx` | `features/host/pages/CronPage.tsx` | 1 |
| `pages/Sites.tsx` | `features/sites/pages/SitesPage.tsx` | 1 |
| `pages/DomainsPage.tsx` | `features/edge/pages/DomainsPage.tsx` | 1 |
| `pages/AppStore.tsx` | `features/catalog/pages/AppStorePage.tsx` | 1 |
| `pages/Containers.tsx` | `features/containers/pages/ContainersPage.tsx` | 1 |
| `pages/ProjectsPage.tsx` | `features/deploys/pages/DeploymentsPage.tsx` | 1 |
| `pages/Databases.tsx` | `features/databases/pages/DatabasesPage.tsx` | 1 |
| `pages/SecurityPage.tsx` | `features/security/pages/SecurityPage.tsx` | 1 |
| `pages/BackupsPage.tsx` | `features/backups/pages/BackupsPage.tsx` | 1 |
| `pages/Agents.tsx` | `features/mcp/pages/AgentsPage.tsx` | 1 |
| `pages/SettingsPage.tsx` | `features/identity/pages/SettingsPage.tsx` (account parts) — panel/profile tabs stay with their owning feature if split later | 1 |

## New files created by the programme

| New file | Created in |
|---|---|
| `scripts/route_inventory.py`, `docs/planning/baseline/INVENTORY.md` | Phase 0 |
| `carbon-server/src/app/{mod,router,tasks,health,middleware,cli}.rs` | Phase 1–2 |
| `carbon-server/src/core/{error,exec,time,validate}.rs` (+ `log.rs` moved) | Phase 4 (time/exec may land earlier per-feature) |
| `carbon-server/src/platform/docker_client.rs` | Phase 3 |
| `carbon-ui/src/shared/api/{client,errors}.ts`, `shared/hooks/*`, per-feature `api.ts`/`types.ts` | Phase 5 |
