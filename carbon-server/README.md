# carbon-server

Rust backend for Carbon — a guardrailed control plane for AI agents on a Linux server.

- Axum HTTP server + `rmcp` Streamable-HTTP MCP endpoint at `/mcp`
- Embedded React UI (`../carbon-ui/dist` via `rust-embed`)
- `redb` state store + `0600` JSON files for tokens/approvals
- Build/test: `cargo test --locked`, `cargo clippy --locked --all-targets -- -D warnings`

Architecture and module layout: [../docs/ARCHITECTURE.md](../docs/ARCHITECTURE.md).
Product, roadmap, security: [../docs/](../docs/).
