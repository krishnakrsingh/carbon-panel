<div align="center">

<a href="https://github.com/krishnakrsingh/carbon-panel">
  <img src="docs/assets/banner.svg" alt="Carbon Panel — Element 06, Agent-Native Linux VPS Control Plane" width="100%" />
</a>

<br />

# **C** · Carbon Panel

### **The agent-native Linux VPS control plane.**
*Four covalent bonds — **AI Agents**, **Compute**, **Data**, and **Security** — built for production cloud servers and the AI coding tools that run them.*

<br />

<a href="https://github.com/krishnakrsingh/carbon-panel/releases"><img src="https://img.shields.io/badge/release-v4.0-059669?style=flat-square" alt="Release v4.0" /></a>
<a href="https://modelcontextprotocol.io"><img src="https://img.shields.io/badge/MCP-104%20Tools%20%7C%2012%20Resources-111113?style=flat-square" alt="104 MCP Tools" /></a>
<a href="docs/API.md"><img src="https://img.shields.io/badge/Auth-OAuth%202.1%20%2B%20PKCE-2563eb?style=flat-square" alt="OAuth 2.1 + PKCE" /></a>
<a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-52525b?style=flat-square" alt="MIT License" /></a>
<a href="https://github.com/krishnakrsingh/carbon-panel/actions"><img src="https://img.shields.io/github/actions/workflow/status/krishnakrsingh/carbon-panel/build.yml?branch=main&style=flat-square&label=CI" alt="CI Status" /></a>

<br />
<br />

