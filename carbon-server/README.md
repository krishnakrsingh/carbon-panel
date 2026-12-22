# carbon-server

The Rust backend for **Carbon Panel**: one Axum/Tokio binary that serves the REST API, SSE telemetry, WebSocket channels, the MCP endpoint and the embedded React frontend.

```text
carbon-server/
├── src/
│   ├── main.rs          # CLI (serve/init/reset-password/version) and route table
│   ├── auth.rs          # Argon2id hashing, HMAC cookies, rate limiter, TOTP
│   ├── ui.rs            # Embedded asset handler and cache headers
│   ├── telemetry.rs     # /proc + statvfs sampler, 2s SSE broadcast
│   ├── metrics.rs       # Historical metric sampler and history API
│   ├── activity.rs      # Bounded JSONL audit trail
│   ├── docker.rs        # Raw docker.sock client, stats, WS logs, Compose
│   ├── databases.rs     # Container-based database discovery
│   ├── sites.rs         # Nginx vhost lifecycle and rendering
│   ├── certs.rs         # Certificate store, PEM expiry parsing
│   ├── acme.rs          # ACME v2 client (HTTP-01 / DNS-01)
│   ├── tunnel.rs        # Cloudflare API via stdin-piped curl config
│   ├── deploys.rs       # Git webhook pipelines
│   ├── backups.rs       # tar.gz snapshots, policies, safe restore
│   ├── files.rs         # Sandboxed file ops, streaming upload, archives
│   ├── processes.rs     # ps parser, protected-daemon signal handler
│   ├── journal.rs       # journalctl query and live tail
│   ├── network.rs       # ss sockets, iptables, nmcli, lsusb
│   ├── packages.rs      # apt/dpkg queries, host settings, power
│   ├── services.rs      # Allowlisted systemctl control
│   ├── cron.rs          # Background interval scheduler
│   ├── terminal.rs      # PTY over WebSocket
│   ├── notifications.rs # Rules, inbox, Telegram/webhook delivery
│   ├── doctor.rs        # Self-check and health diagnosis
│   ├── sshkeys.rs       # authorized_keys manager
│   ├── totp.rs          # RFC 4226/6238 implementation
│   └── mcp/             # MCP server: tools, tokens, exec guard, REST
├── Cargo.toml
└── Cargo.lock
```

## Build and test

```bash
cargo test
cargo build --release

# Static musl builds (CI does both)
rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl
cargo build --release --target aarch64-unknown-linux-musl
```

The release profile is tuned for size: `opt-level = "z"`, LTO, one codegen unit, `panic = "abort"` and stripped symbols.

## Run

```bash
sudo carbon init --user admin --password "strong-password" --bind 0.0.0.0:18080
sudo carbon serve
```

## Configuration

Runtime state lives in `/etc/carbon-panel/` as `0600` JSON files (panel identity, Cloudflare credentials, MCP tokens, deploy and cron registries) with the audit trail in `activity.log`. MCP execution limits are configured through `CARBON_*` environment variables documented in the [root README](../README.md#3-configuration).

## Security model

- Argon2id password hashes with per-user salt.
- `carbon_session` cookie signed with HMAC-SHA256, verified in constant time, `HttpOnly`.
- Per-IP login rate limiting and optional IP allowlists.
- TOTP 2FA with single-use recovery codes.
- File manager rejects `..` traversal and protected root directories.
- Process manager refuses signals to PID ≤ 2 and core daemons.
- Secrets are passed over stdin, never in process arguments.
- MCP tokens are scoped, hashed at rest, rate-limited and audit-logged.

See [docs/ARCHITECTURE.md](../docs/ARCHITECTURE.md) for the full design and [docs/API.md](../docs/API.md) for every endpoint.
