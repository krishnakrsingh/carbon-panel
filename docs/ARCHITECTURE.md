# Architecture

Carbon Panel uses a **single-process, embedded-UI architecture**: a compiled React SPA is bundled straight into the `carbon` server binary, eliminating reverse-proxy hop overhead, Node.js runtime memory on the host, and asset deployment drift.

## Component Layout

```text
carbon-panel/
├── carbon-ui/                  # Frontend (React 19 + TS + Vite + Tailwind v4)
│   ├── src/
│   │   ├── App.tsx             # Auth gate, 5-group sidebar, SSE hook, Ctrl+K palette
│   │   ├── components/UI.tsx   # Reusable Button, Badge, Panel, Modal, Drawer, Toasts
│   │   ├── lib/api.ts          # Typed fetch wrapper, formatters, PageId types
│   │   └── pages/
│   │       ├── Overview.tsx    # Recharts live telemetry, metric strip, top procs
│   │       ├── AppStore.tsx    # 18-app catalog, category filter, deploy drawer
│   │       ├── Containers.tsx  # Docker Pro: wizard, inspector drawer, stacks, images
│   │       ├── Databases.tsx   # Auto-detected DB engines + connection URI templates
│   │       ├── SystemPages.tsx # Processes, Journald, Firewall/Ports, Services, Packages
│   │       └── ToolsPages.tsx  # Files, Backups, Terminal, Cron, Deploys, Tunnels, HW
│   ├── public/                 # Logo, favicons, vendored xterm.js assets
│   └── dist/                   # Content-hashed production build embedded at compile time
├── carbon-server/              # Backend API + static asset server
│   └── src/
│       ├── main.rs             # CLI (serve/init/reset-password/version) & route table
│       ├── auth.rs             # Argon2id hashing, HMAC-SHA256 cookies, rate limiter
│       ├── ui.rs               # Embedded asset handler with Cache-Control headers
│       ├── telemetry.rs        # /proc + statvfs sampler + 2s SSE broadcast
│       ├── activity.rs         # Bounded JSONL audit trail (/etc/carbon-panel/activity.log)
│       ├── docker.rs           # Raw docker.sock client, stats, WS logs, Compose, catalog
│       ├── databases.rs        # Container-based DB discovery
│       ├── files.rs            # Sandboxed file ops, streaming upload, archives, chmod
│       ├── processes.rs        # ps parser + protected-daemon signal handler
│       ├── journal.rs          # journalctl JSON query + live WebSocket tail
│       ├── network.rs          # ss sockets, iptables rules, nmcli Wi-Fi, lsusb
│       ├── backups.rs          # tar.gz snapshot creation/download/delete
│       ├── packages.rs         # apt/dpkg queries + controlled power actions
│       ├── deploys.rs          # Git webhook pipelines with X-Hub-Signature-256
│       ├── tunnel.rs           # Cloudflare API integration via stdin-piped curl config
│       ├── services.rs         # Allowlisted systemctl control
│       ├── cron.rs             # Background interval job scheduler
│       └── terminal.rs         # Linux PTY (openpty + fork) over WebSocket
└── docs/                       # Documentation
```

## Real-Time Channels

- **Telemetry (`SSE`)**: `GET /api/telemetry/stream` emits a JSON snapshot every 2 seconds directly from `/proc/stat`, `/proc/meminfo`, `/proc/loadavg`, `/proc/net/dev`, thermal zones, and filesystem stats.
- **Container Logs (`WebSocket`)**: `GET /api/docker/containers/{id}/logs/ws` streams `docker logs -f --tail 120` with automatic stripping of Docker's 8-byte multiplexed headers.
- **System Logs (`WebSocket`)**: `GET /api/logs/journal/ws` streams `journalctl -f` filtered by optional unit.
- **Interactive Shell (`WebSocket`)**: `GET /api/terminal/ws` attaches a real Linux PTY (`xterm-256color`) with JSON resize frame support.

## Caching & Asset Delivery

Vite produces content-hashed filenames (`/assets/index-<hash>.js`, `/assets/index-<hash>.css`). `ui.rs` sets:
- `Cache-Control: no-store, must-revalidate` on `index.html`
- `Cache-Control: no-cache, must-revalidate` on static assets

This guarantees updates propagate immediately through Cloudflare CDN and browser caches.

## Security Boundaries

- Passwords hashed with **Argon2id** (random per-user salt).
- Session cookie `carbon_session` signed with **HMAC-SHA256** and verified in constant time; marked `HttpOnly`.
- Per-IP login rate limiting blocks brute-force attempts.
- Sensitive configs (`/etc/carbon-panel/*.json`) written with `0600` permissions.
- Cloudflare API tokens are passed via `curl --config -` over stdin so they never leak in `/proc/*/cmdline`.
- File manager validates absolute normalized paths and rejects `..` traversal and protected root directories on delete.
- Process manager blocks signals to PID ≤ 2 and core daemons (`systemd`, `carbon`, `dockerd`, `containerd`, `cloudflared`, `NetworkManager`, `sshd`).
- Webhook endpoint `/api/hooks/deploy/{id}` is public only with valid constant-time `X-Hub-Signature-256`.
