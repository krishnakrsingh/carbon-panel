<div align="center">

# Carbon Panel

An open-source, self-hosted Linux server control panel with a built-in MCP server for AI coding tools.

[![Release](https://img.shields.io/github/v/release/krishnakrsingh/carbon-panel?style=flat-square&label=release)](https://github.com/krishnakrsingh/carbon-panel/releases)
[![CI](https://img.shields.io/github/actions/workflow/status/krishnakrsingh/carbon-panel/build.yml?branch=main&style=flat-square&label=build)](https://github.com/krishnakrsingh/carbon-panel/actions)
[![License: MIT](https://img.shields.io/badge/license-MIT-6b7280?style=flat-square)](LICENSE)

[Quick Start](#quick-start) · [Features](#features) · [MCP Server](#mcp-server) · [Documentation](#documentation) · [Development](#development)

</div>

![Carbon Panel](docs/assets/dashboard.jpg)

Carbon Panel manages Docker stacks, databases, Nginx sites, SSL certificates, security controls, backups, and host monitoring through a web UI and a Streamable-HTTP [Model Context Protocol (MCP)](https://modelcontextprotocol.io) endpoint at `/mcp`. It is written in Rust (Axum) with an embedded React UI and compiles to a single static binary for `x86_64` and `arm64` Linux.

## Features

- **Containers & Apps** — Manage Docker containers and Compose stacks, write-only `.env` variables, 44 app templates, Git deployments with HMAC webhooks, stack auto-detection, health probes, deploy history, and rollback.
- **Databases** — Provision 16 database engines bound to loopback by default, optional web Admin UIs (5 supported), user and grant management, password rotation, dumps, and restores.
- **Websites & SSL** — Nginx virtual host management, automated Let's Encrypt certificates (HTTP-01 and DNS-01) with renewal, access log analytics, and optional Cloudflare Tunnel support alongside direct HTTPS.
- **Security** — Argon2id authentication, TOTP 2FA with recovery codes, revocable server-side sessions, IP/CIDR allowlist, native Nginx WAF, Fail2ban integration, `chattr` tamper protection, SSH hardening, security audit checks, and an iptables firewall editor with dry-run and SSH lockout guard.
- **Backups & Monitoring** — Local and `rclone` cloud backups (S3, R2, etc.) with optional AES-256 encryption, host migration export, uptime monitors with a public `/status` page, PTY web terminal, cron jobs, `journald` viewer, Telegram/webhook alerts, and multi-server switching.
- **MCP Server** — 104 tools and 12 live resources at `/mcp`, OAuth 2.1 with PKCE (`S256`) and Dynamic Client Registration, one-command pairing, scoped bearer tokens (`read`, `files`, `deploy`, `exec`, `admin`), per-token rate limiting, approval gates for privileged calls, global pause kill-switch, undo snapshots, async jobs, and a server runbook.

## Quick Start

### Requirements

- Debian or Ubuntu Linux (`x86_64` or `arm64`)
- Root or `sudo` access

### Install

```bash
curl -fsSL https://raw.githubusercontent.com/krishnakrsingh/carbon-panel/main/packaging/install.sh | sudo bash
```

The installer verifies the release binary's SHA-256 checksum (and optional `minisign` signature when `CARBON_MINISIGN_PUBKEY` is set), backs up any previous binary to `/usr/local/bin/carbon.bak`, and installs the `systemd` unit. If no GitHub release has been published yet, it automatically falls back to building from the matching source checkout (`CARBON_INSTALL_MODE=release` disables this). See [Deployment Guide](docs/DEPLOYMENT.md).

Without `CARBON_ADMIN_PASSWORD`, Carbon Panel starts in **loopback-only** first-run setup mode:

```bash
# 1. Forward port 18080 from your workstation
ssh -L 18080:127.0.0.1:18080 <user>@<server>

# 2. Read the one-time setup token on the server
sudo journalctl -u carbon | grep 'setup token'

# 3. Open http://127.0.0.1:18080/ to finish setup, then restart
sudo systemctl restart carbon
```

For headless initialization, pass a 12+ character admin password:

```bash
curl -fsSL https://raw.githubusercontent.com/krishnakrsingh/carbon-panel/main/packaging/install.sh \
  | sudo CARBON_ADMIN_PASSWORD='your-strong-password' bash
```

## MCP Server

Connect any Streamable-HTTP MCP client to `https://<your-panel>/mcp`.

<p>
  <a href="https://docs.anthropic.com/en/docs/claude-code"><img src="docs/assets/logos/claude.svg" width="22" height="22" align="absmiddle" alt="Claude Code" /></a>&nbsp;&nbsp;
  <a href="https://cursor.com"><img src="docs/assets/logos/cursor.svg" width="22" height="22" align="absmiddle" alt="Cursor" /></a>&nbsp;&nbsp;
  <a href="https://code.visualstudio.com"><img src="docs/assets/logos/vscode.svg" width="22" height="22" align="absmiddle" alt="VS Code" /></a>&nbsp;&nbsp;
  <a href="https://github.com/features/copilot"><img src="docs/assets/logos/githubcopilot.svg" width="22" height="22" align="absmiddle" alt="GitHub Copilot" /></a>&nbsp;&nbsp;
  <a href="https://windsurf.com"><img src="docs/assets/logos/windsurf.svg" width="22" height="22" align="absmiddle" alt="Windsurf" /></a>&nbsp;&nbsp;
  <a href="https://github.com/sst/opencode"><img src="docs/assets/logos/opencode.svg" width="22" height="22" align="absmiddle" alt="OpenCode" /></a>&nbsp;&nbsp;
  <a href="https://github.com/cline/cline"><img src="docs/assets/logos/cline.svg" width="22" height="22" align="absmiddle" alt="Cline" /></a>&nbsp;&nbsp;
  <a href="https://openai.com/codex"><img src="docs/assets/logos/openai.svg" width="22" height="22" align="absmiddle" alt="OpenAI Codex" /></a>&nbsp;&nbsp;
  <a href="https://modelcontextprotocol.io"><img src="docs/assets/logos/mcp.svg" width="22" height="22" align="absmiddle" alt="MCP" /></a>
</p>

### OAuth 2.1

Clients that support MCP OAuth auto-discover authorization endpoints from `/.well-known/oauth-authorization-server` and `/.well-known/oauth-protected-resource` (PKCE `S256` and Dynamic Client Registration). Provide your server URL:

```text
https://panel.example.com/mcp
```

### Pairing command

In the dashboard, open **Agents & MCP** to generate a single-use pairing code (5-minute TTL), then run:

```bash
curl -fsSL "https://panel.example.com/mcp/setup.sh?code=ABC-123" | sh
```

### Bearer token

<details>
<summary>Claude Code</summary>

```bash
claude mcp add --transport http carbon \
  https://panel.example.com/mcp \
  --header "Authorization: Bearer YOUR_TOKEN"
```

</details>

<details>
<summary>Cursor (<code>.cursor/mcp.json</code>)</summary>

```json
{
  "mcpServers": {
    "carbon": {
      "url": "https://panel.example.com/mcp",
      "headers": {
        "Authorization": "Bearer YOUR_TOKEN"
      }
    }
  }
}
```

</details>

<details>
<summary>VS Code (<code>.vscode/mcp.json</code>)</summary>

```json
{
  "servers": {
    "carbon": {
      "type": "http",
      "url": "https://panel.example.com/mcp",
      "headers": {
        "Authorization": "Bearer YOUR_TOKEN"
      }
    }
  }
}
```

</details>

See [docs/API.md](docs/API.md) for the full list of MCP tools, resources, scopes, and approval behavior.

## Documentation

- [Documentation Index](docs/README.md)
- [Deployment Guide](docs/DEPLOYMENT.md)
- [API & MCP Reference](docs/API.md)
- [Architecture](docs/ARCHITECTURE.md)
- [Development Guide](docs/DEVELOPMENT.md)
- [Feature Tracker](docs/FEATURE_TRACKER.md)
- [Competitive Notes](docs/COMPETITIVE.md)

## Development

```bash
# Build embedded UI
cd carbon-ui && npm ci && npm run build

# Check, lint, and test backend
cd ../carbon-server
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

## Contributing

Bug reports, feature requests, and pull requests are welcome via [GitHub Issues](https://github.com/krishnakrsingh/carbon-panel/issues).

## License

[MIT](LICENSE)
