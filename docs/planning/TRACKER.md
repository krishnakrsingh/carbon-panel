# Tracker — Live Status Board

**Last updated:** 2026-12-29 · **Branch:** `refactor/module-based-reorg`
**Currently:** Phase 0 — Safety net · **Updated by:** every session, in the same commit as the work (see README.md protocol).

## Current position

| | |
|---|---|
| Active phase | **Phase 0 — Safety net** |
| Active task | `E0.2` — build `scripts/route_inventory.py` |
| Next task | `E0.3` — generate golden baseline inventory |
| Blockers | none |
| Tree state | green (docs-only changes so far) |

> **Next exact step:** write the inventory scanner (routes from `main.rs` +
> `features/mcp/mod.rs` routers; tool names from `#[tool]` fns in
> `mcp/tools.rs`), run it, compare counts to the baseline facts in
> REORG_PLAN.md (213 routes), then commit E0.2+E0.3.

## Task board

### Phase 0 — Safety net
- [x] `E0.1` Planning docs + tracker committed — branch `refactor/module-based-reorg`
- [ ] `E0.2` `scripts/route_inventory.py` scanner
- [ ] `E0.3` Golden `baseline/INVENTORY.md` generated + verified
- [ ] `E0.4` Baseline verification recorded (G-RUST, G-UI, install.sh syntax)
- [ ] `E0.5` Inventory drift check (warn-only in Phase 0)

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

## Commit log for this programme (append)

| Commit | Task | Summary |
|--------|------|---------|
| *(this commit)* | E0.1 | `docs(planning): module reorg plan, tracker, ADRs, file map` |

## Resume checklist (copy into every HANDOFF entry)

- [ ] `git status` clean? On `refactor/module-based-reorg`?
- [ ] Tracker "active task" matches reality?
- [ ] Last commit's gate was actually run (log above)?
- [ ] Tree compiles (`cargo check` / `npm run build`)?
