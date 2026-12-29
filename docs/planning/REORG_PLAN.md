# Reorganisation Plan — Module-Based Structure

Programme goal: every feature/flow independently buildable and improvable,
mirrored on both sides of the wire, with **zero behaviour change**.
Decisions: [DECISIONS.md](DECISIONS.md). Destinations: [FILE_MAP.md](FILE_MAP.md).

**Baseline facts (verified 2026-12-29, commit `f271d1c`):** 62 Rust files,
34,546 LOC · **234 REST routes** (213 `.route()` calls in `main.rs` + 21 in
`mcp/mod.rs`, golden inventory in `baseline/INVENTORY.md`) · 104 MCP tools
(106 `#[tool…]` attrs incl. `#[tool_router]`-family lines) ·
168 Rust `#[test]` · 1 frontend test file · 429 `any` in UI src ·
118 `Command::new(` sites · 19 copies of `now_secs()` · 593 `"error":` literals ·
`carbon-ui/dist/` = 104 tracked files · 6 background `spawn_*` loops.

## How to read task IDs

`E<phase>.<n>` — one task ≈ one commit (see README commit protocol).
Gate = commands that must pass *before* committing that task:

- **G-RUST:** `cargo fmt --check && cargo clippy --locked --all-targets -- -D warnings && cargo test --locked`
  (run from `carbon-server/`)
- **G-UI:** `npm --prefix carbon-ui test && npm --prefix carbon-ui run build`
- **G-INV:** regenerate inventory; `git diff docs/planning/baseline/` must be empty
- **G-SMOKE:** CI first-run smoke (`.github/workflows/build.yml` "First-run setup smoke test")

Difficulty: 🔴 hardest (god-file splits, state/global surgery) ·
🟠 medium (new abstraction with multiple call sites) · 🟢 mechanical (moves).

---

## Phase 0 — Safety net (no behaviour change) 🟢

| ID | Task | Gate |
|----|------|------|
| E0.1 | Planning docs committed (this folder, branch `refactor/module-based-reorg`) | G-INV n/a (docs only) |
| E0.2 | `scripts/route_inventory.py`: stdlib-only scanner emitting `docs/planning/baseline/INVENTORY.md` (all `.route("…")` paths + HTTP verbs where inline, MCP tool names + guard scope where detectable, per-file LOC/test counts) | script runs clean; counts match baseline facts above |
| E0.3 | Generate baseline INVENTORY.md; eyeball-verify 213 routes / tool list; commit as golden file | G-INV |
| E0.4 | Record baseline verification: G-RUST, G-UI, `bash -n packaging/install.sh`; paste results + date into TRACKER.md | all green or failures logged as pre-existing |
| E0.5 | Add `scripts/check-inventory.{sh,ps1}` (or CI step): fail if regenerated inventory differs — **warn-only in Phase 0**, blocking from Phase 1 | G-INV |

**Exit gate:** G-RUST + G-UI green on unmodified code; golden inventory committed.

## Phase 1 — Pure folder moves (`git mv`, zero logic edits) 🟢→🟠

Backend first (each row = one commit, `refactor(p1-<feature>): …`), then frontend.
After each move: fix only `mod` declarations/import paths needed to compile —
nothing else. G-RUST + G-INV after every commit; G-UI for frontend commits.

