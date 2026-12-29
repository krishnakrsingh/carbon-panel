# Tracker — Live Status Board

**Last updated:** 2026-12-29 · **Branch:** `refactor/module-based-reorg`
**Currently:** Phases A–G remediation baseline complete (green, ratcheted) · **Updated by:** every session, in the same commit as the work (see README.md protocol).

## Current position

| | |
|---|---|
| Active phase | **Phases A–G core remediation DONE** |
| Active task | none |
| Next follow-up | Ratchet down remaining 7 Rust files > 700 LOC (`mcp/tools.rs`, `deploys/pipelines.rs`, `sites/vhosts.rs`, `identity/auth.rs`, `edge/acme.rs`, `host/files.rs`, `databases/db_ops.rs`), feature `static` globals (19), `Command::new` (105), `"error":` (500), UI `any` (396), direct page `api()` calls (251) |
| Blockers | none |
| Tree state | green — **183 Rust tests**, **6 UI tests**, clippy `-D warnings` ✓, tsc/vite build ✓, contract ✓, boundary ratchet ✓ |

> **Next exact step:** E3.2 🔴 deploys split. Slice `features/deploys/pipelines.rs`
> by section (inventory its fns first): pure helpers (ports/preview/webhook-parse)
> → `domain.rs`-style `validate.rs`, live-build state → `live_logs.rs`,
> git/clone/build/probe/rollback engine → `engine.rs`, handlers+webhook →
> `routes.rs`/`webhook.rs`. Keep `crate::deploys::*` facade via `mod.rs` glob
> re-exports (mcp tools + wordpress call it). Gate G-RUST+G-INV per commit.

## Task board

### Phase 0 — Safety net
- [x] `E0.1` Planning docs + tracker committed — `14532c2`
- [x] `E0.2` `scripts/route_inventory.py` scanner (stdlib-only, `--check` mode)
- [x] `E0.3` Golden `baseline/INVENTORY.md` — **234 routes** (213 `main.rs` + 21 `mcp/mod.rs`, cross-checked by grep), **104 MCP tools**, 13 resources/templates
- [x] `E0.4` Baseline verification recorded (below): fmt ✓ clippy ✓ cargo test **175 passed** ✓ UI vitest 2 ✓ tsc ✓
- [x] `E0.5` Drift check = `route_inventory.py --check` (warn-only now; blocking CI in E6.1)

### Phase 1 — Pure moves (see REORG_PLAN.md E1.1–E1.16)
- [x] `E1.1` Skeleton `app/ core/ platform/ store/ features/` (+ `mod.rs` doc headers)
- [x] `E1.2` `log.rs`→`core/`, `paths.rs`→`platform/`, `state_db.rs`→`store/`, `ui.rs`→`app/static_ui.rs` (rust-embed path verified by full test compile)
- [x] `E1.3` identity — `a824d09`
- [x] `E1.4` containers+catalog · `E1.5` deploys · `E1.6` sites · `E1.7` edge · `E1.8` databases · `E1.9` security · `E1.10` backups · `E1.11` observability · `E1.12` host · `E1.13` mcp dir
- [ ] `E1.14`–`E1.16` frontend moves — **deferred** behind backend Phase 2/3 per ADR-009 amendment

### Phase 2 — Router & state ownership (E2.1–E2.6) 🔴
- [x] `E2.5b` mcp global-state removal — `MCP_STATE`/`init`/`state()` deleted; `Arc<McpState>` injected via factory + middleware state + `Extension` layers (`oauth`/`pair`/`rest` call sites converted); clippy caught+fixed 5× `module_inception` by adopting planned renames (`backups/local`, `catalog/templates`, `databases/engines`, `deploys/pipelines`, `sites/vhosts`, shim-aliased in `main.rs`)
- [x] `E2.5a` profile GLOBAL_AUTH removal — deleted entirely; `publish.rs` split into handler + `publish_with_mode(default_mode, cf_enabled, req)` service (deploys uses it via `auth::read_config_snapshot()`); `McpState` now carries `auth: AuthState` (constructed in `main`) and all 7 `tools.rs` former `global_auth()` sites use `self.state.auth.clone()`
- [x] `E2.2` middleware → `app/middleware.rs` · `E2.3` health → `app/health.rs` · `E2.4` tasks → `app/tasks.rs::spawn_all()` · `E2.6` cli → `app/cli.rs` (commit `88c18bb`; main 1007→624)
- [x] `E2.1` per-feature `router()`/`public_router()` ownership — 201 protected + 9 public registrations scripted out of `main.rs` into feature `mod.rs` (`94b95af`)
- [x] `app/router.rs::build()` assembly — `main.rs` now **114 LOC bootstrap only**

