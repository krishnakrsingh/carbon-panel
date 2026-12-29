# Competitive Notes

Carbon Panel is deliberately a **single-operator, single-binary** control plane for a Linux VPS, rather than a multi-tenant cluster orchestrator.

## Differentiators

- **Single static binary** — Rust/Axum server with the React UI embedded via `rust-embed`; no runtime Node, Python, or external database server required for the panel itself.
- **Embedded ACID state store** — Pure-Rust `redb` (`state.redb`, `0600`) with best-effort JSON mirrors for rollback and migration tooling.
- **Built-in MCP server** — Streamable-HTTP `/mcp` with OAuth 2.1 (PKCE S256, Dynamic Client Registration), one-command pairing, scoped bearer tokens, approval gates for privileged tools, a global pause switch, undo snapshots, and async jobs.
- **Host-level security controls** — Nginx WAF, Fail2ban, firewall editors (`iptables`/`nftables`/`ufw`/`firewalld`) with dry-run and SSH lockout guard, `chattr` tamper protection, SSH hardening, TOTP 2FA with recovery codes.
- **Loopback-first setup** — No admin password set at install time means the panel binds to `127.0.0.1` and requires a one-time setup token from `journalctl`.
- **Write-only secrets** — `.env` files are stored `0600` and injected without exposing secret values back through the API.

## Trade-offs

- Requires root-level privileges to manage Docker, systemd, Nginx, and firewall rules; it is not intended for untrusted multi-tenant hosting.
- Debian/Ubuntu (`apt`) is the most thoroughly verified platform; `dnf`/`yum`/`apk` command builders live in `platform/distro.rs`.
