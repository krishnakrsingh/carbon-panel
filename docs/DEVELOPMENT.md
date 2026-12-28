# Development Guide

## Layout

- `carbon-server/` — Rust/Axum binary (`carbon`). `src/main.rs` holds the CLI (`serve`, `init`, `version`, `reset-password`, `mcp-token`) and route table; feature modules implement the handlers.
- `carbon-ui/` — React 19 + TypeScript SPA (Vite, Tailwind CSS v4). `dist/` is embedded into the binary with `rust-embed` at compile time, so the UI must be built **before** the Rust binary.
- `packaging/` — systemd unit and installer.
- `.github/workflows/build.yml` — CI (frontend build, fmt, clippy, RustSec audit, unit tests, installer syntax check, first-run smoke test, cross-arch static musl builds, tagged releases).

## Local setup

```bash
cd carbon-ui
npm ci
npm run build        # produces dist/ used by rust-embed

cd ../carbon-server
export CARBON_CONFIG_DIR="$PWD/.dev-config"
export CARBON_DATA_DIR="$PWD/.dev-data"
cargo build
cargo run -- init --user admin --password 'dev-password-123' --bind 127.0.0.1:18080
cargo run -- serve
```

Open `http://127.0.0.1:18080/`. For frontend hot reload, run `npm run dev` in `carbon-ui` (Vite proxies `/api` to `127.0.0.1:18080`) while `carbon serve` is running.

## Verification

Run all checks from the repository root (or from each subproject):

```bash
cargo fmt --manifest-path carbon-server/Cargo.toml --check
cargo clippy --manifest-path carbon-server/Cargo.toml --locked --all-targets -- -D warnings
cargo test --manifest-path carbon-server/Cargo.toml --locked
npm --prefix carbon-ui test
npm --prefix carbon-ui run build
bash -n packaging/install.sh
```

## Releasing

Create and push a `v*` tag (e.g. `v2.0.1`). CI builds static `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl` binaries named `carbon-linux-amd64` and `carbon-linux-arm64`, emits `<asset>.sha256` checksums, optionally signs with minisign when `MINISIGN_SECRET_KEY` is configured, and publishes a GitHub Release. The installer and in-panel self-updater expect that asset naming.

## Environment variables

| Variable | Purpose |
|---|---|
| `CARBON_CONFIG_DIR` | JSON state directory (default `/etc/carbon-panel`) |
| `CARBON_DATA_DIR` | Bulk data directory (default `$HOME/server-data`, legacy `/home/arduino/server-data`) |
| `CARBON_BIND` | Override listen address |
| `CARBON_COOKIE_SECURE` | Mark session cookie `Secure` behind TLS |
| `CARBON_ALLOW_INSECURE_DEFAULT_ADMIN` | Throwaway dev only; permits `admin/admin` |
