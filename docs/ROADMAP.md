# Roadmap

Principle: **validation beats features.** Every phase ends with an observable, testable outcome - not a LOC metric.

_Single source of truth for progress and next gates. See [docs/VERIFICATION.md](VERIFICATION.md) for dated evidence and [docs/README.md](README.md) for the full docs index._

## Phase 0 — Reset (done in v3.0)

- [x] Delete tracker/planning/ceremony docs; replace with product, roadmap, architecture, security, operations, development docs.
- [x] Fresh honest README; remove architecture-metric ratchets from CI.
- [x] Remove dead `TokenPolicy` code that was never wired; document only controls that are actually enforced.
- [x] Hard deny-list for catastrophic commands in MCP `run_command` (tested).
- [x] Add repeatable end-to-end binary test (`scripts/golden_path.py`) to CI.
- [x] Make the agent console the first item in the UI navigation.

## Phase 1 — Prove the golden path (4 weeks)

Outcome: an agent deploys a repo to a fresh Ubuntu VPS with DB + TLS + backups + rollback, reliably.

- [x] Real-VPS nightly runner added: `.github/workflows/nightly-vps.yml` provisions a disposable Ubuntu 24.04 Hetzner VPS (when `HCLOUD_TOKEN` is set) and runs `scripts/vps_golden_path.py` end to end (init → launchpad token → `launch_app` → HTTPS verify → DB reachability → backup → mutate → restore → `undo_change` → destroy).
- [x] Golden-path blockers found by inspection fixed (see `docs/VERIFICATION.md`):
  - DB containers are attached to a shared `carbon-apps` Docker network and `DATABASE_URL` uses the DB container hostname (previously `127.0.0.1`, which is the app container itself); compose projects get a generated network override.
  - Per-engine DB data volume paths (Postgres previously mounted `/data`, which is not its data dir).
  - `undo_change` on a launch now removes the running app container, the DB container, and the DB named volume (previously left running/orphaned).
  - DB backup restore endpoint (`POST /api/backups/{name}/restore-db`) and MCP tool `restore_db_backup` so an agent can prove restore.
  - Installer installs runtime dependencies (`docker.io`, `nginx`, `git`, `curl`, `openssl`) on fresh hosts.
- [x] Golden path proven end-to-end on Ubuntu 24.04 (WSL2, `--local` HTTP-only mode) with real Docker + Nginx: launch -> Nginx fetch -> DB network -> backup -> mutate -> restore -> `undo_change`; surfaced and fixed PostgreSQL restore into populated DB, busy default DB host port fallback, and CRLF installer script (`docs/VERIFICATION.md`).
- [ ] First green nightly run - requires `HCLOUD_TOKEN` secret (or `CERT_DOMAIN` override). The runner has not run against a live public VPS yet; it is untested in CI until that secret is configured.
- [ ] Fix everything that job uncovers. No feature work until 14 consecutive green nights.
- [x] Restrict templates to 3 golden-path stacks (Next.js/Node + Postgres, static site + Nginx/TLS, generic Dockerfile) with tests.
- [x] `launch_app` dry-run output matches what actually executes (status/url/network/DB container+volume+host+data_dir/backup policy+target/ordered steps/undo preview), with parity test.
- [ ] Real Let's Encrypt HTTP-01 issued on a real domain (not Pebble) during the nightly run.
- [ ] Backup → destroy → restore proven in the nightly run.
- [ ] Rollback proven in the nightly run (container + DB + config).
- [ ] One-page verification log per release with dates and host details (started: `docs/VERIFICATION.md`).
- [x] **Coexist with an already-provisioned operator box (discovered on the first real VPS):** real buyers often have live apps and an existing reverse proxy (the audited box runs **Caddy** owning `:80/:443`, not Nginx). Added `edge/proxy_coexist.rs`: parses `ss -ltnp` to identify Nginx/Caddy/Apache/other, routes direct publish to a managed **Caddy** adapter (`sites.d/*.caddy` + import line + `caddy validate/reload`, with undo), and returns actionable guidance (tunnel/free-port) instead of fighting an unknown proxy. Nginx hosts keep the existing path. Read-only audit: `scripts/audit_vps_readonly.sh`; SSH runner: `scripts/remote_golden_path.py`.
- [ ] **Provider-neutral nightly:** run the self-cleaning golden path repeatedly over SSH against one persistent cheap VPS (secrets `VPS_HOST`/`VPS_SSH_KEY`/`VPS_PASSWORD` via `golden-path-remote.yml`) to accumulate the 14 green nights without Hetzner.

**Exit criteria:** 60-second demo video from a real VPS; zero manual steps outside install + pairing.

## Phase 2 — Safety moat (4 weeks)

