# Tracker — Live Status Board

**Last updated:** 2026-12-29 · **Branch:** `refactor/module-based-reorg`
**Currently:** Phase 0 — Safety net · **Updated by:** every session, in the same commit as the work (see README.md protocol).

## Current position

| | |
|---|---|
| Active phase | **Phase 0 — Safety net: DONE** → next Phase 1 |
| Active task | none |
| Next task | `E1.1` — create skeleton folders `app/ core/ platform/ store/ features/` (both sides) |
| Blockers | none |
| Tree state | green — full baseline gate passed at `f271d1c` (see verification log) |

> **Next exact step:** E1.1 skeleton `mod.rs` files only, commit, then E1.2
> moves (`log.rs`, `paths.rs`, `state_db.rs`, `ui.rs`) with G-RUST+G-INV.
> Use `git mv`; no logic edits in move commits.

## Task board

### Phase 0 — Safety net
- [x] `E0.1` Planning docs + tracker committed — `14532c2`
- [x] `E0.2` `scripts/route_inventory.py` scanner (stdlib-only, `--check` mode)
- [x] `E0.3` Golden `baseline/INVENTORY.md` — **234 routes** (213 `main.rs` + 21 `mcp/mod.rs`, cross-checked by grep), **104 MCP tools**, 13 resources/templates
- [x] `E0.4` Baseline verification recorded (below): fmt ✓ clippy ✓ cargo test **175 passed** ✓ UI vitest 2 ✓ tsc ✓
- [x] `E0.5` Drift check = `route_inventory.py --check` (warn-only now; blocking CI in E6.1)

### Phase 1 — Pure moves (see REORG_PLAN.md E1.1–E1.16)
- [ ] not started

### Phase 2 — Router & state ownership (E2.1–E2.6) 🔴
- [ ] not started

### Phase 3 — Split god-files (E3.1–E3.8) 🔴 hardest
- [ ] not started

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
| *(this commit)* | E0.2–E0.5 | `chore(p0): golden API inventory + scanner, baseline verification (E0.2–E0.5)` |

## Resume checklist (copy into every HANDOFF entry)

- [ ] `git status` clean? On `refactor/module-based-reorg`?
- [ ] Tracker "active task" matches reality?
- [ ] Last commit's gate was actually run (log above)?
- [ ] Tree compiles (`cargo check` / `npm run build`)?
