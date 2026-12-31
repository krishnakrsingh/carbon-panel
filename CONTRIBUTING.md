# Contributing to Carbon

Thanks for helping make AI-operated infrastructure safer.

## Scope first

Carbon is intentionally focused on **agent safety on a real Ubuntu VPS** — see [docs/PRODUCT.md](docs/PRODUCT.md) for explicit non-goals and [docs/ROADMAP.md](docs/ROADMAP.md) for current priorities. Open an issue before starting large changes so we stay aligned.

## Local checks

Before opening a pull request, run the checks for the areas you touched:

```bash
# Rust server + privileged helper
cd carbon-server
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked

# Web operator console
cd ../carbon-ui
npm ci
npm test
npm run build

# Smoke & security defaults (no Docker required)
cd ..
python3 scripts/golden_path.py
python3 scripts/security_sandbox_probe.py
```

For live Linux container-sandbox probes on an Ubuntu host with Docker:

```bash
python3 scripts/security_sandbox_probe.py --docker-probe
```

## Security vulnerabilities

Do **not** open a public issue or PR for security bugs. Follow [SECURITY.md](SECURITY.md) for private disclosure.

## Docs

If a PR changes behavior, defaults, or security boundaries, update the matching doc in `docs/` (see [docs/README.md](docs/README.md)) in the same PR.
