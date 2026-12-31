# Status — goal, path, and what's left

_Last updated: 2026-12-31. This is the working snapshot; `docs/ROADMAP.md` is the checklist and `docs/VERIFICATION.md` is the dated evidence log._

## Goal

**Carbon Panel is the safe MCP control plane that lets a coding agent operate a real Ubuntu VPS** — deploy a repo with its database, TLS, and backups, then roll it back — without being able to wreck the host, with an operator who can see, approve, and undo everything.

The wedge is **agent safety on a real server**, not hosting-panel breadth. Coding agents (Claude Code, Codex, OpenCode, Cursor) can write an app in minutes and then destroy a VPS in seconds. Carbon's bet: the hard problem is letting an agent act on real infrastructure while keeping the operator in control and every change reversible.

**What we are not doing:** competing with Coolify/Dokploy/Portainer/CasaOS on feature breadth, WordPress/site builders, long-tail integrations, multi-tenant hosting, Kubernetes. See `docs/PRODUCT.md` non-goals.

## The path (validation beats features)

| Phase | Outcome | State | Rough progress |
| --- | --- | --- | --- |
| **0 — Reset** | Fresh focus, honest docs, real smoke test, no metric ratchets | **Done** | 100% |
| **1 — Prove the golden path** | Agent deploys repo + DB + TLS + backups + rollback on a fresh Ubuntu VPS, reliably, nightly | **Code-complete; only public-VPS run + 14 nights remain** | ~85% |
| **2 - Safety moat** | A compromised/hallucinating agent cannot trivially destroy the host; operator can undo it | **Core + hardening landed; privsep migration incremental** | ~80% |
| **3 — Agent UX** | Pairing and golden path feel effortless from any coding agent | **Mostly done (pairing, prompt, mobile approvals, nav)** | ~80% |
| **4 — Distribution** | Signed releases, real users, demo, launch | **Artifacts ready; real tag/users/video remain** | ~55% |

Overall: roughly **65% of roadmap items** are code-complete and locally/WSL-verified. The core wedge (MCP control plane + approvals + audit + launch/undo + TLS + coexistence) exists and the golden path is green in WSL with real ACME/Pebble. The remaining gates are real-world proof (public VPS, first release tag, design partners) and a few deep hardening items (full privsep migration, container/volume undo, mobile push).

## What is done (commits `c85cd03`, `84c437c`, plus local safety commit)

### Phase 0 — Reset
- Deleted old trackers/planning/ceremony docs and architecture-metric CI ratchets; wrote fresh `README.md`, `docs/{PRODUCT,ROADMAP,ARCHITECTURE,SECURITY,OPERATIONS,DEVELOPMENT,VERIFICATION,STATUS}.md`, root `SECURITY.md`, server/UI READMEs.
- Hard deny-list for catastrophic MCP `run_command` commands (checked before spawn, tested: 15 blocked cases, 12 allowed cases).
- Removed dead `TokenPolicy` + never-wired CIDR helper.
- Agent console first in UI nav; UI title + starter prompt aligned with the wedge.
- Version 3.0.0 everywhere.
- Repeatable binary end-to-end smoke `scripts/golden_path.py` in CI (124 tools registered, observer preset 18 tools, MCP handshake/tool call, token revoke → 401).

### Phase 1 — Golden-path blockers found by code inspection and fixed
1. **App could not reach its database:** `launch_app` injected `DATABASE_URL=...@127.0.0.1:<port>/<db>`, which inside an app container is the app itself. Fix: shared user-defined Docker network `carbon-apps`; DB containers attached; Dockerfile targets run with `--network carbon-apps`; compose targets get a generated override placing the project's `default` network on `carbon-apps`; injected URL uses the DB container hostname (`carbon-db-<app>`).
2. **DB volume mounted at wrong path:** always `/data`. Fix: `DbSpec.data_dir` per engine — Postgres `/var/lib/postgresql/data`, MariaDB/MySQL `/var/lib/mysql`, Redis `/data`, MongoDB `/data/db`.
3. **`undo_change` left infrastructure running:** added `UndoStep::RemoveContainer` and `UndoStep::RemoveVolume`. Launch undo (reverse replay) now removes the app container (`carbon-<pipeline_id>`), DB container, DB named volume, nginx site, backup policy, DNS/webhook/tunnel entries, and pipeline record.
4. **No way to restore a DB backup:** refactored a shared `restore_database_from_bytes`, added `POST /api/backups/{name}/restore-db`, and MCP tool `restore_db_backup` (scope `deploy`, approval-gated, added to `backups` toolset and `launchpad` preset; still snapshots the current DB first).
5. **Fresh hosts lacked runtime deps:** `packaging/install.sh` now installs `docker.io nginx git curl openssl ca-certificates` when missing and enables `docker`/`nginx`.

