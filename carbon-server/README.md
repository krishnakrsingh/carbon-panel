# carbon-server

The Rust backend for **Carbon Panel**: one Axum/Tokio binary that serves the REST API, SSE telemetry, WebSocket channels, the MCP endpoint, and the embedded React frontend.

```text
carbon-server/src/
├── main.rs            # Bootstrap only: CLI, state, tasks, router, graceful shutdown
├── app/               # cli, health, middleware, router, state (AppState), static_ui, tasks
├── core/              # error (CarbonError), exec (bounded + UTF-8 safe), log, time, validate
├── platform/          # distro, docker_client, paths
├── store/             # state_db (redb + JSON mirrors + Repository<T>)
└── features/          # Vertical slices (each owns its router())
    ├── backups/       # local, cloud_backup, migration
    ├── catalog/       # templates
    ├── containers/    # lifecycle, images, stacks, logs, networks, volumes, registries, log_rotation, validate
    ├── databases/     # engines, db_ops
    ├── deploys/       # pipelines, detect
    ├── edge/          # acme, certs, dns_check, profile, publish, tunnel
    ├── host/          # cron, files, hosts, network, packages, processes, services, terminal, updater, vpn
    ├── identity/      # auth, totp, sshkeys
    ├── mcp/           # mod, tools, rest, tokens, oauth, pair, policy, approvals, jobs, undo, runbook, exec
    ├── observability/ # activity, doctor, journal, metrics, monitors, notifications, search, telemetry
    ├── security/      # fail2ban, security_audit, ssh_hardening, tamper, waf
    └── sites/         # vhosts, site_analytics, wordpress
```

## Build and test

Build `carbon-ui` first (the embedded `dist/` directory is gitignored):

```bash
npm --prefix ../carbon-ui ci && npm --prefix ../carbon-ui run build
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

See [docs/DEVELOPMENT.md](../docs/DEVELOPMENT.md) and [docs/ARCHITECTURE.md](../docs/ARCHITECTURE.md).