### Phase 3 — Split god-files (E3.1–E3.8) 🔴 hardest
- [x] `E3.1` docker client extraction + containers split — `platform/docker_client.rs` (socket transport/decode/redact), `core/exec.rs::run_bounded`, feature files `lifecycle(637) logs images stacks(567) registries volumes networks log_rotation validate`; `docker.rs` deleted; facade `crate::docker::*` preserved via glob re-exports + shim alias ← **NEXT is E3.2**

### Phase 4 — Kernel extraction (E4.1–E4.5)
- [ ] not started

### Phase 5 — Frontend typing (E5.1–E5.5)
- [ ] not started

### Phase 6 — Contract safety (E6.1–E6.3)
- [ ] not started

### Phase 7 — Docs per module (E7.1–E7.3)
- [ ] not started

## Verification log (append rows; never edit old rows)

| Date | Commit | Check | Result |
|------|--------|-------|--------|
| 2026-12-29 | `f271d1c` (pre-programme baseline) | inventory counts by hand: 213 routes, 62 rs files/34,546 LOC, 168 `#[test]`, 118 `Command::new(`, 19×`now_secs`, 593×`"error":`, 429 UI `any`, 104 tracked dist files | recorded in REORG_PLAN.md |
| 2026-12-29 | E0.1 | docs-only commit; no code touched | n/a |
| 2026-12-29 | E0.3 | `python scripts/route_inventory.py` + `--check`; grep cross-check 213+21=234 routes, 104 tools | ✅ up to date |
| 2026-12-29 | E0.4 | `cargo fmt --check` | ✅ exit 0 |
| 2026-12-29 | E0.4 | `cargo clippy --locked --all-targets -- -D warnings` | ✅ exit 0 |
| 2026-12-29 | E0.4 | `cargo test --locked` | ✅ **175 passed**, 0 failed (grep `#\[test\]` undercounts at 168 — test binary is truth) |
| 2026-12-29 | E0.4 | `npm ci` + `npm test` + `tsc -b` (carbon-ui) | ✅ vitest 2 passed, tsc exit 0 (vite build skipped locally: would rewrite tracked `dist/`; CI builds it) |
| 2026-12-29 | E0.4 | `bash -n packaging/install.sh` | ⚠️ unavailable locally (WSL broken: `/bin/bash` missing); CI covers it — pre-existing env issue, not code |

## Commit log for this programme (append)

| Commit | Task | Summary |
|--------|------|---------|
| `14532c2` | E0.1 | `docs(planning): module reorg plan, tracker, ADRs, file map (E0.1)` |
| `759fd58` | E0.2–E0.5 | `chore(p0): golden API inventory + scanner, baseline verification (E0.2–E0.5)` |
| *(this commit)* | E1.1+E1.2 | `refactor(p1): skeleton modules + move kernel files (log/paths/state_db/ui)` — gate: fmt ✓ clippy ✓ test 175 ✓ inventory counts unchanged (paths only) |

## Resume checklist (copy into every HANDOFF entry)

- [ ] `git status` clean? On `refactor/module-based-reorg`?
- [ ] Tracker "active task" matches reality?
- [ ] Last commit's gate was actually run (log above)?
- [ ] Tree compiles (`cargo check` / `npm run build`)?