### Phase 1 — Real-VPS nightly runner (written, not yet executed)
- `scripts/vps_golden_path.py`: on a disposable Ubuntu host as root, installs/ensures deps, serves a fixture Node app from a bare git repo over HTTPS (self-signed), runs `carbon init` + `serve`, logs in, mints a `launchpad` token, and via MCP runs:
  `launch_app` (clone → build → Postgres on `carbon-apps` → Nginx direct publish → real Let's Encrypt HTTP-01 on `<ip-dashed>.sslip.io` or `--domain` → daily DB backup policy → composite undo) → verify HTTPS response → verify DB resolves and accepts connections from `carbon-apps` → seed a row → `create_backup` → mutate row → `restore_db_backup` → verify original row → `undo_change` → assert app/DB containers, DB volume, site, backup policy, and deploy pipeline are gone.
- `.github/workflows/nightly-vps.yml`: nightly (`17 3 * * *`) + manual. When repo secret `HCLOUD_TOKEN` is set, provisions a disposable Hetzner Ubuntu 24.04 server, builds the Linux binary with embedded UI, uploads binary + scripts, runs the validator, dumps the server log on failure, and always destroys server + SSH key. Skips cleanly without the secret. Optional vars: `HCLOUD_SERVER_TYPE` (default `cx22`), `HCLOUD_LOCATION` (default `fsn1`), `CERT_DOMAIN`.
- `scripts/golden_path.py` extended with a reusable `McpClient` and structured tool-payload parsing, shared by the VPS runner.

### Phase 1 - template surface + dry-run parity (local)
- `GET /api/docker/templates` / `list_templates` now exposes only the three golden-path stacks (`node-postgres`, `static-nginx`, `dockerfile-app`), all loopback-bound; the historical catalog remains internal for DB admin-UI lookups. Test asserts exact IDs and loopback binding.
- `launch_app` dry-run (`mcp/launch_plan.rs`) now mirrors `execute_launch`: reports `status: dry_run`, final `url`, shared `network` (`carbon-apps`), DB `container`/`volume`/`data_dir`/`host`/`container_port`/`bound`, `backup_policy_name`, `backup_target` (`db:<container_id>:<db>: ...`), ordered steps naming the shared network, DB volume mount and app-network join, and an `undo_preview.steps` list. Test asserts parity fields.

### Phase 2 - safety moat started (local)
- **Per-token workspace root:** tokens accept optional `workspace_root` (CLI `carbon mcp-token create --workspace-root /abs/path`, API `POST /api/mcp/tokens`, Agents UI **New Token** modal field). Must be an existing absolute dir without `..`. `run_command`, `batch_exec`, and `start_job` reject any working directory (after symlink-canonicalization) outside the root; enforced in `exec::run` before spawn and in `start_job` before the job starts. Tests cover containment, escape denial, and validation.
- **Extended hard deny-list** (`mcp/exec.rs::blocked_reason`): recursive `chmod`/`chown` targeting root or top-level system dirs (`-R`/`-r`/`--recursive`), setuid/setgid modes on absolute paths, writes to `/etc/sudoers*`, `/etc/ld.so.preload`, `/etc/passwd`, `/etc/shadow` (redirect, `tee`, `cp`/`mv`/`sed -i` etc., ignoring `2>/dev/null`), `mknod`, mass-kill variants (`kill -TERM/-HUP 1`, `pkill -1`), with expanded blocked/allowed test cases.
- **Denied/failed attempts logged:** `call_tool` records activity `mcp.denied` (status `err`) when a tool is outside the token's active toolset/preset or the token lacks the required scope; approval blocks (denied/timeout/expired/pass failure) record `mcp.denied`; `run_command` refusals by deny-list/workspace root record `mcp.denied`; operator approval decisions record `mcp.approval.approved` / `mcp.approval.denied`.

### Phase 2 - safety moat implementation (uncommitted working tree at time of writing)

- **Secrets at rest:** new `core/secrets.rs` (XChaCha20-Poly1305, `enc:v1:` format, `CARBON_SECRET_KEY`/`secret.key` 0600, legacy pass-through, startup `migrate_at_rest()`); serde sealing on panel config, GitHub/GitHub App/Cloudflare/tunnel credentials, notifications, and deploy pipeline env vars/webhook secrets at the `load_pipelines`/`save_pipelines` boundary; 7 unit tests. Operational note: carry `secret.key` (or `CARBON_SECRET_KEY`) with state backups.
- **Tamper-evident audit log:** `ActivityEvent` gains `seq`/`prev`/`hash` (SHA-256 chain, genesis 64 zeros, rotation continues via `activity.log.1`); `GET /api/activity/export` and `GET /api/activity/verify`; legacy unhashed prefixes accepted only before the first chained entry; 8 chain tests.
- **MCP tool security review + fixes (all 124 tools):** see `docs/SECURITY.md`. Highlights: read-side protected-path deny-list across file tools; `patch_file` guarded/2 MiB cap; `chmod` special-bit rejection; recoverable 100-cap `bulk_delete`; `require_approval` defaults on for `exec`/`admin`/`deploy`/`files`; approval detail truncation marker with full-digest binding and `NO_LONG_GRANT` for high-impact tools; approval gates on previously unapproved mutators; full command/compose/env/build-command binding; `start_job`/cron deny-list + `start_job` 30-min timeout/max-4; `batch_exec` semaphore; exec env loader/PATH rejection; repo-URL SSRF + branch argument-injection validation (detect/pipeline/launch); tunnel origins restricted to loopback; resources/prompts toolset gating; broadened container env redaction; fail-closed zip validation; Redis ACL credential validation; backup target allowlist; corrected default scopes (`publish_app`/`rollback_deploy`→`deploy`, `set_exposure_mode`/`tunnel_bootstrap`→`admin`).
- **Undo expansion:** new `UndoStep` variants `RemoveFile`, `RemoveDirIfEmpty`, `RenameBack`, `RestoreTrashItem`, `RestoreDatabaseBackup`, `ChmodBack`; `write_file`, `make_directory`, `move_path`, `delete_path`, `bulk_delete`, `chmod_path` record undo entries; `restore_db_backup` records the pre-restore snapshot; `drop_database` requires a pre-drop snapshot and records `RestoreDatabaseBackup`; MySQL/MariaDB restore now creates the target database first (enables undo of dropped DBs).
- **Not done in Phase 2:** privilege separation (service still root), container/namespace exec sandbox, container/nginx snapshot undo, key rotation ceremony, off-box audit anchor.

### Verified locally (not on a public VPS)
- `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` (**245 passed on Windows + 2 helper tests; 249 + 2 on Linux**), `cargo build --locked` (both `carbon` and `carbon-priv-helper`).
- UI: **41 vitest tests across 7 files pass**, production build green.
- **Latest WSL run (final binary):** `vps_golden_path.py --local --pebble` → VPS GOLDEN PATH OK (real HTTP-01 TLS + chain verify + backup/restore + undo); `priv_helper_smoke.sh` → HELPER SMOKE OK.
- **WSL Ubuntu 24.04 golden path re-run green after Phase 2** (`scripts/vps_golden_path.py --local`): launch -> Nginx -> DB network -> backup -> mutate -> restore -> `undo_change`; local fixture repo on loopback is enabled only in `--local` mode via `CARBON_ALLOW_LOCAL_REPO_HOSTS=1` so production SSRF checks stay strict. `python scripts/golden_path.py` and UI 7 tests/build green.
- **Real ACME/TLS path proven locally with Pebble** (`--local --pebble`): full HTTP-01 issuance + Nginx SSL attach + chain verification green in WSL, no public VPS. The run caught and fixed two real TLS bugs: launch_app never set an ACME contact (now auto-provisions `admin@<domain>`), and challenge tokens under the root-only data dir gave Nginx 403 (now served from a dedicated `/var/lib/carbon/acme-webroot` on every site). Windows 236 / Linux 239 tests pass.
- **Provider-neutral VPS validation:** `scripts/remote_golden_path.py` runs the public-mode golden path over SSH against any Ubuntu VPS (key or password), plus manual workflow `golden-path-remote.yml`; Hetzner is now just the optional disposable-nightly provider, not a dependency.
- `python scripts/golden_path.py` green; UI 7 tests + build green; workflow YAML parses.
- **Full golden path passed on Ubuntu 24.04 in WSL2 with real Docker + Nginx in `--local` mode** (HTTP-only, TLS/ACME skipped): fixture HTTPS git -> `launch_app` (clone, build, Postgres on `carbon-apps`, Nginx site, daily backup policy, composite undo) -> Nginx fetch -> DB connectivity from `carbon-apps` -> seed -> `create_backup` -> mutate -> `restore_db_backup` -> original row restored -> `undo_change` removed containers, volume, site, policy, and pipeline. `bash -n packaging/install.sh` passes on Linux.
- **Bugs this surfaced and fixed:** PostgreSQL restore now drops/recreates the target database first (previously failed with `relation already exists` on populated DBs); DB host port binding falls back to a free loopback port when the default (e.g. 5432) is busy; `.gitattributes` enforces LF for `*.sh`/`*.py` because Windows CRLF broke `bash -n packaging/install.sh`; validator retries briefly after Nginx reload.
- **Not yet verified:** real public VPS run, Let's Encrypt HTTP-01/TLS issuance, Hetzner provisioning, and 14 consecutive green nights. No Docker-less caveats remain for the golden path itself.

## What's left

### Phase 1 — the only thing that matters right now

- [ ] **Run on a live VPS — immediate gate.** Needs repo secret `HCLOUD_TOKEN` (or run `scripts/vps_golden_path.py` once on a disposable Ubuntu box). Everything below in Phase 1 is blocked on the first run.
- [ ] **Fix whatever the live run exposes** (build/registry timing, sslip.io/ACME rate limits, permissions, health-check timing, pipeline status semantics, etc.).
- [ ] **14 consecutive green nights** on the nightly workflow. No feature work before that holds.
- [ ] **Real Let's Encrypt TLS, backup → mutate → restore, and rollback proven on a real domain/host** (not just written in the script).
- [x] **Restrict templates to the 3 golden-path stacks:** Node/Next.js + Postgres, static site/SPA behind Nginx + TLS, generic Dockerfile. Everything else "supported if it works".
- [x] **`launch_app` dry-run output mostly matches what actually executes** (same ordered steps, network/volume/URL changes, side effects; warnings list still only produced at execute time).
- [ ] **60-second demo video** from a real VPS with zero manual steps outside install + pairing.
- [ ] Record each release in `docs/VERIFICATION.md` with date, host details, and command output summary.

**Exit criteria:** live demo from a fresh VPS; an agent deploys repo + DB + TLS + backups, restores, and rolls back with only install + pairing done by a human.

### Phase 2 — safety moat (the real differentiator, barely started)

This is what makes Carbon hard to copy and safe to hand a real server.

- [ ] **Privilege separation:** unprivileged `carbon` service user + narrow privileged helper (or systemd-run/polkit-style helper) for Docker/systemd/nginx/apt actions. Remove `User=root` from the default unit where feasible.
- [ ] **Exec sandboxing:** per-token workspace root enforced on `run_command`/`batch_exec`/`start_job` (done); extended deny-list + tests (done); optional container/namespace sandbox mode (`CARBON_MCP_EXEC_SANDBOX=container`) still open.
- [ ] **Real undo:** snapshot container definitions + named volumes + DB dump + nginx config before mutating deploy/DB/site operations; restore verified by automated test (beyond today's structural undo).
- [ ] **Secrets at rest:** encrypt stored deploy/DB/Cloudflare/OAuth credentials with a key derived from operator passphrase or key file; document rotation.
- [ ] **Approval hardening:** approvals bound to token + tool + payload digest + expiry (done); denied/failed attempts logged (done); exportable audit trail still open.
- [ ] **Full security review:** checklist across all 124 MCP tools — shell interpolation, path handling, SSRF in outbound fetch tools, token scoping edge cases; publish results in `docs/SECURITY.md`.
- [ ] **Rate limits and body-size caps** verified on all public routes.

**Exit criteria:** external/self-audit with no unresolved high/critical issues; undo/restore test green in nightly.

**Moat model (target end state):** three concentric controls — *prevent* (scopes, presets, privilege separation, deny-list, sandboxed exec), *pause* (in-turn operator approval bound to exact payload, global kill switch, audit), *recover* (forensic snapshots of containers/volumes/DB/nginx, restore proven in CI). No competing panel builds its API around an untrusted agent; that is the defensible position.

### Phase 3 — agent UX

- [ ] **`carbon pair` one-liner tested against Claude Code, Codex, OpenCode, and Cursor** (mint scoped token, merge MCP config, verify connection).
- [ ] **`launchpad` preset polish** (currently 23 tools, limit ≤25): clear descriptions, consistent error messages, every golden-path step covered.
- [ ] **`dry_run` on every mutating tool where meaningful.**
- [ ] **Golden-path runbook injected as an MCP prompt/resource** with the exact recipe.
- [ ] **Mobile-usable approval UI** (push/notification when approval is pending).
- [ ] **Hide/remove frozen features from navigation** so the product reads as one coherent thing.

**Exit criteria:** a developer with no Carbon knowledge pairs an agent and ships the demo in under 10 minutes.

### Phase 4 — distribution (ongoing)

- [ ] **Signed GitHub release binaries (x86_64 + arm64)** with checksums; installer fetches releases without source fallback by default.
- [ ] **Design partner program:** onboard 5 real users, publish anonymized learnings.
- [ ] **Demo video + launch post** ("give your agent a server").
- [ ] **Public issue templates** scoped to the golden path and safety.

## Decisions made (carry these forward)

- **Wedge:** safe sandbox/control plane for coding agents on a real VPS. MCP + approvals/undo/guardrails is the product; the UI is the operator/audit console.
- **Validation beats features:** no feature work until 14 consecutive green nightly runs on the golden path.
- **Golden path** = `launch_app` (repo + Postgres + domain/SSL + daily backups) → backup → restore → `undo_change` rollback on real Ubuntu 22.04/24.04.
- **Primary stacks:** Node/Next + Postgres, static/SPA + Nginx/TLS, generic Dockerfile.
- **DB networking:** apps and DBs join `carbon-apps`; app env uses DB container hostname; host tooling still uses loopback-binding port.
- **DB backup restore is explicit** via `create_backup` (`db:<container_id>:<db_name>`) + `restore_db_backup`; launch undo removes infrastructure but does not snapshot DB contents (real data undo is Phase 2).
- **Frozen features get no new work** and are not part of the pitch.
- **Do not push without asking.**

## Immediate next steps

1. Add **`HCLOUD_TOKEN`** repo secret (and optionally `CERT_DOMAIN`) and trigger `.github/workflows/nightly-vps.yml` manually; alternatively run `scripts/vps_golden_path.py` once on any disposable Ubuntu 24.04 box.
2. Fix whatever the first live run exposes; log it in `docs/VERIFICATION.md` and `docs/STATUS.md`.
3. Phase 2 next items: real undo snapshots, secrets at rest, privilege separation, audit export, then full security review + rate limits. (Exec sandboxing/workspace root, deny-list expansion, and denial logging are done.)
4. Then Phase 3 pairing/UX and Phase 4 signed releases + design partners + demo.

## Open risks / questions

- The nightly runner and the five fixes above are **untested on a live host**; expect the first run to surface real-world issues (image pulls, ACME reachability/rate limits, Nginx/SSL wiring, pipeline status timing).
- `sslip.io` may be unreliable or blocked; a controlled `CERT_DOMAIN` is the fallback.
- Docker daemon is unavailable locally, so Docker-path integration tests only run on CI/VPS.
- Whether unprivileged service + helper is feasible for every Docker/nginx/systemd action without widening the privileged helper too much — to be designed in Phase 2.
