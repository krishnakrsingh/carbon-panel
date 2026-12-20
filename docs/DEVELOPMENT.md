# Development Guide

## Prerequisites

- **Node.js 20+** and **npm** (for `carbon-ui/`)
- **Rust stable** toolchain (for `carbon-server/`)
- Optional for ARM64 builds: `rustup target add aarch64-unknown-linux-musl` (links with bundled `rust-lld`, no C cross-compiler required)

## Local Frontend Development

Run the API server on port `18080`, then start Vite with API proxy:

```bash
cd carbon-ui
npm install
npm run dev
```

Vite serves on `http://localhost:5173` and proxies `/api/*` to `http://127.0.0.1:18080`.

## Build Production Bundle

```bash
cd carbon-ui
npm run build
```

This runs `tsc -b` and outputs content-hashed static files into `carbon-ui/dist/`.

## Run Backend Tests & Build

```bash
cd carbon-server
cargo test
cargo build --release
```

## Cross-Compile Static Linux Binaries

```bash
cd carbon-server

# ARM64 (Raspberry Pi, Arduino UNO Q, Ampere/Graviton VPS)
CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld \
  cargo build --release --target aarch64-unknown-linux-musl

# AMD64 (standard x86_64 VPS)
CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld \
  cargo build --release --target x86_64-unknown-linux-musl
```

## Coding Guidelines

- Keep UI components typed, minimal, and consistent with the Geist light palette (`#fafafa` canvas, `#ffffff` cards, `1px #ebebeb` hairlines, `#171717` ink, `#0070f3` accent).
- Never commit secrets, API tokens, passwords, or `/etc/carbon-panel/*.json` files.
- Add unit tests for any new input validation, path handling, or security checks in `carbon-server/src/`.
