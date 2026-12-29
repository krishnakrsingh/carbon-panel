# Development Guide

## Layout

- `carbon-server/` — Rust/Axum binary (`carbon`). `src/main.rs` is bootstrap-only; assembly lives in `src/app/`, shared kernel in `src/core/`, OS adapters in `src/platform/`, embedded `redb` store in `src/store/`, and vertical slices in `src/features/<x>/`.
- `carbon-ui/` — React 19 + TypeScript SPA (Vite, Tailwind CSS v4). `dist/` is gitignored and embedded into the binary via `rust-embed` at compile time, so build the UI **before** building Rust.
- `scripts/` — `route_inventory.py` (frozen `CONTRACT.md` + live `STRUCTURE.md`) and `check_boundaries.py` (architectural debt ratchet).
- `packaging/` — systemd unit and installer (`build_from_source` builds `carbon-ui` before `cargo build`).
- `.github/workflows/build.yml` — CI (frontend tests + build, contract & boundary gates, fmt, clippy, RustSec audit, unit tests, installer syntax check, first-run smoke test, cross-arch static musl builds, tagged releases).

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

Open `http://127.0.0.1:18080/`. For frontend hot reload, run `npm run dev` in `carbon-ui` (Vite proxies `/api` including WebSockets, `/mcp`, `/livez`, `/healthz`, `/readyz`, and `/status` to `127.0.0.1:18080`).

## Verification

Run all checks from the repository root:

```bash
cargo fmt --manifest-path carbon-server/Cargo.toml --check
cargo clippy --manifest-path carbon-server/Cargo.toml --locked --all-targets -- -D warnings
cargo test --manifest-path carbon-server/Cargo.toml --locked
npm --prefix carbon-ui test
npm --prefix carbon-ui run build
python3 scripts/route_inventory.py --check-contract
python3 scripts/check_boundaries.py
bash -n packaging/install.sh
```

## Releasing

Create and push a `v*` tag (e.g. `v2.0.1`). CI builds static `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl` binaries named `carbon-linux-amd64` and `carbon-linux-arm64`, emits `<asset>.sha256` checksums, optionally signs with minisign when `MINISIGN_SECRET_KEY` is configured, and publishes a GitHub Release.

## Environment variables

| Variable | Purpose |
|---|---|
| `CARBON_CONFIG_DIR` | State directory (`state.redb` + JSON mirrors; default `/etc/carbon-panel`) |
| `CARBON_DATA_DIR` | Bulk data directory (default `$HOME/server-data`, legacy `/home/arduino/server-data`) |
| `CARBON_BIND` | Override listen address |
| `CARBON_COOKIE_SECURE` | Mark session cookie `Secure` behind TLS |
| `CARBON_ALLOW_INSECURE_DEFAULT_ADMIN` | Throwaway dev only; permits `admin/admin` |