Outcome: a compromised or hallucinating agent cannot trivially destroy the host, and an operator can undo what it does.

- [~] **Privilege separation (Unix-socket daemon landed, `docker` group caveat remains):** unprivileged `carbon` service + narrow root helper daemon (`carbon-priv-helper --daemon --socket /run/carbon/priv.sock`, `SO_PEERCRED` peer-UID check) replacing `sudo`, which `NoNewPrivileges=true` + `RestrictSUIDSGID=true` blocked. Allowlisted Nginx vhost, WAF include, and `/etc/cron.d` actions live in `carbon-priv-helper`; `harden-privsep.sh` installs both `carbon-priv-helper.service` and `carbon-hardened.service`. **Remaining:** proxy allowed Docker operations through the helper so `SupplementaryGroups=docker` can be removed, migrate `apt` actions, and make the hardened unit default.
- [x] **Exec sandboxing:**
  - [x] Per-token workspace root (`workspace_root`) enforced on `run_command`, `batch_exec`, `start_job` and all `files`-scope path tools (`list_directory`, `read_file`, `search_files`, `write_file`, `make_directory`, `move_path`, `delete_path`, `bulk_delete`, `chmod_path`, `compress_paths`, `extract_archive`, `patch_file`) with symlink-canonicalized containment and tests.
  - [x] Extended deny-list with tests (secondary defense-in-depth, NOT the primary boundary).
  - [x] **Default-on container sandbox** for both `run_command` and `start_job` (`--cap-drop ALL`, `no-new-privileges`, `--read-only` + `tmpfs /tmp`, `--network none`, `--user 65534:65534`, pids/mem caps, workspace-only bind mount; explicit `CARBON_MCP_EXEC_SANDBOX=host` opt-out warns). Verified live by `scripts/security_sandbox_probe.py --docker-probe`.
- [x] **Minimal default MCP surface:** only `launchpad` (23) ∪ `observer` (18) = **34 unique tools** are active by default; extended catalog (124 total) requires `CARBON_MCP_FULL_SURFACE=1`.
- [~] **Real undo:** snapshot state before mutating deploy/DB/site operations; restore verified by automated tests.
  - [x] File writes/creates/deletes/moves/chmod recorded as undo steps (new file removal, empty-dir cleanup, rename back, recycle-bin restore, previous mode); `write_file`/`patch_file` capped at 8 MiB / 2 MiB.
  - [x] `restore_db_backup` records an undo entry from the pre-restore snapshot; `drop_database` takes a mandatory pre-drop snapshot and records `RestoreDatabaseBackup` (refuses if snapshot fails).
  - [x] `bulk_delete` is recycle-bin recoverable (cap 100) with per-item trash restore undo.
  - [x] Nginx config snapshot undo: every vhost overwrite/removal keeps a bounded 10-copy history plus an explicit undo-snapshot; `publish_app` records `RestoreNginxConfig`/`RemoveCaddySite`; restore re-runs `nginx -t` + reload.
  - [x] `RollbackFidelity` (`complete` / `partial` / `irreversible`) badges surfaced in Recovery UI, plus `RestoreContainerSpec` (non-secret recreate recipe) and `RestoreVolumeArchive` (validated tar/tar.gz under `<data-dir>/undo-volumes/`). **Remaining:** automatically capture container/volume snapshots before every destructive container/volume mutation and assert round-trip restore in `vps_golden_path.py`.
- [x] **Secrets at rest:** XChaCha20-Poly1305 (`enc:v1:`) for panel config, GitHub/Cloudflare/tunnel credentials, deploy env vars/webhook secrets, and notification secrets; key from `CARBON_SECRET_KEY` (64 hex) or `<config-dir>/secret.key` (`0600`); startup `migrate_at_rest()` seals legacy plaintext; legacy plaintext passes through on load; documented in `docs/SECURITY.md` / `docs/OPERATIONS.md`.
- [x] **Approval hardening:**
  - [x] Approvals bound to token + tool + full payload digest + expiry; single-use 10-minute pass; display raised to 2000 chars with explicit truncation marker while digest binds all bytes.
  - [x] `require_approval` defaults on for `exec`, `admin`, `deploy`, and `files`; argument-independent 15-minute grants blocked for high-impact tools (`NO_LONG_GRANT`).
  - [x] Full commands, compose YAML (hash + size), env keys + hash, `build_command`, branch, patch target/replacement hashes, tunnel/route/DNS targets bound into approval details; approval gates added to all mutating tools found unapproved in the review.
  - [x] Denied/failed attempts logged to activity (`mcp.denied`, `mcp.approval.denied`) and approval decisions logged.
  - [x] Tamper-evident hash-chained activity log (`seq`/`prev`/`hash`, `carbon-activity-v1` SHA-256 chain across rotation) with `GET /api/activity/export` and `GET /api/activity/verify`.
