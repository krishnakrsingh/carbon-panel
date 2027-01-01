<div align="center">

<img src="carbon-ui/public/favicon.svg" alt="Carbon" width="84" height="84" />

# Carbon

**A guardrailed control plane for AI agents on your Linux server.**

*Single Rust binary · Embedded React UI · One MCP endpoint · Zero sidecars*

[![M8ven Score](https://m8ven.ai/badge/mcp/krishnakrsingh/carbon-panel)](https://m8ven.ai/mcp/krishnakrsingh/carbon-panel?s=readme)

[![Build](https://github.com/krishnakrsingh/carbon-panel/actions/workflows/build.yml/badge.svg)](https://github.com/krishnakrsingh/carbon-panel/actions/workflows/build.yml)
![Version](https://img.shields.io/badge/version-3.0.0-141416?style=flat-square)
![Platform](https://img.shields.io/badge/ubuntu-22.04%20%7C%2024.04-E95420?style=flat-square&logo=ubuntu&logoColor=white)
![Stack](https://img.shields.io/badge/rust-single%20binary-000000?style=flat-square&logo=rust&logoColor=white)
[![License: MIT](https://img.shields.io/badge/license-MIT-3b82f6?style=flat-square)](LICENSE)

[Quick Start](#quick-start) · [How It Works](#how-it-works) · [Safety Model](#safety-model) · [Development](#development) · [Docs](#documentation)

</div>

---

Coding agents (**Claude Code**, **Codex**, **OpenCode**, **Cursor**) can write an app in minutes — and wreck a VPS in seconds.

Carbon gives your agent a real Ubuntu server through **one MCP endpoint**, backed by scoped tokens, workspace-root confinement, in-turn operator approvals, hard-blocked destructive commands, undo snapshots, and a full audit trail. The embedded web UI is the operator console: **watch, approve, roll back.**

> **Why not just another hosting panel?**
> Coolify, Dokploy, CasaOS, Cloudron, Portainer, and HestiaCP are great for humans clicking buttons. Carbon isn't trying to out-feature them. It solves a different problem: **let an untrusted language model operate real infrastructure while keeping you in control and every change reversible.**

---

## How It Works

Every MCP call passes through four checks inside one Rust binary before touching the host:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/architecture-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/architecture-light.svg" />
  <img src="docs/assets/architecture-light.svg" alt="Carbon MCP request and guardrail architecture" width="100%" />
</picture>

### Golden Path (`launch_app`)

When an agent launches a repo, Carbon creates a single composite undo record alongside the deploy:

| Step | Action | Reverted by `undo_change` |
| --- | --- | --- |
| 1 | `detect_repo_url` — clone, detect stack and port | — |
| 2 | Ensure shared Docker bridge network (`carbon-apps`) | — |
| 3 | Start loopback-bound DB with engine volume path | Removes DB container & volume |
| 4 | Write `0600` `.env` with DB hostname, build & run app on `carbon-apps` | Removes app container & pipeline |
| 5 | Publish Nginx vhost + Let's Encrypt TLS | Removes Nginx site |
| 6 | Register daily DB backup policy (use `restore_db_backup` for data) | Removes backup policy |

### What Makes Carbon Different

| Capability | What you get |
| --- | --- |
| **One MCP endpoint (`/mcp`)** | Streamable HTTP with OAuth 2.1 (PKCE + dynamic client registration) and one-command client pairing. |
| **Scoped, least-privilege tokens** | SHA-256 hashed at rest (`read`, `deploy`, `files`, `exec`, `admin`), optional `workspace_root`, expiry, and minimal default exposure (`launchpad` ∪ `observer` = **34 unique tools** active; 124 total behind `CARBON_MCP_FULL_SURFACE=1`). |
| **In-turn approval gates** | Privileged calls block until you approve or deny in the UI. One-time passes are bound to the exact tool and payload digest. |
| **Hard command deny-list** | Catastrophic operations (`rm -rf /`, `mkfs`, raw disk writes, fork bombs, `mknod`, `/etc/{sudoers,passwd,shadow}` tampering, recursive system `chmod`/`chown`) are refused *before* a shell spawns. |
| **Undo & backup safety net** | Composite undo snapshots (containers, volumes, Nginx sites, backup policies, pipelines) plus DB dump/restore hooks before mutating state. |
| **Real hosting primitives** | Docker & Compose stacks on a shared `carbon-apps` network, Git deploy pipelines, loopback-bound databases, Nginx + Let's Encrypt TLS, backups, PTY terminal, monitors, and cron. |
| **Zero-bloat footprint** | One static binary for Ubuntu 22.04/24.04 (`x86_64` and `arm64`) with embedded React UI and `redb` storage — no external DB server, no runtime, no sidecar. |

---

## Quick Start

### 1. Install on Ubuntu 22.04 / 24.04

```bash
curl -fsSL https://raw.githubusercontent.com/krishnakrsingh/carbon-panel/main/packaging/install.sh | sudo bash
```

Without an admin password, Carbon boots in **loopback-only setup mode**:

```bash
ssh -L 18080:127.0.0.1:18080 <user>@<server>     # forward the panel port
sudo journalctl -u carbon | grep 'setup token'   # grab the one-time token
# open http://127.0.0.1:18080 to finish the setup wizard
```

Or initialize headless:

```bash
printf '%s' 'a-12+-char-password' | sudo carbon init --user admin --password-stdin --bind 127.0.0.1:18080
sudo systemctl restart carbon
```

If you reach the panel through a domain, reverse proxy or Cloudflare Tunnel, set its public origin so pairing commands work from other machines:

```bash
sudo carbon set-public-url --url https://panel.example.com   # or pass --public-url to init
sudo systemctl restart carbon
```

### 2. Pair Your Agent

1. Open **Agents & MCP** in the operator console.
2. Pick your client (**Claude Code**, **Codex**, **OpenCode**, **Cursor**, …) and generate a pairing code.
3. Run the one-line command it prints — it mints a scoped token and merges the MCP config into your client.

### 3. Deploy Something

> *"Use Carbon to deploy this repo to `myapp.com` with Postgres, SSL, and daily backups. Preview with `dry_run` first."*

---

## Safety Model

What is **actually enforced today** vs. what's still on the roadmap — no hand-waving:

| Control | Status |
| --- | --- |
| Argon2id admin auth, TOTP 2FA, revocable sessions, IP/CIDR allowlist | Enforced |
| Scoped MCP tokens (SHA-256 at rest, shown once, expiry, instant revoke) | Enforced |
| Per-token tool presets & narrow-only toolset overrides | Enforced |
| Per-token `workspace_root` confinement for `run_command`, `batch_exec`, `start_job`, and files-scope path tools | Enforced |
| In-turn approvals for `exec` / `admin` tools + 15-min scoped tool grants | Enforced |
| Global pause kill-switch for all agent access | Enforced |
| Bounded shell exec (timeout, output cap, process-group kill, concurrency gate) | Enforced |
| Hard deny-list on catastrophic shell commands (checked before spawn) | Enforced |
| Path safety + protected-root guards on file operations | Enforced |
| Full audit trail including denied & blocked agent attempts (`mcp.denied`) | Enforced |
| Undo snapshots & DB restore for mutating operations | Enforced (`Complete` / `Partial` / `Irreversible` fidelity badges; container spec & volume archive steps added) |
| Container exec sandbox (`--cap-drop ALL`, `--read-only`, `--network none`, `uid=65534`) | Enforced by default for `run_command` & `start_job` |
| Minimal default MCP surface (`CARBON_MCP_FULL_SURFACE=1` required for extended tools) | Enforced (34 unique tools active by default) |
| Privilege separation (`carbon-hardened.service` + `SO_PEERCRED` Unix-socket helper) | Opt-in via `harden-privsep.sh` (`docker` group root-equiv caveat remains) |

Read [docs/SECURITY.md](docs/SECURITY.md) for the full threat model and honest gap list.

---

## Status

Carbon is at **v3.0.0**, focused on proving the golden path end-to-end: an agent deploys a repo with its database, TLS, and backups, restores from backup, and rolls everything back cleanly.

- Golden path **passed on Ubuntu 24.04 (WSL2)** with real Docker + Nginx (clone → build → Postgres on `carbon-apps` → Nginx → seed → backup → mutate → restore → undo).
- Next gate: live public VPS run with real Let's Encrypt TLS and nightly verification via [nightly-vps.yml](.github/workflows/nightly-vps.yml).
- **Distribution status:** no GitHub release/tag has been published yet, so the default installer currently falls back to a source build on Ubuntu 22.04/24.04; `release.yml` is ready but not yet executed on a `v*` tag. The installer verifies SHA-256, keeps a `.bak` binary and config/state backups, restarts on upgrade, and detects existing proxies (see [docs/OPERATIONS.md](docs/OPERATIONS.md#upgrades-rollback-backups-uninstall)).
- See [docs/ROADMAP.md](docs/ROADMAP.md) for the single live checklist and [docs/VERIFICATION.md](docs/VERIFICATION.md) for dated evidence.

---

## Development

Requires **Rust (stable)**, **Node 24+** (or 22.22+), and **Python 3** (for the end-to-end smoke script).

```bash
# Server tests + strict lints
cd carbon-server && cargo test && cargo clippy --all-targets -- -D warnings

# UI tests + production build (embedded into the Rust binary)
cd carbon-ui && npm ci && npm test && npm run build

# End-to-end MCP smoke & adversarial sandbox probe
python3 scripts/golden_path.py
python3 scripts/security_sandbox_probe.py --docker-probe
```

---

## Documentation

Browse the full index in [docs/README.md](docs/README.md):

| Doc | What's inside |
| --- | --- |
| [Product & positioning](docs/PRODUCT.md) | Thesis, wedge, and explicit non-goals |
| [Roadmap](docs/ROADMAP.md) | Single live checklist from golden path to safety moat |
| [Architecture](docs/ARCHITECTURE.md) | Single-binary design, MCP transport, storage |
| [Security model](docs/SECURITY.md) | Threat model, enforced controls, and open gaps |
| [Operations](docs/OPERATIONS.md) | Install, config, upgrades, and backups |
| [Development](docs/DEVELOPMENT.md) | Local workflow, tests, and conventions |
| [Verification log](docs/VERIFICATION.md) | Dated evidence from smoke & VPS runs |
| [Scripts guide](scripts/README.md) | Smoke, VPS validation, audit, and probe scripts |
| [Contributing](CONTRIBUTING.md) | Checks, PR scope, and disclosure link |

---

<div align="center">

MIT License — see [LICENSE](LICENSE) · Security disclosures — see [SECURITY.md](SECURITY.md)

</div>
