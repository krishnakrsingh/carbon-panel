# Verification log

Honest, dated record of what has actually been run and what has not. Update this file with every release and every nightly run.

## 2026-12-31 — v3.0.0 golden-path hardening (local verification)

**Not yet verified on a live VPS.** No cloud/Hetzner credentials were available in this session, so the real-host nightly runner was added but has not executed on real infrastructure. The first live run will be recorded below.

### What was run locally

Host: Windows 11, git 2.56.1, Node 26.14.0, cargo/rustc 1.100.1, Python 3.14.10. No Docker daemon, no bash/WSL.

| Check | Command | Result |
| --- | --- | --- |
| Format | `cargo fmt --check` | pass |
| Lint | `cargo clippy --locked --all-targets -- -D warnings` | pass |
| Unit/integration tests | `cargo test --locked` | 212 passed, 0 failed |
| Server build | `cargo build --locked` | pass |
| Binary golden path (no Docker) | `python scripts/golden_path.py` | pass — 124 tools registered, observer preset exposes 18, MCP initialize/list/call `whoami`, revoked token rejected |
| Fixture git repo over HTTPS | `git ls-remote` + `git clone` against `HttpsGitServer` (self-signed) | pass (exercised the exact repo-serving helper used by the VPS runner) |
| UI tests | `npm --prefix carbon-ui test` | 7 passed |
| UI build | `npm --prefix carbon-ui run build` | pass |
| Workflow YAML | parsed with PyYAML | pass |
| Shell syntax | `bash -n packaging/install.sh` | not run locally (no bash); covered by CI `installer syntax` step |

### Golden-path blockers found by code inspection and fixed

1. **App could not reach its database.** `launch_app` injected `DATABASE_URL=...@127.0.0.1:<port>/<db>`, which inside an app container is the app's own loopback. Fix: a shared user-defined Docker network `carbon-apps`; DB containers attach via `docker network connect`; Dockerfile targets run with `--network carbon-apps`; compose targets get a generated override placing the project `default` network on `carbon-apps`; the injected URL uses the DB container hostname (`carbon-db-<app>`).
2. **DB data volume mounted at the wrong path.** Always `/data`. Fix: engine-specific data dirs in `DbSpec` (`/var/lib/postgresql/data`, `/var/lib/mysql`, `/data`, `/data/db`).
3. **`undo_change` left the app and database running.** Fix: new `UndoStep::RemoveContainer` and `UndoStep::RemoveVolume` steps; launch undo removes the app container (`carbon-<pipeline_id>`), DB container, and DB named volume as well as site, policy, DNS/webhook/tunnel, and pipeline.
4. **No DB restore from a backup archive.** Fix: shared `restore_database_from_bytes`, `POST /api/backups/{name}/restore-db`, and MCP tool `restore_db_backup` (scope `deploy`, approval-gated, added to the `backups` toolset and `launchpad` preset; pre-restore snapshot still taken).
5. **Fresh hosts lacked runtime dependencies.** `packaging/install.sh` now installs `docker.io nginx git curl openssl ca-certificates` when missing and enables `docker`/`nginx`.

### Automated tests added

- `launch_plan`: `db_url_targets_container_name_and_engine_data_dir`, dry-run parity assertions (network, DB container/volume/host/data_dir/port, backup target/policy, steps, undo preview).
- Catalog: `exposed_templates_are_only_the_three_golden_path_stacks`.
- `exec`: `workspace_root_contains_cwd_and_blocks_escape`, `run_enforces_workspace_root`; expanded blocked/allowed deny-list cases; `tokens`: `workspace_root_validation`.
- Undo/backup/launch changes are covered by the existing crate test suite; new HTTP/MCP restore paths are exercised end-to-end by `scripts/vps_golden_path.py`.

### Real-VPS nightly runner (not yet executed)

- `.github/workflows/nightly-vps.yml` — nightly (`17 3 * * *`) and manual; provisions a disposable Ubuntu 24.04 Hetzner server when repo secret `HCLOUD_TOKEN` is set, builds the Linux binary with embedded UI, uploads it plus `scripts/vps_golden_path.py`, runs the full golden path, dumps the server log on failure, and destroys the server + SSH key. Skips cleanly without the secret.
- `scripts/vps_golden_path.py` — steps: install/start docker+nginx → fixture Node app served over HTTPS → `carbon init` + `serve` → login + `launchpad` token → MCP `launch_app` with Postgres + direct Nginx publish + real Let's Encrypt HTTP-01 on `<ip-dashed>.sslip.io` (or `--domain`) + daily backup policy → HTTPS fetch of the app → DB name resolution from `carbon-apps` → seed row → MCP `create_backup` → mutate row → MCP `restore_db_backup` → verify row restored → MCP `undo_change` → assert containers, volume, site, policy, and pipeline are gone.

### Pending / known risks for the first live run

- Let's Encrypt HTTP-01 requires the host's public IP to be reachable on port 80 and the domain to resolve to it; `sslip.io` may be rate-limited or blocked on some networks — pass `CERT_DOMAIN` for a controlled domain if so.
- `launch_app` build downloads `node:20-alpine` and base images; a slow registry can exceed the workflow's 50-minute timeout.
- `launchpad` preset currently exposes 23 tools (limit test asserts ≤ 25).
