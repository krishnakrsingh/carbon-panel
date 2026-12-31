# Carbon

[![M8ven Score](https://m8ven.ai/badge/mcp/krishnakrsingh-carbon-panel-dnzsqa?v=bc7913e990134d234a787603a56d0155)](https://m8ven.ai/mcp/krishnakrsingh-carbon-panel-dnzsqa?s=readme)

**A guardrailed control plane for AI agents on your Linux server.**

Coding agents (Claude Code, Codex, OpenCode, Cursor) can write an app in minutes and then wreck your server in seconds. Carbon gives an agent a real Ubuntu box through **one MCP endpoint** — scoped tokens, in-turn operator approvals, hard-blocked destructive commands, undo snapshots, and a full audit trail. The web UI is the operator console: watch, approve, roll back.

Single Rust binary. Embedded React UI. No database server, no runtime, no sidecar.

```
┌──────────────┐   MCP (Streamable HTTP)   ┌──────────────────────────┐
│  AI agent    │ ────────────────────────▶ │  Carbon (one binary)     │
└──────────────┘   scoped token + approval └───────────┬──────────────┘
                                                       │
        Operator console (web UI) ◀────────────────────┘
                                       Docker · Nginx · systemd · TLS · backups
```

## Why this exists

The server-panel market is crowded with excellent tools — Coolify, Dokploy, CasaOS, Cloudron, Portainer, HestiaCP. Carbon is **not** trying to out-feature them. Those tools are built for humans clicking buttons; none of them are built so an untrusted language model can safely operate production infrastructure.

Carbon's bet: the hard problem is not "put a dashboard on a VPS." It is **let an agent act on a real server while keeping the operator in control and every change reversible.**

## What makes it different

- **One MCP endpoint at `/mcp`** with OAuth 2.1 (PKCE + dynamic client registration) and one-command pairing for agent clients.
- **Scoped, hashed-at-rest bearer tokens** (`read`, `deploy`, `files`, `exec`, `admin`) and curated tool presets so an agent sees ~20 tools instead of 100+.
- **In-turn approval gates**: privileged calls block while the operator approves or denies in the UI; a one-time pass is bound to the exact tool + payload digest.
- **Hard command deny-list** for catastrophic operations (`rm -rf /`, `mkfs`, raw disk writes, fork bombs, power state changes) — refused before a shell is ever spawned, even for approved tokens.
- **Undo snapshots** recorded around mutating operations, with restore from the UI/API.
- **Real hosting primitives** so the agent has something to control: Docker containers/Compose stacks, Git deploy pipelines, loopback-bound databases, Nginx + Let's Encrypt sites, local/cloud backups, runtime monitors, PTY terminal, cron.
- **Single static binary** targeting Ubuntu 22.04/24.04 (`x86_64` and `arm64`), with a loopback-first first-run setup.

See [docs/PRODUCT.md](docs/PRODUCT.md) for the positioning and explicit non-goals.

## Quick start (Ubuntu 22.04/24.04)

```bash
curl -fsSL https://raw.githubusercontent.com/krishnakrsingh/carbon-panel/main/packaging/install.sh | sudo bash
```

Without an admin password, Carbon starts in **loopback-only setup mode**:

```bash
ssh -L 18080:127.0.0.1:18080 <user>@<server>        # forward the port
sudo journalctl -u carbon | grep 'setup token'      # read the one-time token
# open http://127.0.0.1:18080 and finish the wizard
```

Or initialize headless:

```bash
sudo carbon init --user admin --password 'a-12+-char-password' --bind 127.0.0.1:18080
sudo systemctl restart carbon
```

### Pair an agent

1. Open **Agents & MCP** in the panel.
2. Pick your client (Claude Code, Codex, OpenCode, Cursor, …) and generate a pairing code.
3. Run the one-line command it gives you — it mints a scoped token and merges the MCP config into your client.

Then ask your agent:

> *"Use Carbon to deploy this repo to `myapp.com` with Postgres, SSL and daily backups. Preview with `dry_run` first."*

## Safety model (what is actually enforced today)

| Control | Status |
| --- | --- |
| Argon2id admin auth, TOTP 2FA, revocable sessions, IP/CIDR allowlist | Enforced |
| Scoped MCP tokens (SHA-256 at rest, shown once, expiry, revoke) | Enforced |
| Per-token tool presets/toolsets (narrow-only connection overrides) | Enforced |
| In-turn approvals for `exec`/`admin` tools + 15-min tool grants | Enforced |
| Global pause kill-switch for all agent access | Enforced |
| Bounded shell exec (timeout, output cap, process-group kill, concurrency gate) | Enforced |
| Hard deny-list on catastrophic shell commands | Enforced |
| Path safety + protected-root guards on file operations | Enforced |
| Full audit trail of agent tool calls | Enforced |
| Undo snapshots for mutating operations | Partial — see roadmap |
| Privilege separation (panel currently runs as root) | **Roadmap — not yet** |
| `run_command` sandboxing beyond cwd validation | **Roadmap — not yet** |

Read [docs/SECURITY.md](docs/SECURITY.md) for the full threat model and the honest gap list.

## Status

Carbon is at **v3.0**, mid-repositioning. The codebase is stable, Unix-targeted, and tested (`cargo test` + `cargo clippy -D warnings` + frontend build in CI). The focused product work — validating the golden path on real VPS hosts, privilege separation, and real undo — is tracked in [docs/ROADMAP.md](docs/ROADMAP.md).

What we are **explicitly not** doing anymore: chasing feature parity with full hosting panels. See the non-goals in `docs/PRODUCT.md`.

## Docs

- [Product & positioning](docs/PRODUCT.md)
- [Status: goal, path, what's left](docs/STATUS.md)
- [Roadmap](docs/ROADMAP.md)
- [Architecture](docs/ARCHITECTURE.md)
- [Security model](docs/SECURITY.md)
- [Operations & configuration](docs/OPERATIONS.md)
- [Development](docs/DEVELOPMENT.md)
- [Verification log](docs/VERIFICATION.md)

## Development

Requires Rust (stable), Node 20+, Python 3 (for the golden-path script).

```bash
# server
cd carbon-server && cargo test && cargo clippy --all-targets -- -D warnings

# UI
cd carbon-ui && npm ci && npm test && npm run build

# end-to-end smoke of the running binary (no Docker needed)
python3 scripts/golden_path.py
```

## License

MIT — see [LICENSE](LICENSE).
