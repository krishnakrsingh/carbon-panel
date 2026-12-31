# Verification log

Honest, dated record of what has actually been run and what has not. Update this file with every release and every nightly run.

## 2026-12-31 - Phase 2 remainder + Phase 3/4 code-complete (local + WSL verification)

| Check | Result |
| --- | --- |
| Windows `cargo test --locked` | **245 passed**, 0 failed (main bin) + 2 helper-bin tests |
| Linux `cargo test --locked` (`rust:1-bookworm`) | **249 passed** + 2 helper tests |
| `cargo clippy --all-targets -- -D warnings` / `cargo fmt --check` | pass |
| UI `npm test` / `npm run build` | **41 tests passed (7 files)**, build green |
| Windows MCP smoke `python scripts/golden_path.py` | GOLDEN PATH OK (124 tools) |
| WSL full golden path `--local --pebble` (rebuilt final binary) | **VPS GOLDEN PATH OK (Pebble TLS)** incl. backup/restore/undo |
| Privileged helper smoke `scripts/priv_helper_smoke.sh` | **HELPER SMOKE OK** (traversal rejected; vhost install→curl 200→remove) |
| Workflow/issue YAML parse | all 9 YAML files parse |
| Setup script `bash -n` + client assertions | pass (Claude/Codex/OpenCode/Cursor/VSCode/Windsurf/Gemini) |

What landed in this batch (see `docs/ROADMAP.md` checkboxes):

- **Exec container sandbox** (`mcp/exec_sandbox.rs`, opt-in `CARBON_MCP_EXEC_SANDBOX=container`): locked-down `docker run` with `--cap-drop ALL`, `no-new-privileges`, pids/memory caps, workspace bind-mount, env-key forwarding, timeout `docker kill`; argv builder unit-tested.
- **Nginx config undo**: bounded 10-copy history before every vhost overwrite/removal, explicit undo snapshots, `UndoStep::RestoreNginxConfig` wired into `publish_app`; Caddy publishes record `RemoveCaddySite`.
- **Reverse-proxy coexistence** (`edge/proxy_coexist.rs`): `ss -ltnp` parser (Nginx/Caddy/Apache/other), managed Caddy adapter (`sites.d/*.caddy` + import + validate/reload), conflict guidance; launch treats Caddy TLS as Caddy-managed.
- **Privilege-separation foundation**: `src/bin/carbon-priv-helper.rs` (stdin content, slug-only names, 2 MiB cap, `nginx -t` gate + rollback), `platform/privileged.rs` broker, `packaging/carbon.sudoers`, `carbon-hardened.service`, `harden-privsep.sh`; Nginx write/remove/reload route via helper only when non-root (root path unchanged).
- **Phase 3**: `golden_path` MCP prompt (scope-gated), Codex TOML + OpenCode JSON pairing in `setup.sh`, `carbon pair` CLI guide; UI approval cards/notifications + nav declutter (subagent, 41 tests).
- **Phase 4 artifacts**: `release.yml` (dual-arch + checksums + cosign), golden-path/safety issue forms, `docs/launch/demo_60s.md` + `scripts/demo_wsl.sh`, `docs/launch/LAUNCH_POST.md`, `docs/launch/DESIGN_PARTNERS.md`; removed the duplicate release job from `build.yml`; updated issue-template config.

Still not verified / not code-complete: real public-VPS Let's Encrypt + 14-night gate (use `remote_golden_path.py` on a clean box); full privsep migration of WAF/cron/apt writes and switching the default unit; container/volume snapshot undo; true mobile push; first real tag run of `release.yml`; actual 60-second screen recording and 5 design partners.

## 2026-12-31 - Real ACME/TLS path proven in WSL with Pebble + provider-agnostic SSH runner

Environment: WSL2 Ubuntu 24.04.5, Docker 29.1.3, Nginx 1.24.0. Instead of a public VPS, the run uses **Pebble** (Let's Encrypt's own RFC-compliant ACME test CA) plus `pebble-challtestsrv` (answers DNS for the test name with `127.0.0.1`) on the host network, so Pebble's HTTP-01 validator reaches the host Nginx on port 80. This exercises the exact production ACME code path (account registration, newOrder, HTTP-01 token, challenge polling, finalize, cert download, Nginx SSL attach).

