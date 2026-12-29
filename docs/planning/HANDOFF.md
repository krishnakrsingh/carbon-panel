# Handoff Log — append-only

One entry per work session. Newest at the bottom. If a session stops
mid-task, the entry must say exactly what is half-done and what state the
tree is in (see README.md resume protocol). Never edit old entries; correct
by appending.

---

## 2026-12-29 — Session 1 (planning)

- **Did:** Full codebase audit (backend 62 files/34.5k LOC, UI 28 files/10.5k
  LOC, 213 routes, coupling/globals/duplication greps). Wrote this planning
  folder: README (protocols), REORG_PLAN (Phases 0–7, atomic tasks E0–E7),
  DECISIONS (ADR-001…009), FILE_MAP (every file → destination), TRACKER.
- **Branch:** created `refactor/module-based-reorg` off `main` @ `f271d1c`.
- **Commits:** `docs(planning): …` (E0.1) — this session's docs commit.
- **Verification:** docs-only; no code touched. Baseline counts recorded in
  TRACKER.md verification log (hand-counted greps, to be machine-verified
  by E0.2/E0.4).
- **Tree state:** clean, green.
- **Next:** E0.2 — `scripts/route_inventory.py`; then E0.3 golden baseline;
  E0.4 baseline G-RUST/G-UI run. Do not start Phase 1 moves before Phase 0
  exit gate passes (ADR-009).

---

## 2026-12-29 — Session 2 (Phase 0 executed)

- **Did:** E0.2 `scripts/route_inventory.py` (stdlib scanner + `--check`),
  E0.3 golden `docs/planning/baseline/INVENTORY.md`, E0.4 baseline gate,
  E0.5 drift check documented. No production code touched.
- **Inventory facts:** 234 routes = 213 (`main.rs`) + 21 (`mcp/mod.rs`),
  grep cross-checked; 104 MCP tools; 13 resource/template constants.
- **Verification (all on unmodified `f271d1c` code):** `cargo fmt --check` ✓ ·
  clippy `-D warnings` ✓ · `cargo test --locked` **175 passed** ✓ ·
  `npm ci` + vitest 2 passed ✓ · `tsc -b` ✓ · `bash -n install.sh` ✗ locally
  (WSL `/bin/bash` missing — environment issue, CI covers it).
- **Commits:** `14532c2` (E0.1 docs) → this session's Phase 0 commit (E0.2–E0.5).
- **Tree state:** clean, green. `node_modules/` + `target/` are gitignored.
- **Next:** Phase 1 — E1.1 skeleton folders, then E1.2 first moves
  (`log`, `paths`, `state_db`, `ui`) via `git mv`, G-RUST+G-INV per commit.
  Watch the rust-embed path when moving `ui.rs` (see FILE_MAP).

---

## 2026-12-29 — Session 3 (Phase 1 started: E1.1 + E1.2)

- **Did:** Created `app/ core/ platform/ store/ features/` skeletons with
  doc-header `mod.rs`. `git mv`: `log.rs`→`core/log.rs`,
  `paths.rs`→`platform/paths.rs`, `state_db.rs`→`store/state_db.rs`,
  `ui.rs`→`app/static_ui.rs`. `main.rs` declares the new parent modules and
  re-exports at crate root (`crate::log`, `crate::paths`, `crate::state_db`,
  `crate::ui`) so **zero call sites changed** — pure-move commit.
- **Verification:** `cargo fmt` ✓ · clippy `-D warnings` ✓ · `cargo test`
  **175 passed** ✓ (also proves rust-embed `../carbon-ui/dist` still resolves
  from `app/static_ui.rs`) · inventory regenerated: 234 routes / 104 tools /
  13 resources unchanged, diff = paths + new `mod.rs` files only.
- **Commits:** `759fd58` (Phase 0) → this session's `refactor(p1): …` commit.
- **Tree state:** clean, green.
- **Next:** E1.3 — `auth.rs`+`totp.rs`+`sshkeys.rs` → `features/identity/`
  using the same `git mv` + crate-root shim pattern. Then E1.4
  containers/catalog, E1.5 deploys, E1.6 sites, E1.7 edge (one commit each).
