# carbon-ui

React 19 + Vite + Tailwind operator console for Carbon, embedded into the server binary at compile time.

```bash
npm ci
npm test       # vitest
npm run build  # tsc -b && vite build -> dist/ (consumed by rust-embed)
npm run dev    # proxies /api, /mcp, /ws to a local carbon server
```

The **Agents & MCP** page is the primary surface (pairing, tokens, approvals, sessions, undo). Product context: [../docs/PRODUCT.md](../docs/PRODUCT.md).
