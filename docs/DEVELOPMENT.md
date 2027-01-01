# Development

## Prerequisites

- Rust stable (`cargo`, `clippy`, `rustfmt`)
- Node 24+ (or 22.22+) and npm (UI build is embedded into the binary at compile time)
- Python 3.10+ (golden-path script and CI gates)
- Linux for anything that touches real Docker/Nginx/systemd; unit tests and UI build work on any OS.

## Build and test

```bash
# server
cd carbon-server
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked

# UI (build before cargo build so rust-embed picks up dist/)
cd ../carbon-ui
npm ci
npm test
npm run build

# end-to-end binary smoke (from repo root)
python3 scripts/golden_path.py
```

CI (`.github/workflows/build.yml`) runs: UI build/tests, Rust fmt/clippy/tests, `rustsec/audit-check`, installer syntax (`install.sh`, `uninstall.sh`, `install_smoke.sh`), golden-path script, static musl builds for amd64/arm64, and an `installer-smoke` job that runs `scripts/install_smoke.sh` against the built Linux binary with a fake local release (init, upgrade backups, `set-public-url`). `.github/workflows/golden-path-pebble.yml` runs the real Docker + Nginx + Pebble ACME golden path on pull requests, daily, and on demand (no cloud secret). `.github/workflows/release.yml` builds/signs/publishes on `v*` tags and manual dispatch (not yet executed on a real tag).

The nightly real-VPS validation lives in `.github/workflows/nightly-vps.yml` (see `docs/OPERATIONS.md` and `docs/ROADMAP.md` Phase 1). It requires the `HCLOUD_TOKEN` secret; without it the workflow exits after a notice. `scripts/install_smoke.sh` can also be run manually on a Linux root host/container with a Linux `carbon` binary.

## Project layout

```
carbon-server/   Rust backend (Axum) — see docs/ARCHITECTURE.md
carbon-ui/       React 19 + Vite + Tailwind SPA (embedded into binary)
packaging/       install.sh and systemd unit
scripts/         golden_path.py end-to-end smoke
docs/            product, roadmap, architecture, security, ops, dev
```

## Change rules

1. **Keep the product narrow.** Work must serve the golden path or the safety model (see `docs/ROADMAP.md`). Do not add breadth features from the non-goals list.
2. **Domain logic first.** New capabilities go in a feature module handler; the UI and MCP call the same code path. Mutating actions are written to the activity log.
3. **Agent safety is part of the feature.** New MCP tools declare a scope, are included in the relevant toolsets, and use approval gates where destructive. Shell commands go through `core::exec::run_bounded` or `mcp::exec` (never raw `Command::new` in handlers).
4. **Errors are structured.** Server errors use `core::error::CarbonError`; UI errors go through `errMsg`.
5. **Truth in docs.** If a behavior is not tested on a real host, say so in the PR/release notes.

## Adding an MCP tool

1. Add the input struct in `features/mcp/tools_inputs.rs`.
2. Add the `#[tool]` handler in the appropriate tools file; use `guard!` (scope) and `approval_gate!` for destructive tools.
3. Add the tool name to `required_scope` in `tools_support.rs` and to the relevant sets in `toolsets.rs`.
4. Add unit tests for validation/business logic; update the activity audit.
