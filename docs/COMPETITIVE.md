# Carbon vs. the real panels — competitive analysis

*Reviewed against 1Panel (v2), aaPanel, Coolify and Dokploy documentation,
December 2026. Carbon's locked positioning (see FEATURE_TRACKER): a
single-operator, agent-native panel for your own VPS/board. We do not chase
multi-tenant hosting; we *do* chase the buyer who purchases a VPS, installs
a panel, connects their coding agent, and ships projects through it.*

## The golden path (our persona)

1. Buy a VPS → one-line install → **first-run setup wizard in the browser**
2. Point a domain at the box → panel terminates TLS (ACME/Tunnel)
3. Connect an agent (Claude Code/OpenCode/Cursor) with a scoped token
4. Agent (or human, via UI) deploys a Git project: build → env → run
5. Project goes live on its domain with HTTPS
6. Iterate: logs, redeploy on push, rollback, database, backups

## Scorecard

| Capability | 1Panel | aaPanel | Coolify / Dokploy | Carbon |
|---|---|---|---|---|
| Install footprint | Go binary + Docker-managed apps; runs ~1–2 GB | LAMP-oriented, heavier | Laravel/Swarm + Postgres + Redis + Traefik stack (min 2 GB RAM) | **One static Rust binary + embedded UI; whole host ≈400 MiB on ARM** |
| First-run setup | Web wizard + security entrance | Web wizard | Web wizard / root user setup | ✅ Web setup wizard; permanently closes after init |
| App catalog | 187+ apps with form wizards | 100+ plugins | 360+ one-click services (Coolify) | 18 curated templates (YAML deploy; env via stack `.env` manager) |
| Git app deployment | Via websites/apps (Docker) | Manual/compose | **Any app: buildpack/Dockerfile/Compose/static + auto-deploy** | ✅ Compose / Dockerfile / static targets, branch picker, webhook, build command, per-pipeline env |
| Preview deployments per PR | ❌ | ❌ | ✅ both | ❌ (roadmap: ephemeral compose project per PR) |
| Rollback | App version rollback | Snapshots | ✅ to retained images | ❌ (roadmap: retain previous image per pipeline) |
| Env/secrets | Per-app forms | Per-app | Per-app/project/environment, encrypted, build-vs-runtime split, external vaults (Dokploy) | Per-stack `.env` (0600, write-only) + per-pipeline env; no build/runtime split yet |
| Domain + TLS | ✅ One-click site + Let's Encrypt | ✅ | ✅ Traefik automatic HTTPS | ✅ One-click stack publish (proxy site) + ACME issue/renew; or Cloudflare Tunnel |
| Databases | GUI CRUD + phpMyAdmin etc. | phpMyAdmin | One-click engines + scheduled S3 backups | ✅ Detect + DB list/create/drop, SQL dump/restore; user CRUD still TODO |
| Backups | Local + 11 cloud targets, snapshots | Cloud storage | Scheduled DB/volume backups to S3 | Local + scp policies with retention; encryption/S3 still TODO |
| Firewall/WAF | Firewall UI + WAF (Pro) | Firewall + WAF | Proxy-level only | Firewall rule editor (dry-run, SSH lockout guard); WAF via bundled NPM/ModSecurity app |
| Users/RBAC | Pro: RBAC, passkeys | Multi-user | Teams, per-member permissions | Single operator by design; **scoped agent tokens** instead of human sub-users |
| Monitoring/alerts | Basic metrics, website monitoring (Pro) | Basic | App logs/metrics basics | 2s SSE telemetry, 7d history, Doctor, Telegram/webhook alerts |
| **Agent access** | AI gateway, skills hub, hosted agents (OpenClaw) | — | Official MCP server (team/project-scoped API+MCP tokens, Coolify); MCP package (Dokploy) | **72 MCP tools over one Streamable-HTTP endpoint; scopes per token; every tool reuses the hardened UI handlers; operator approval gates for dangerous calls; full audit trail** |
| License/cost | OSS free; Pro/Ent paid tiers gate WAF/RBAC/multi-node | Free + Pro | Apache-2.0 (Dokploy partly proprietary) | MIT, single free tier, no feature gates |

## Where Carbon wins

- **Footprint & simplicity:** the whole panel is one musl binary. On a
  $5 VPS (or a 3.6 GiB ARM board) that leaves the machine to *your* apps,
  not to the control plane. Coolify-class stacks need ~2 GB before the
  first app deploys.
- **Agent-native, not agent-bolted:** external coding agents operate the
  entire host (containers, files, deploys, databases, firewall, tunnels)
  through the same code paths as the UI, with per-token scopes, rate
  limits, approval gates, and audit logging. Competitors' MCP/API tokens
  are scoped to *their* resources; ours reach the whole sysadmin surface
  safely.
- **Private by default:** loopback bind, setup wizard that permanently
  closes, TOTP, IP allowlist, CSRF/CSP hardening, fail-closed config.
  Most rivals assume a public login page.
- **No paywall:** WAF-adjacent proxying, 2FA, backups, multi-app deploys —
  everything is MIT-licensed. (1Panel gates WAF, tamper protection,
  uptime monitoring, RBAC and multi-node behind Pro/Enterprise.)

## Where Carbon still loses (honest gaps, roughly by buyer impact)

1. **Catalog breadth:** 18 templates vs 187+ (1Panel) / 360+ (Coolify).
   Mitigation: templates are plain Compose YAML in Rust — growth is
   mechanical; community manifests are the lever (planned: external
   manifest registry, APP-06).
2. **Buildpacks:** Coolify/Dokploy deploy `package.json` repos with zero
   config (Nixpacks/Railpack). Carbon needs a Dockerfile or Compose file.
   Roadmap: detector that generates a Dockerfile for common Node/Python/
   Go layouts (still TODO, deliberately not a misleading one-click).
3. **Preview deployments & rollback** (Coolify/Dokploy have both).
   Roadmap: per-PR ephemeral stack from the same pipeline definition;
   retain previous image tag per pipeline for one-click rollback.
4. **Database user management** and scheduled logical DB backups to S3.
   Database *objects* are managed today; users/grants are the next slice.
5. **Backup destinations:** local + scp only vs S3/R2/WebDAV everywhere
   else. Roadmap: rclone-based destinations (BACK-03).
6. **Human multi-user/RBAC & teams** — acknowledged non-goal for the
   single-operator persona; agent tokens fill the delegation niche.

## Positioning

> *“Coolify deploys your apps. 1Panel administers your server. Carbon puts
> an autonomous, approval-gated sysadmin agent on your VPS — in a single
> ~5 MB binary that sips RAM.”*
>
> The buyer is not choosing a hosting business platform; they are choosing
> how their coding agent ships code to a box they own. Every feature we
> ship is judged against that golden path, not against feature-for-feature
> parity with 100M-install panels.
