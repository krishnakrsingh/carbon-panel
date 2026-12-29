# carbon-ui

The frontend for **Carbon Panel** — a React 19 + TypeScript SPA built with Vite and Tailwind CSS v4. The production build in `dist/` is gitignored and embedded into the `carbon` binary at compile time.

## Stack

| Concern | Choice |
|---|---|
| Framework | React 19 + TypeScript |
| Build | Vite (content-hashed assets under `dist/assets/`) |
| Styling | Tailwind CSS v4 |
| Icons | Lucide |
| Charts | Recharts |
| Terminal | Vendored xterm.js (`public/vendor/`) |
| Tests | Vitest |

## Scripts

```bash
npm ci
npm run dev      # Vite on :5173 (proxies /api+WS, /mcp, /livez, /healthz, /readyz, /status)
npm test         # Vitest unit tests
npm run build    # tsc -b && vite build -> dist/
npm run preview
```

## Structure

```text
src/
├── main.tsx               # Entry point
├── App.tsx                # Auth gate, grouped sidebar, History API routing, ErrorBoundary, Ctrl+K palette
├── app/
│   ├── ErrorBoundary.tsx  # Per-page crash isolation
│   ├── nav.ts             # Grouped navigation registry
│   ├── router.ts          # History API path <-> PageId mapping (+ router.test.ts)
│   └── useTelemetryStream.ts # SSE telemetry hook
├── shared/api/errors.ts   # Typed ApiError class
├── components/            # UI primitives, AuthScreen, CodeEditor, AppLogo
├── lib/api.ts             # Fetch wrapper (+ api.test.ts, utils.test.ts)
└── pages/                 # Lazy-loaded feature pages
```

- Vendored xterm assets in `public/vendor/` avoid a runtime CDN dependency.
- Direct URLs (`/sites`, `/containers`, `/deploys`, etc.) survive page reloads via the Rust SPA fallback.
