# Roadmap

Principle: **validation beats features.** Every phase ends with an observable, testable outcome - not a LOC metric.

_See `docs/STATUS.md` for the current snapshot (what is done, what is left, the safety-moat target, decisions, and next steps) and `docs/VERIFICATION.md` for dated evidence._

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

**Exit criteria:** 60-second demo video from a real VPS; zero manual steps outside install + pairing.

## Phase 2 — Safety moat (4 weeks)

Outcome: a compromised or hallucinating agent cannot trivially destroy the host, and an operator can undo what it does.

- [ ] **Privilege separation:** unprivileged `carbon` service + narrow privileged helper (or systemd-run/polkit-style operations) for Docker/systemd/nginx/apt actions. Remove `User=root` from the default unit where possible.
- [ ] **Exec sandboxing:**
  - [x] Per-token workspace root (`workspace_root`) enforced on `run_command`, `batch_exec`, `start_job` with symlink-canonicalized containment and tests.
  - [x] Extended deny-list with tests (device-node writes, recursive chmod/chown on system dirs, setuid/setgid on absolute paths, sudoers/ld.so.preload/auth-file writes, mass-kill variants).
  - [ ] Optional container/namespace sandbox mode (`CARBON_MCP_EXEC_SANDBOX=container`).
- [ ] **Real undo:** snapshot container definition + named volumes + DB dump + nginx config before mutating deploy/DB/site operations; restore verified by an automated test.
- [ ] **Secrets at rest:** encrypt stored deploy/DB/Cloudflare/OAuth credentials with a key derived from an operator passphrase or key file; document rotation.
- [ ] **Approval hardening:**
  - [x] Approvals bound to token + tool + payload digest + expiry; single-use 10-minute pass.
  - [x] Denied/failed attempts logged to activity (`mcp.denied`, `mcp.approval.denied`) and approval decisions logged.
  - [ ] Exportable audit trail (signed/streamable download).
- [ ] **Security review:** checklist covering every MCP tool, shell interpolation, path handling, and SSRF in outbound fetch tools; publish results in `docs/SECURITY.md`.
- [ ] Rate limits and body-size caps verified on all public routes.

**Exit criteria:** external review or self-audit with no unresolved high/critical issues; undo/restore test green in nightly.

## Phase 3 — Agent experience (3 weeks)

Outcome: pairing and using Carbon from a coding agent feels effortless.

- [ ] `carbon pair` one-liner tested against Claude Code, Codex, OpenCode, and Cursor.
- [ ] Default preset `launchpad` (≤ 25 tools) covers the whole golden path; clear tool descriptions and errors.
- [ ] Every mutating tool supports `dry_run` where meaningful.
- [ ] Agent runbook automatically injected as an MCP prompt/resource with the exact golden-path recipe.
- [ ] Approval UI usable from a phone (push/notification when approval is pending).
- [ ] Remove or hide frozen features from navigation so the product reads as one coherent thing.

**Exit criteria:** a developer with no Carbon knowledge pairs an agent and ships the demo in under 10 minutes.

## Phase 4 — Distribution (ongoing)

- [ ] Signed GitHub release binaries (x86_64 + arm64) with checksums; installer fetches releases without source fallback.
- [ ] Design partner program: onboard 5 real users, publish anonymized learnings.
- [ ] Record the 60-second demo; write a "give your agent a server" launch post.
- [ ] Public issue templates scoped to the golden path and safety.

## Explicit non-goals

See `docs/PRODUCT.md`. Requests for new panels/integrations are deferred until the golden path is proven.