[**Quick Start**](#-quick-start) &nbsp;·&nbsp;
[**Connect AI Tools**](#-connect-your-ai-tools) &nbsp;·&nbsp;
[**The Carbon Model**](#-the-carbon-model) &nbsp;·&nbsp;
[**Comparison**](#-how-carbon-compares) &nbsp;·&nbsp;
[**How Agents Work**](#-how-agents-work-inside-carbon) &nbsp;·&nbsp;
[**Docs**](#-documentation)

</div>

---

## Dashboard

<p align="center">
  <img src="docs/assets/dashboard.jpg" alt="Carbon Panel Dashboard — Light-mode UI with live telemetry, Security Score, MCP Approval Gate, Active Stacks, and Connected AI Agents" width="100%" />
</p>

<p align="center">
  <sub>Clean, fast Geist light UI (with optional dark mode) — real-time telemetry, A–F security posture, active stacks &amp; databases, connected AI agents, digest-bound MCP Approval Gate, and the instant <strong>Pause Agents</strong> kill-switch.</sub>
</p>

---

## Works With the AI Tools You Already Use

Carbon Panel exposes a spec-compliant **Streamable-HTTP MCP server at `/mcp`** with **104 operational tools** and **12 live server resources** — giving your coding agent scoped, audited, reversible control over the **entire Linux VPS**.

<div align="center">

<br />

<table>
  <tr>
    <td align="center" width="130">
      <a href="https://docs.anthropic.com/en/docs/claude-code">
        <img src="docs/assets/logos/claude.svg" width="38" height="38" alt="Claude Code" />
        <br /><sub><b>Claude Code</b></sub>
      </a>
    </td>
    <td align="center" width="130">
      <a href="https://cursor.com">
        <img src="docs/assets/logos/cursor.svg" width="38" height="38" alt="Cursor" />
        <br /><sub><b>Cursor</b></sub>
      </a>
    </td>
    <td align="center" width="130">
      <a href="https://code.visualstudio.com">
        <img src="docs/assets/logos/vscode.svg" width="38" height="38" alt="VS Code" />
        <br /><sub><b>VS Code</b></sub>
      </a>
    </td>
    <td align="center" width="130">
      <a href="https://github.com/features/copilot">
        <img src="docs/assets/logos/githubcopilot.svg" width="38" height="38" alt="GitHub Copilot" />
        <br /><sub><b>Copilot</b></sub>
      </a>
    </td>
    <td align="center" width="130">
      <a href="https://windsurf.com">
        <img src="docs/assets/logos/windsurf.svg" width="38" height="38" alt="Windsurf" />
        <br /><sub><b>Windsurf</b></sub>
      </a>
    </td>
    <td align="center" width="130">
      <a href="https://github.com/sst/opencode">
        <img src="docs/assets/logos/opencode.svg" width="38" height="38" alt="OpenCode" />
        <br /><sub><b>OpenCode</b></sub>
      </a>
    </td>
    <td align="center" width="130">
      <a href="https://github.com/cline/cline">
        <img src="docs/assets/logos/cline.svg" width="38" height="38" alt="Cline" />
        <br /><sub><b>Cline</b></sub>
      </a>
    </td>
    <td align="center" width="130">
      <a href="https://openai.com/codex">
        <img src="docs/assets/logos/openai.svg" width="38" height="38" alt="Codex / OpenAI" />
        <br /><sub><b>Codex</b></sub>
      </a>
    </td>
  </tr>
</table>

<p><sub>
  <img src="docs/assets/logos/mcp.svg" width="14" height="14" align="absmiddle" alt="MCP" />&nbsp; Powered by the open <a href="https://modelcontextprotocol.io">Model Context Protocol</a> &nbsp;·&nbsp;
  <img src="docs/assets/logos/googlegemini.svg" width="14" height="14" align="absmiddle" alt="Gemini" />&nbsp; Compatible with Antigravity &amp; any HTTP MCP client
</sub></p>

</div>

| What an agent can do in Carbon | Example MCP tools | Built-in safety layer |
| :--- | :--- | :--- |
| **Deploy & rollback apps** | `deploy_compose`, `git_deploy`, `stack_rollback`, `stack_env_set` | Scoped to `deploy` · write-only `.env` |
| **Operate 16 databases** | `db_create`, `db_user_grant`, `db_dump`, `db_restore`, `db_query` | Loopback-only · credentials off argv |
| **Configure domains & SSL** | `site_create`, `cert_issue`, `waf_toggle`, `dns_check` | Auto syntax check + rollback |
| **Debug live incidents** | `journal_query`, `container_logs`, `site_analytics`, `doctor_check` | Read-only scope · live resources |
| **Run privileged ops** | `run_command`, `firewall_apply`, `service_restart`, `ssh_harden` | **Digest-bound Approval Gate** + Undo |
| **Track long tasks & memory** | `job_status`, `job_logs`, `undo_restore`, `runbook_read`, `runbook_write` | Persistent runbook + async jobs |

> **Why it's different:** Legacy panels bolt an AI chat box onto the side. Carbon treats AI agents as **first-class operators** — authenticated via OAuth 2.1 + PKCE, restricted by scopes, gated by human approval for destructive calls, and instantly stoppable with one global kill-switch.

---

## The Carbon Model

In chemistry, **Carbon (`06 · C`)** is the foundation of complex systems because it forms **four strong covalent bonds**. Carbon Panel applies that same model to production Linux infrastructure:

<p align="center">
  <img src="docs/assets/carbon-model.svg" alt="The Carbon Element Architecture Model — 4 Covalent Bonds: AI Agents, Compute, Security, Data" width="100%" />
</p>

| Bond | Pillar | Key capabilities |
| :---: | :--- | :--- |
| **Bond 1** | **AI Agents (MCP)** | Streamable-HTTP `/mcp`, **104 tools**, **12 live resources**, OAuth 2.1 + PKCE + DCR, 1-command Magic Pairing, SSE Approval Gate (`Once` / `Allow 15m` / `Deny`), global `503` Pause-All kill-switch, active session tracker, undo snapshots, persistent server runbook, async background jobs. |
| **Bond 2** | **Compute & Apps** | Docker & Compose stack manager, write-only `.env` vault, **44 App Store v2 templates**, stack auto-detection, Git deploys with HMAC webhooks, deploy history, health probes & rollback, PTY web terminal, cron manager, `journald` viewer. |
| **Bond 3** | **Security & Edge** | **Native Nginx WAF**, **Fail2ban** (with login enforcement), `chattr` tamper protection, **A–F Security Audit score**, SSH hardening, iptables firewall editor with dry-run & SSH-lockout guard, built-in ACME SSL (HTTP-01 & DNS-01), Direct HTTPS or optional Cloudflare Tunnel. |
| **Bond 4** | **Data & Operations** | **16 loopback-bound database engines** + **5 Admin UIs** (Adminer, phpMyAdmin, pgAdmin, etc.), user/grant CRUD, password rotation, SQL dumps & restores, **rclone S3/R2 cloud backups** with AES-256 encryption, uptime monitors + public `/status` page, site log analytics, whole-host migration bundles, multi-server switcher. |

<div align="center">
  <p><sub>
    Built on &nbsp;
    <img src="docs/assets/logos/rust.svg" width="16" height="16" align="absmiddle" alt="Rust" /> <b>Rust / Axum</b> &nbsp;·&nbsp;
    <img src="docs/assets/logos/docker.svg" width="16" height="16" align="absmiddle" alt="Docker" /> <b>Docker</b> &nbsp;·&nbsp;
    <img src="docs/assets/logos/nginx.svg" width="16" height="16" align="absmiddle" alt="Nginx" /> <b>Nginx</b> &nbsp;·&nbsp;
    <img src="docs/assets/logos/postgresql.svg" width="16" height="16" align="absmiddle" alt="PostgreSQL" /> <b>16 DB Engines</b>
  </sub></p>
</div>

---

## How Agents Work Inside Carbon

Every privileged call passes through a deterministic, zero-trust pipeline — no raw root shells handed out by accident, no prompt-injection blast radius:

```mermaid
sequenceDiagram
    autonumber
    actor Dev as Developer
    participant Agent as AI Tool (Claude Code / Cursor / Antigravity)
    participant Auth as OAuth 2.1 / Magic Pair
    participant MCP as Carbon /mcp Gateway
    participant Gate as Approval Gate (SSE)
    participant Host as Linux VPS (Docker · Nginx · DB · systemd)

    Dev->>Auth: Pair in 10s or approve OAuth 2.1 + PKCE
    Auth-->>Agent: Scoped token (read · files · deploy · exec · admin)

    Agent->>MCP: tool_call("firewall_apply_rule", args)
    MCP->>MCP: Check Kill-Switch + Rate Limit + Scope + Audit Log

    alt Safe / Read-Only Call
        MCP->>Host: Execute hardened handler
        Host-->>Agent: Structured JSON result
    else Privileged / Destructive Call
        MCP->>Gate: Digest-bound pending approval (10m TTL, 1-time)
        Gate-->>Dev: Live SSE prompt — Approve Once / Allow 15m / Deny
        Dev->>Gate: Click "Approve Once"
        MCP->>Host: Capture Undo Snapshot → Execute exact call
        Host-->>Agent: Result + Undo Snapshot ID
    end
```

---

## How Carbon Compares

<p align="center">
  <img src="docs/assets/mcp-comparison.svg" alt="Capability comparison chart: Carbon Panel vs 1Panel, aaPanel Free, and Coolify" width="100%" />
</p>

| Capability | **Carbon Panel** | 1Panel | aaPanel | Coolify |
| :--- | :---: | :---: | :---: | :---: |
| **Native MCP Server** | **104 tools + 12 resources** | Limited | None | Community / limited |
| **OAuth 2.1 + PKCE & DCR** | **Built-in** | No | No | No |
| **1-Command Magic Pairing** | **Built-in** (`/mcp/setup.sh`) | No | No | No |
| **Digest-Bound Approval Gates** | **Default-on for privileged scopes** | No | No | No |
| **Global Agent Kill-Switch (`503`)** | **1-click in header** | No | No | No |
| **Undo Snapshots + Server Runbook** | **Built-in** | No | No | No |
| **Native Nginx WAF** | **Free** | Pro tier | Paid plugin | No |
| **Fail2ban + Tamper Protection** | **Free** | Partial | Paid plugin | No |
| **Security Audit Score (A–F)** | **Free** | Partial | Paid | No |
| **Database Engines** | **16 engines + 5 Admin UIs** | ~6 | ~8 | ~6 |
| **Encrypted S3/R2 Backups (`rclone`)** | **Free + AES-256** | Partial | Paid plugin | S3 |
| **Uptime Monitors + `/status`** | **Built-in** | External | Paid | Basic |
| **App Store Templates** | 44 curated | 187+ | 100+ | 360+ |
| **Zero-Config Nixpacks/Buildpacks** | Stack detect + Dockerfile | No | No | **Yes** |
| **Classic PHP/LAMP Shared Hosting** | No (container-first) | Partial | **Yes** | No |
| **Multi-User Human RBAC** | Single-operator + scoped agents | Pro tier | Partial | **Yes** |
| **License** | **MIT (100% free)** | GPL / Pro | Freemium | Apache 2.0 |

> Full, candid breakdown in [**docs/COMPETITIVE.md**](docs/COMPETITIVE.md) — including where competitors still lead.

---

## Connect Your AI Tools

### 1. OAuth 2.1 Auto-Discovery (Zero JSON)

MCP clients with OAuth 2.1 support only need your server URL — Carbon advertises `/.well-known/oauth-authorization-server` and `/.well-known/oauth-protected-resource` with PKCE `S256` and Dynamic Client Registration automatically:

```text
https://panel.yourdomain.com/mcp
```

### 2. 1-Command Magic Pairing (10 seconds)

Open **Agents & MCP → Pair in 10s** in the dashboard to generate a single-use 6-character code (5-minute TTL), then run:

```bash
curl -fsSL "https://panel.yourdomain.com/mcp/setup.sh?code=ABC-123" | sh
```

This exchanges the one-time code for a scoped bearer token and merges it into your MCP client config (saving a `.bak` backup first).

### 3. Manual Config

<details>
<summary><img src="docs/assets/logos/claude.svg" width="14" height="14" align="absmiddle" alt="Claude" />&nbsp; <b>Claude Code</b> (CLI)</summary>

```bash
claude mcp add --transport http carbon \
  https://panel.yourdomain.com/mcp \
  --header "Authorization: Bearer YOUR_SCOPED_TOKEN"
```

</details>

<details>
<summary><img src="docs/assets/logos/cursor.svg" width="14" height="14" align="absmiddle" alt="Cursor" />&nbsp; <b>Cursor</b> (<code>.cursor/mcp.json</code>)</summary>

```json
{
  "mcpServers": {
    "carbon": {
      "url": "https://panel.yourdomain.com/mcp",
      "headers": {
        "Authorization": "Bearer YOUR_SCOPED_TOKEN"
      }
    }
  }
}
```

</details>

<details>
<summary><img src="docs/assets/logos/vscode.svg" width="14" height="14" align="absmiddle" alt="VS Code" />&nbsp; <b>VS Code / GitHub Copilot</b> (<code>.vscode/mcp.json</code>)</summary>

```json
{
  "servers": {
    "carbon": {
      "type": "http",
      "url": "https://panel.yourdomain.com/mcp",
      "headers": {
        "Authorization": "Bearer YOUR_SCOPED_TOKEN"
      }
    }
  }
}
```

</details>

<details>
<summary><img src="docs/assets/logos/mcp.svg" width="14" height="14" align="absmiddle" alt="MCP" />&nbsp; <b>Windsurf, Cline, OpenCode, Codex &amp; Antigravity</b></summary>

Point any Streamable-HTTP MCP client at:

- **Endpoint:** `https://panel.yourdomain.com/mcp`
- **Auth:** `Authorization: Bearer YOUR_SCOPED_TOKEN` (or automatic OAuth 2.1)
- **Live Resources:** `mcp://carbon/overview`, `mcp://carbon/containers`, `mcp://carbon/databases`, `mcp://carbon/sites`, `mcp://carbon/security`, `mcp://carbon/runbook` (12 total).

</details>

---

## Quick Start

Deploy on any **Debian / Ubuntu** Linux VPS (`x86_64` or `arm64`):

```bash
curl -fsSL https://raw.githubusercontent.com/krishnakrsingh/carbon-panel/main/packaging/install.sh | sudo bash
```

First-run setup is **fail-closed**: Carbon binds locally during initial configuration so no scanner can claim your admin account. Finish setup via SSH tunnel or your one-time setup token, choose **Direct HTTPS** (default) or optional **Cloudflare Tunnel**, and connect your AI coding tool.

- **Self-contained native binary:** Rust + Axum backend with embedded React 19 UI — zero Node, Python, or sidecar proxy required on your server.
- **Hardened by default:** Argon2id passwords, TOTP 2FA with recovery codes, revocable server-side sessions, CSRF/Origin guards, CSP headers, IP/CIDR allowlist, and `0600` secret storage with secrets passed off argv.

---

## Documentation

| Document | What's inside |
| :--- | :--- |
| [**docs/README.md**](docs/README.md) | Documentation index and reading order |
| [**docs/API.md**](docs/API.md) | Full REST API & 104-tool MCP specification |
| [**docs/ARCHITECTURE.md**](docs/ARCHITECTURE.md) | System design, modules, security model & data flow |
| [**docs/DEPLOYMENT.md**](docs/DEPLOYMENT.md) | Production VPS setup, TLS, reverse proxy & upgrades |
| [**docs/COMPETITIVE.md**](docs/COMPETITIVE.md) | Detailed comparison vs 1Panel, aaPanel & Coolify |
| [**docs/DEVELOPMENT.md**](docs/DEVELOPMENT.md) | Local build, test & contribution guide |
| [**docs/FEATURE_TRACKER.md**](docs/FEATURE_TRACKER.md) | Live status of every feature & roadmap item |

---

## Contributing & Community

- **Issues & Feature Requests:** [GitHub Issues](https://github.com/krishnakrsingh/carbon-panel/issues)
- **Releases & Changelog:** [GitHub Releases](https://github.com/krishnakrsingh/carbon-panel/releases)
- **Source Code:** [krishnakrsingh/carbon-panel](https://github.com/krishnakrsingh/carbon-panel)

```bash
cd carbon-ui && npm ci && npm run build
cd ../carbon-server && cargo fmt --check && cargo clippy --locked --all-targets -- -D warnings && cargo test --locked
```

---

## License

Released under the [**MIT License**](LICENSE).

<div align="center">
  <br />
  <sub><b>06 · C · Carbon Panel</b> — Built with Rust, Axum, React 19, and the Model Context Protocol.</sub>
</div>