| ID | Move |
|----|------|
| E1.1 | Create skeleton: `app/ core/ platform/ store/ features/` with empty `mod.rs` files |
| E1.2 | `log.rs`→`core/log.rs`; `paths.rs`→`platform/paths.rs`; `state_db.rs`→`store/state_db.rs`; `ui.rs`→`app/static_ui.rs` (check rust-embed folder path!) |
| E1.3 | `auth.rs`+`totp.rs`+`sshkeys.rs`→`features/identity/` |
| E1.4 | `docker.rs`+`catalog.rs`→`features/containers/`, `features/catalog/` |
| E1.5 | `deploys.rs`+`detect.rs`→`features/deploys/` |
| E1.6 | `sites.rs`+`site_analytics.rs`+`wordpress.rs`→`features/sites/` |
| E1.7 | `certs.rs`+`acme.rs`+`dns_check.rs`+`tunnel.rs`+`profile.rs`+`publish.rs`→`features/edge/` |
| E1.8 | `databases.rs`+`db_ops.rs`→`features/databases/` |
| E1.9 | `waf.rs`+`fail2ban.rs`+`tamper.rs`+`security_audit.rs`+`ssh_hardening.rs`→`features/security/` |
| E1.10 | `backups.rs`+`cloud_backup.rs`+`migration.rs`→`features/backups/` |
| E1.11 | `telemetry.rs`+`metrics.rs`+`activity.rs`+`journal.rs`+`monitors.rs`+`notifications.rs`+`search.rs`+`doctor.rs`→`features/observability/` |
| E1.12 | `packages.rs`+`services.rs`+`processes.rs`+`cron.rs`+`terminal.rs`+`files.rs`+`hosts.rs`+`updater.rs`+`vpn.rs`+`distro.rs`→`features/host/` |
| E1.13 | `mcp/`→`features/mcp/` (internal files unchanged) |
| E1.14 | Frontend skeleton `app/ shared/ features/`; move `lib/api.ts`→`shared/api/client.ts`, `components/UI.tsx`→`shared/ui/` (one component per file is Phase 5 — this phase only relocates) |
| E1.15 | Frontend pages → features (one feature per commit): split `SystemPages.tsx` into its 5 pages first, then move each page; update lazy imports in `App.tsx` |
| E1.16 | Update `FEATURE_TRACKER.md` + `GAP_TRACKER.md` "Files:" pointers to new paths | 

**Exit gate:** flat `src/` gone on both sides; G-RUST+G-UI+G-INV green; `git log --follow` still traces moved files.

## Phase 2 — Router & state ownership 🔴

| ID | Task |
|----|------|
| E2.1 | `app/router.rs`: move public/protected assembly out of `main.rs`; feature `mod.rs` each gain `pub fn router(...)` (mcp already has the pattern — copy it). Move routes feature-by-feature, one commit per feature, G-INV after each. |
| E2.2 | `app/middleware.rs`: `security_headers` + auth wiring out of `main.rs`. |
| E2.3 | `app/health.rs`: `livez`/`healthz` out of `main.rs`. |
| E2.4 | `app/tasks.rs`: registry for the 6 `spawn_*` loops (cron, metrics sampler, notifications, backups, acme renewer, monitors) with explicit start list in `main()`. |
| E2.5 | 🔴 Introduce `app::AppState`; migrate `auth::AuthState` into it; delete `profile::GLOBAL_AUTH` (E2.5a) and `mcp::init()/state()` global (E2.5b) — callers take `Arc<AppState>`/service handles. One commit per global removed. |
| E2.6 | Slim `main.rs` to bootstrap only (~150 LOC: args → state → tasks → serve). CLI (`init`, mcp-token) → `app/cli.rs`. |

**Exit gate:** `main.rs` < 200 LOC; no feature registers routes in `main.rs`;
no `static` state outside `app/`+`store/` (grep-verifiable); G-SMOKE green.

## Phase 3 — Split the god-files 🔴 (the hardest phase)

Order matters: extract pure/domain parts first (safely testable), handlers last.
Each split = one commit per extracted file; G-RUST+G-INV per commit.

| ID | Task |
|----|------|
| E3.1 | 🔴 `platform/docker_client.rs`: extract socket client from `docker.rs` (raw/bytes/chunked decode, `run_bounded`, `redact_env`). `features/containers/` then splits: `containers.rs`, `images.rs`, `stacks.rs`, `networks.rs`, `volumes.rs`, `registries.rs`, `log_rotation.rs`. |
| E3.2 | 🔴 `features/deploys/`: split into `pipelines.rs` (CRUD/persist), `engine.rs` (run/build/probe/rollback), `webhook.rs` (HMAC verify), `detect.rs` (stack auto-detection), `live_logs.rs` (SSE state → AppState). |
| E3.3 | 🔴 `features/mcp/tools/` split by domain (containers, sites, databases, files, host, security, deploys, backups, observability): each delegates to the feature **service**, not handlers. Tool names/scopes frozen (G-INV). |
| E3.4 | 🔴 `features/identity/`: `routes.rs` / `service.rs` / `session.rs` / `access.rs` (IP allowlist+CSRF) / `totp.rs`. |
| E3.5 | 🔴 `features/sites/`: `nginx_render.rs` (pure templating + validators) extracted first, then `sites.rs`, `options.rs` (redirects/CORS/HSTS/basic-auth), `uploads.rs` (zip). |
| E3.6 | 🔴 `features/edge/acme/`: client protocol (`acme.rs` → `client.rs`) vs orchestration (`service.rs`) vs `certs.rs` store; Cloudflare DNS helpers → `edge/cloudflare.rs` shared with `tunnel.rs`. |
| E3.7 | `features/observability/`: merge `telemetry.rs`+`metrics.rs` into one module (sampler + history + SSE stream); `activity.rs` becomes the audit facade all features call (it already is — make it explicit in `core`? No: stays observability, features depend on its public API only). |
| E3.8 | Remaining features adopt the standard anatomy (`routes/service/domain/store/infra/tests`) where not yet done: databases, security, backups, host, catalog. 🟠 |

