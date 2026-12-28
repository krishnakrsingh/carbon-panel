# carbon-ui

The frontend for **Carbon Panel** — a React 19 + TypeScript SPA built with Vite and Tailwind CSS v4. The production build in `dist/` is embedded into the `carbon` binary at compile time.

## Stack

| Concern | Choice |
|---|---|
| Framework | React 19 + TypeScript |
| Build | Vite (content-hashed assets) |
| Styling | Tailwind CSS v4 |
| Icons | Lucide |
| Charts | Recharts |
| Terminal | Vendored xterm.js (`public/vendor/`) |

## Scripts

```bash
npm install
npm run dev      # Vite on :5173, proxies /api to http://127.0.0.1:18080
npm run build    # tsc -b && vite build -> dist/
npm run preview
```

## Structure

```text
src/
├── main.tsx              # Entry point
├── App.tsx               # Auth gate, grouped sidebar, SSE hook, Ctrl+K palette
├── components/UI.tsx     # Button, Badge, Panel, Modal, Drawer, Toasts
├── lib/api.ts            # Typed fetch wrapper, formatters, PageId types
└── pages/
    ├── Overview.tsx      # Live telemetry charts, metric strip, top processes
    ├── AppStore.tsx      # Curated app catalogue and deploy drawer
    ├── Containers.tsx    # Containers, stacks, images, inspector
    ├── Databases.tsx     # Detected engines and connection URIs
    ├── Sites.tsx         # Site manager, TLS and certificates
    ├── Agents.tsx        # MCP tokens and client snippets
    ├── SystemPages.tsx   # Processes, logs, firewall, services, packages
    ├── FilesPage.tsx     # File manager, upload, trash, permissions
    ├── BackupsPage.tsx   # Snapshots, policies, cloud destinations, migration
    ├── TerminalPage.tsx  # PTY web terminal (xterm.js)
    ├── CronPage.tsx      # Cron jobs
    ├── ProjectsPage.tsx  # Git auto-deploy pipelines
    └── DomainsPage.tsx   # DNS checks, publishing, tunnels
```

## Design notes

- The UI is a single-operator tool: no tenant switchers, quotas or billing surfaces.
- `Ctrl+K` reaches every page; live data arrives over SSE and WebSockets from the backend.
- Vite emits content-hashed filenames; the server sends `no-store` for `index.html` and `no-cache` for assets so updates propagate immediately through CDNs and browsers.
- Vendored xterm assets avoid a runtime CDN dependency.

See the [root README](../README.md) for the product overview and [docs/ARCHITECTURE.md](../docs/ARCHITECTURE.md) for the frontend/backend boundary.
