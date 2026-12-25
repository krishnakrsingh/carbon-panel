# Security Policy

## Supported Versions

Carbon Panel actively maintains and publishes security fixes for the latest `2.x` release line on `x86_64` and `aarch64` Linux.

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for suspected security vulnerabilities.

Instead, report privately via **GitHub Security Advisories** (`Security` tab → `Report a vulnerability`) or contact the maintainer directly through the repository profile. Include:
- Affected version and architecture (`x86_64` / `aarch64`)
- Steps to reproduce or proof-of-concept
- Expected vs. actual security impact

We aim to acknowledge reports within **72 hours** and ship fixes promptly after verification.

## Security Architecture & Defaults

- **Authentication:** Argon2id password hashing, HMAC-signed server-side sessions (`HttpOnly`, `SameSite`, `Secure` behind HTTPS), revocable `session_version`, TOTP 2FA with single-use hashed recovery codes, and rate-limited login/setup endpoints.
- **First-Run Setup:** Loopback-only (`127.0.0.1:18080`) with a one-time setup token logged to `journalctl`. Setup permanently locks (`409 Conflict`) once initialized.
- **Database Isolation:** All 16 database engines default to `127.0.0.1` loopback bindings.
- **Secrets Handling:** Write-only `0600` `.env` files injected via `--env-file`; secrets are redacted from container inspect responses and never passed on host process command lines.
- **Content Security Policy:** Strict `'self'` defaults including `img-src 'self' data: blob:` (all brand icons are bundled locally).
- **Release Verification:** `packaging/install.sh` verifies SHA-256 checksums and supports optional `minisign` signature verification when `CARBON_MINISIGN_PUBKEY` is configured.
- **MCP Server Safety:** Scoped bearer tokens (`read`, `files`, `deploy`, `exec`, `admin`), OAuth 2.1 with PKCE (`S256`), approval gates for privileged calls, global pause kill-switch, and undo snapshots.