**Exit gate:** no Rust file > ~700 LOC; every feature has the standard anatomy;
domain logic compiles without Axum/fs imports (spot-checked by grep in review).

## Phase 4 — Kernel extraction 🟠

| ID | Task |
|----|------|
| E4.1 | `core/time.rs`: single `now_secs()`; replace 19 copies feature-by-feature. |
| E4.2 | `core/exec.rs`: bounded runner (timeout, output cap, env/args as data). Migrate call sites feature-by-feature (118 `Command::new` → 0 outside `core/platform`). Each feature migration = one commit, behaviour identical. |
| E4.3 | `core/error.rs`: `CarbonError` + `IntoResponse`; replace `"error":` literals feature-by-feature (593 → 0). Status codes/messages preserved (G-INV + existing tests). |
| E4.4 | Typed `store.rs` per feature over `store/state_db.rs` (registry keys unchanged — ADR-004). Load/save boilerplate (53 fns) collapses into repositories. |
| E4.5 | `platform/` traits for docker/systemd/nginx/distro where Phase 3 left direct calls; fakes used by new tests. |

**Exit gate:** greps return zero for `fn now_secs` outside `core`, `Command::new`
outside `core/platform`, `"error":` outside `core/error.rs` + tests.

## Phase 5 — Frontend typing & App slimming 🟠

| ID | Task |
|----|------|
| E5.1 | Untrack `carbon-ui/dist/` (`.gitignore` flip; CI already builds UI before cargo — verify in CI config). One commit, large deletion, called out in PR description. |
| E5.2 | Extract from `App.tsx`: `AuthProvider` (login/setup/TOTP state), toast context, `useTelemetryStream` hook, nav registry → `app/nav.ts`. `App.tsx` < 200 LOC. |
| E5.3 | Per-feature typed `api.ts`+`types.ts`; pages stop calling raw `api()`; `any` burn-down per feature (429 → boundary-only). One feature per commit. |
| E5.4 | `shared/ui/`: one component per file (Button, Modal, Drawer, Panel, …). |
| E5.5 | Frontend tests: per-feature smoke/unit tests for extracted hooks/utils (today: 1 file, 23 LOC). |

**Exit gate:** G-UI green; `any` only in `shared/api`; no page imports `shared/api/client` directly.

## Phase 6 — Contract safety 🟠

| ID | Task |
|----|------|
| E6.1 | Inventory check becomes **blocking** in CI. |
| E6.2 | Per-feature router contract tests (Axum `oneshot`): status/content-type for representative routes per feature, incl. auth-required behaviour. |
| E6.3 | Regenerate/align `docs/API.md` against the inventory (names any route/tool it omits). |

## Phase 7 — Docs per module 🟢

| ID | Task |
|----|------|
| E7.1 | Every `features/<x>/mod.rs` gets a doc header: purpose, public API, flows owned, state keys, cross-feature calls. |
| E7.2 | `docs/ARCHITECTURE.md` rewritten to the module tree; `docs/DEVELOPMENT.md` gains the resume/commit protocol summary + link here. |
| E7.3 | Final audit: re-run baseline greps (LOC/file max, globals, `any`, `unwrap` count — baseline 104 incl. tests), record before/after in TRACKER.md. PR description = the audit table. |

## Explicitly out of scope

Microservices · Cargo workspace split · API renames · state-format migration ·
new features (the `GAP_TRACKER` backlog waits until Phase 3, then each item is
built inside its feature folder) · UI redesign.