| Check | Command | Result |
| --- | --- | --- |
| Windows tests | `cargo test --locked` | 236 passed, 0 failed |
| Linux tests | `cargo test --locked` in `rust:1-bookworm` | 239 passed, 0 failed |
| Lint/format | `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` | pass |
| Full golden path + real HTTP-01 TLS | `python3 scripts/vps_golden_path.py --binary ... --local --pebble` | **VPS GOLDEN PATH OK (Pebble TLS)** |

The run passed every stage: `launch_app` -> deploy -> Postgres on `carbon-apps` -> Nginx site -> **ACME HTTP-01 cert issued and attached (`ssl_status=active`, no warnings)** -> HTTPS fetch with the Pebble-issued cert -> `openssl s_client` chain verification (`Verify return code: 0 (ok)`) -> backup -> mutate -> restore -> `undo_change` removing app/DB containers, volume, site, policy and pipeline.

### Real TLS bugs found by the Pebble run and fixed

1. **`launch_app` TLS always failed with "set an ACME account email first":** the zero-touch launch path never configured an ACME contact, while `issue_certificate` hard-errored on an empty email. Fix: `issue_certificate` now auto-provisions `admin@<primary-domain>` (persisted in `acme/account.json`, audited as `acme.account`) when no email is set; operators can still set a real contact in Settings/TLS. Unit test `default_account_email_derived_from_primary_domain`.
2. **HTTP-01 challenge files were unreadable by Nginx (403):** tokens were written into the site docroot under the panel data dir, which on a normal root install is `/root/server-data/...`; `/root` is mode `0700`, so Nginx workers (`www-data`) cannot traverse it. The same failure would have occurred on a real VPS. Fix: challenges now live in a dedicated world-traversable webroot (`/var/lib/carbon/acme-webroot`, override `CARBON_ACME_WEBROOT`); the writer `chmod`s the challenge tree `0755`/files `0644`; every rendered Nginx site (static **and** proxied) gets `location ^~ /.well-known/acme-challenge/ { root <webroot>; }` so it no longer depends on docroot traversal.

### Generic-VPS validation (no Hetzner dependency)

