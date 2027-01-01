# Product

## One-line positioning

**Carbon lets an AI agent operate a real Linux server safely — with scopes, approvals, hard safety limits, undo, and an audit trail an operator can trust.**

## The user and the pain

**Primary user:** a developer who wants to hand deployment/ops of a side project or small production box to a coding agent, but will not paste an SSH key into an LLM or let it run arbitrary root commands unattended.

**Pain today:**
- Letting an agent SSH into a VPS means the agent holds root and the operator has no scoped permissions, no approval step, no structured audit, and no easy rollback.
- Hosting dashboards (Coolify, Dokploy, CasaOS, Cloudron, HestiaCP, Portainer) are built for humans clicking; their APIs are not designed around agent safety.
- Managed PaaS is great until you need a real VPS, your own DNS, a database bound to loopback, or cheap fixed pricing.

**Carbon's answer:** keep the agent on a narrow MCP endpoint, make every privileged call explicit and reviewable, block the unrecoverable mistakes, and snapshot what can be undone.

## Wedge: the golden path

One prompt, one result, verified on a fresh Ubuntu VPS:

> Deploy a Git repo with its database, HTTPS on a custom domain, and daily backups — then prove you can roll it back.

If that flow is not flawless on a real host, nothing else in the product matters.

Primary stacks for the first release (everything else is "supported if it works"):
1. Node/Next.js + Postgres (Docker Compose).
2. Static site / SPA behind Nginx with Let's Encrypt.
3. Any repo with a `Dockerfile`.

## What we keep (and invest in)

- **MCP control plane**: scoped tokens, presets/toolsets, approvals, pause switch, audit, sessions.
- **Agent-safe execution**: container sandbox by default (host mode explicit opt-out), deny-listed shell, bounded exec, path guards.
- **Deploy**: Git pipeline for the three golden-path stacks, rollback.
- **Runtime**: Docker containers/Compose, core databases (Postgres, MySQL/MariaDB, SQLite), Nginx + TLS, local + S3 backups.
- **Undo snapshots** and activity log.
- **Operator console**: approve/deny, token management, pairing, status, rollback.
- **Identity**: Argon2id, TOTP, sessions, IP allowlist.

## Non-goals (frozen; do not add features here)

- Competing with Coolify/Dokploy/Portainer/CasaOS on breadth.
- WordPress management, site builders, plugin dashboards.
- Long tail of 16 database engines and 44 app templates — trim to the ones the golden path needs.
- Firewall/WAF/Fail2ban/package-manager/SSH-hardening GUIs as a selling point.
- Multi-tenant hosting, reseller billing, client portals.
- Multi-cloud/Kubernetes orchestration.

Existing code for frozen areas may remain until removed safely, but it gets **no new work** and is not part of the pitch.

## Differentiators (defensible ones)

1. **Trust model for agents** — scoped tokens + in-turn approvals + deny-list + audit + undo in one place.
2. **Single static binary** — no Node/Python/DB server to run the panel itself; embeds UI and state (`redb`).
3. **MCP-native, not MCP-bolted-on** — every tool maps to the same hardened domain handlers the UI uses; tool exposure is curated per token.
4. **Operator-in-the-loop** — approval happens inside the agent's turn, not in a separate ticket.

## Success metrics (next 90 days)

- A new user on fresh Ubuntu 22.04/24.04 goes from install to deployed app + DB + TLS + backup + verified rollback in **< 10 minutes** via an agent.
- Nightly real-VPS golden-path test is green for 14 consecutive days.
- 5 design partners use it on a real box; at least 2 keep an app running for 30 days.
- Zero critical/high findings in the security review of the MCP surface.
- Docs and README contain no claim that is not covered by an automated test or a dated manual verification note.