- [x] **Security review:** all 124 MCP tools reviewed (summarized in `docs/SECURITY.md`); fixed protected-path read bypasses, unapproved mutators, root-shell bypasses (`start_job`/`batch_exec`/cron/pipeline `build_command`), toolset bypass via resources/prompts, SSRF in repo/tunnel tools, zip symlink listing, Redis ACL injection, backup path allowlist, default scopes, env redaction, and archive/chmod/bulk-delete gaps. Remaining accepted risks documented.
- [x] Rate limits and body-size caps verified on public routes: login rate limiter, per-token MCP rate limiter + global pause, axum default JSON body cap; only login/setup/public webhook routes are unauthenticated.

**Exit criteria:** external review or self-audit with no unresolved high/critical issues; undo/restore test green in nightly.

## Phase 3 — Agent experience (3 weeks)

Outcome: pairing and using Carbon from a coding agent feels effortless.

- [x] Pairing one-liner (`curl … /mcp/setup.sh?code=… | bash`) tested against Claude Code, **Codex (TOML)**, **OpenCode (JSON)**, Cursor, VS Code, Windsurf and Gemini; setup script passes `bash -n` and client-detection tests; `carbon pair [--server --code]` prints the ready command. (A `carbon pair` subcommand that mints codes directly is deferred — codes are single-use and minted by the running server/UI.) Pairing commands and exchange endpoints honour configured `public_url` (`carbon set-public-url` / `--public-url` / Settings panel domain) so they work behind SSH tunnels and proxies; the UI warns when no public URL is set and the generated command is loopback-only. Pairing can also attach an optional `workspace_root` to the token created at exchange time (UI + `POST /api/mcp/pair`), so exec-enabled paired agents can run in the default container sandbox.
- [x] Default preset `launchpad` (23 tools, ≤ 25 enforced) covers the whole golden path; `observer` adds 11 more for a 34-tool minimal default surface; the extended catalog (124 tools) requires `CARBON_MCP_FULL_SURFACE=1`; enforced by toolset tests and the golden validator.
- [~] `dry_run` where meaningful: `launch_app` has full dry-run/parity and deploy detection has preview; remaining mutators still need per-tool dry-run.
- [x] Golden-path recipe injected as the `golden_path` MCP prompt (scope-gated to `launch_app`), alongside the persistent `carbon://agent/runbook` resource and `deploy_project`/`diagnose_host` prompts.
- [x] Approval UI usable from a phone: stacked cards, 48px touch targets, expandable payload, high-risk badges; new pending approvals raise an in-app toast + nav badge + optional browser `Notification` (polling watcher, 12 tests). **Remaining:** true background mobile push (service worker + push server).
- [x] Frozen/power-user features moved into a collapsible "Advanced & frozen" nav section (routes + search stay reachable); nav model test enforces Agents first and core items present.

**Exit criteria:** a developer with no Carbon knowledge pairs an agent and ships the demo in under 10 minutes.

## Phase 4 — Distribution (ongoing)

- [~] Signed GitHub release binaries (x86_64 + arm64) with checksums: `.github/workflows/release.yml` builds embedded-UI gnu binaries for both arches, emits `.sha256`, keyless cosign `.sig`/`.pem`, and a dual-arch tarball, and publishes the Release (`build.yml` no longer triggers on tags). Installer verifies SHA-256, optionally verifies cosign/minisign signatures, keeps `.bak` binary + config/state backups, restarts on upgrade, detects existing proxies, and in default `auto` mode falls back to a source build (Node 22.22+/24.15+ provisioned); `CARBON_INSTALL_MODE=release` fails closed. Installer smoke test exists (`scripts/install_smoke.sh`, CI `installer-smoke` job). **Not yet executed on a real `v*` tag**; no published release exists yet, so default installs currently build from source.
- [~] Design partner program: `docs/launch/DESIGN_PARTNERS.md` defines the 5-user program, onboarding/weekly checklists, feedback template and learnings table; actual onboarding of 5 users is real-world work.
- [~] 60-second demo + launch post: `docs/launch/LAUNCH_POST.md` (post + short variants + checklist), `docs/launch/demo_60s.md` (timed storyboard + recording guide) and `scripts/demo_wsl.sh` (one-command WSL/Pebble run) are ready; the actual screen recording is not.
- [x] Public issue templates scoped to the golden path and safety: `golden_path_bug.yml`, `safety_issue.yml` (private-reporting guardrail), and updated `config.yml` contact links.

## Explicit non-goals

See `docs/PRODUCT.md`. Requests for new panels/integrations are deferred until the golden path is proven.