- New `scripts/remote_golden_path.py`: uploads a Linux binary + validators over SSH and runs the full public-mode golden path (real Let's Encrypt via `<ip>.sslip.io` or a supplied domain) on **any** Ubuntu 22.04/24.04 VPS. Supports key/agent auth or password via `sshpass` (`CARBON_VPS_PASSWORD`), prints a preflight report (OS, :80/:443 listeners, containers, Nginx sites), requires typed confirmation unless `--yes`, streams output, and fetches the remote server log on failure.
- New manual workflow `.github/workflows/golden-path-remote.yml` (`workflow_dispatch`, secrets `VPS_SSH_KEY` or `VPS_PASSWORD`) runs the same against an existing box. The Hetzner nightly remains only as the *disposable* provisioning option; the product and validator are provider-neutral.

### Still not verified

- Real public Let's Encrypt issuance against an internet-reachable VPS (HTTP-01 from outside), public DNS, and the 14-night gate. The ACME protocol path itself is now verified locally with Pebble; only public reachability/rate-limit behavior remains. Run `scripts/remote_golden_path.py` against a disposable public Ubuntu box to close this.

## 2026-12-31 - Golden path proven end-to-end on Ubuntu 24.04 (WSL2, local mode)

Environment: Windows 11 host running WSL2 `Ubuntu-24.04` (Ubuntu 24.04.5 LTS, systemd, root) with native `docker.io` 29.1.3 and `nginx` 1.24.0. No public IP/domain, so TLS/ACME was skipped (`--local`); everything else ran against the real Linux binary (`rust:1-bookworm` build, embedded UI), Docker daemon, and Nginx.

| Check | Command | Result |
| --- | --- | --- |
| Server tests on Linux | `cargo test --locked` in `rust:1-bookworm` container | 216 passed, 0 failed |
| Full VPS golden path (local mode) | `python3 scripts/vps_golden_path.py --binary ... --local` | **pass** |
| Installer syntax on Linux | `bash -n packaging/install.sh` | pass (after LF fix below) |
| Local binary smoke | `python scripts/golden_path.py` | pass |
| Windows checks | fmt, clippy `-D warnings`, `cargo test --locked`, build, UI tests/build | pass (213 tests, UI 7 tests) |

End-to-end steps that passed on Ubuntu 24.04 with real Docker and Nginx: fixture repo over HTTPS git -> `carbon init` + `serve` -> operator login + launchpad token -> MCP `launch_app` (clone, `docker build`, Postgres 16 container on `carbon-apps`, Nginx direct site, daily backup policy, composite undo snapshot) -> app fetched through Nginx with `Host` header -> DB resolves and accepts connections from `carbon-apps` -> seed row -> `create_backup` -> mutate -> `restore_db_backup` -> original row restored -> `undo_change` -> app container, DB container, DB volume, Nginx site, backup policy, and deploy pipeline all removed, site no longer serves the app.

### Real bugs found by the WSL run and fixed

1. **DB restore failed on a populated database:** `restore_db_backup` piped the dump straight into `psql`; `pg_dump` output has no `DROP` statements, so tables already existed (`ERROR: relation "golden_check" already exists`). Fix in `databases/engines_dump.rs`: for PostgreSQL, terminate sessions and drop/recreate the target database before loading (or reset the `public` schema when restoring into `postgres` itself). Verified by the backup -> mutate -> restore step.
2. **Default DB host port already in use:** WSL had a system PostgreSQL on 5432, so binding `127.0.0.1:5432` failed and the DB container was torn down. Fix: `launch_plan::choose_host_port` uses the default port when free, otherwise an OS-assigned loopback port, adds a warning, and reports the chosen `bound` address. Test added (`choose_host_port_falls_back_when_preferred_is_busy`).
3. **Installer had CRLF under Windows checkouts:** `bash -n packaging/install.sh` failed with `$'in\r'` syntax error. Blobs were already LF, but `core.autocrlf=true` checked them out CRLF. Fix: `.gitattributes` enforces `eol=lf` for `*.sh` and `*.py`.
4. **Nginx reload race in validator:** first request after publish could hit an old worker; validator now retries briefly in both local and HTTPS modes.

### Still not verified

- **No live public VPS run yet:** Let's Encrypt HTTP-01/TLS issuance, public DNS (`sslip.io`/custom domain), Hetzner provisioning, and the 14-consecutive-night gate remain unverified. `--local` deliberately asserts `ssl_status == "skipped"` and does not exercise ACME.
- `scripts/vps_golden_path.py` default (non-local) mode still requires a public IP/domain and port 80 reachable from the internet.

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

## 2026-12-31 - Phase 2 safety-moat hardening (local Windows verification)

Environment: Windows 11 host (cargo/rustc 1.100.x) + WSL2 Ubuntu 24.04.5 (Docker 29.1.3, Nginx 1.24.0), no public VPS.

| Check | Command | Result |
| --- | --- | --- |
| Format | `cargo fmt --check` | pass |
| Lint | `cargo clippy --locked --all-targets -- -D warnings` | pass |
| Unit/integration tests | `cargo test --locked` | 235 passed, 0 failed |
| Server build | `cargo build --locked` | pass |

### What was implemented and tested

- **Secrets at rest** (`core/secrets.rs`): XChaCha20-Poly1305 `enc:v1:` sealing, key from `CARBON_SECRET_KEY` or `<config-dir>/secret.key` (`0600`), legacy plaintext pass-through, startup `migrate_at_rest()`; serde sealing wired into panel config, GitHub/GitHub App/Cloudflare/tunnel/notification configs, and deploy pipeline env/webhook secrets at the storage boundary; 7 unit tests.
- **Tamper-evident audit** (`observability/activity.rs`): `seq`/`prev`/`hash` SHA-256 chain (`carbon-activity-v1`, genesis 64 zeros, legacy prefix allowed only before first chained entry, rotation continues chain), `GET /api/activity/export` and `GET /api/activity/verify`; 8 chain tests (valid, tampered detail, removed, reordered, unhashed-after-chain, corrupt, legacy prefix, empty genesis).
- **MCP security review** (all 124 tools, summarized in `docs/SECURITY.md`): fixed protected-path read bypasses, `patch_file` path/size caps, `chmod` special bits, recoverable capped `bulk_delete`, approval defaults for `deploy`/`files`, approval detail truncation marker + full-digest binding, `NO_LONG_GRANT`, approval gates for 26 previously unapproved mutators, full command/compose/env/build-command binding, `start_job`/cron deny-list + timeout/concurrency caps, `batch_exec` semaphore, exec env loader/PATH rejection, repo-URL SSRF + branch option injection validation, loopback-only tunnel origins, resources/prompts toolset gating, broadened container env redaction, fail-closed zip validation, Redis ACL credential validation, backup target allowlist, corrected default scopes.
- **Undo expansion** (`mcp/undo.rs`, `mcp/tools.rs`, `backups/local.rs`, `databases/engines_dump.rs`): `RemoveFile`, `RemoveDirIfEmpty`, `RenameBack`, `RestoreTrashItem`, `RestoreDatabaseBackup`, `ChmodBack`; file write/create/move/delete/bulk-delete/chmod undo wiring; `restore_db_backup` undo from pre-restore snapshot; `drop_database` mandatory pre-drop snapshot + undo; MySQL/MariaDB restore creates the target database first. `phase2_undo_steps_roundtrip` test covers serialization.
- **New validation tests:** repo URL SSRF hosts, git branch option/ref injection, tunnel origin loopback-only, Redis credential ACL injection, cron deny-list refusal, plus tokens default-approval and approval truncation/no-long-grant tests from earlier in the phase.

### WSL Ubuntu 24.04 re-run after Phase 2 changes

Rebuilt the Linux binary in `rust:1-bookworm` and re-ran on Ubuntu 24.04.5 WSL2 with real Docker 29.1.3 + Nginx 1.24.0:

| Check | Command | Result |
| --- | --- | --- |
| Linux tests | `cargo test --locked` in `rust:1-bookworm` | 238 passed, 0 failed |
| Full VPS golden path (local mode) | `python3 scripts/vps_golden_path.py --binary ... --local` | **VPS GOLDEN PATH OK (local mode)** |
| Windows checks | fmt, clippy `-D warnings`, `cargo test --locked`, build, UI tests/build, `python scripts/golden_path.py` | pass (235 tests, UI 7 tests, binary smoke OK) |

All launch -> Nginx fetch -> DB network -> backup -> mutate -> restore -> `undo_change` steps passed with the Phase 2 binary. The local runner serves its fixture repo on `https://127.0.0.1:<port>`; `CARBON_ALLOW_LOCAL_REPO_HOSTS=1` is set only by `--local` mode so the production SSRF allow/deny check stays strict by default (documented as test-only in `docs/OPERATIONS.md`).

### Still not verified after Phase 2 changes

- No live public VPS run; Let's Encrypt HTTP-01/TLS, Hetzner provisioning, and 14 consecutive green nightly runs remain blocked on `HCLOUD_TOKEN`.
- Privilege separation (service still root), exec container sandbox, container/nginx snapshot undo, and key rotation remain open.

### Pending / known risks for the first live run

- Let's Encrypt HTTP-01 requires the host's public IP to be reachable on port 80 and the domain to resolve to it; `sslip.io` may be rate-limited or blocked on some networks — pass `CERT_DOMAIN` for a controlled domain if so.
- `launch_app` build downloads `node:20-alpine` and base images; a slow registry can exceed the workflow's 50-minute timeout.
- `launchpad` preset currently exposes 23 tools (limit test asserts ≤ 25).
