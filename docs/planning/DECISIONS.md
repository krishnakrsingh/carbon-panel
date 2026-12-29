# Architecture Decision Records

Decisions are append-only. To overturn one, add a new ADR superseding it —
never edit history silently.

## ADR-001 — Reorganise, do not rewrite

**Status:** accepted · **Context:** 62 Rust files (~34.5k LOC), 28 UI files
(~10.5k LOC), 213 routes, 104 MCP tools, working CI. The problem is structure,
not behaviour.
**Decision:** Move code into feature modules in phases (REORG_PLAN.md).
No rewrite, no new framework, no behaviour changes while moving.
**Consequences:** Every phase is reviewable and revertible; git history/blame
survives via `git mv`.

## ADR-002 — Single binary stays

**Status:** accepted · **Context:** Product is one musl binary with embedded
UI (`rust-embed`, `carbon-ui/dist`), verified self-update, `packaging/install.sh`.
**Decision:** The reorganisation happens *inside* the one crate. No Cargo
workspace split, no service split in this programme.
**Consequences:** `core/` and `platform/` are folders with strict dependency
rules, not crates. Revisit only after Phase 5, and only if compile times or
team size demand it.

## ADR-003 — Feature = vertical slice, mirrored front/back

**Status:** accepted · **Context:** Today a feature spans a flat Rust file, a
flat TSX page, routes in `main.rs`, and types copied by hand. Change cost is
4 disconnected edits.
**Decision:** One folder per feature on each side, same name:
`carbon-server/src/features/<x>/` ↔ `carbon-ui/src/features/<x>/`.
Each feature folder owns its routes, service, domain, persistence, typed API
client, types, UI, and tests.
**Consequences:** `app/router.rs` and `app/nav.ts` become composition points
only. Cross-feature access is service-to-service via the feature's public
`mod.rs` API — never handler-to-handler, never into another feature's store.

## ADR-004 — No external renames (compatibility contract)

**Status:** accepted · **Context:** Deployed panels have live state:
`state.redb` keys, JSON mirror files under `CARBON_CONFIG_DIR`, compose dirs
under `CARBON_DATA_DIR`, plus clients bound to 213 REST paths and 104 MCP
tool names.
**Decision:** URL paths, MCP tool names/scopes, registry keys, filenames, and
on-disk paths are **frozen** for this programme. The golden snapshot
(`baseline/INVENTORY.md`, Phase 0) is the enforcement mechanism.
**Consequences:** Any diff touching `baseline/INVENTORY.md` other than an
intentional, separately-reviewed API change is a failed gate.

## ADR-005 — Layering inside a feature

**Status:** accepted · **Context:** Current files mix handlers, rules,
persistence, subprocess calls, and tests in one file.
**Decision:** Standard anatomy per feature:
`routes.rs` (thin handlers) → `service.rs` (use-cases/flows) → `domain.rs`
(pure types/validation) + `store.rs` (typed persistence) + `infra.rs`
(subprocess/OS behind traits, via `platform/`/`core::exec`).
**Consequences:** Domain logic is testable without Axum/filesystem. New code
must follow the anatomy; existing files adopt it during their split (Phase 3),
not before.

## ADR-006 — Kill global state, one `AppState`

**Status:** accepted · **Context:** Per-file `static Mutex`/`OnceLock` locks
and stores; `profile::GLOBAL_AUTH` and `mcp::init()`/`state()` exist purely
to smuggle state past the router.
**Decision:** All shared state lives in `app::AppState`, constructed in
`main()` and passed via Axum state / explicit service constructors. The two
smuggling hacks are deleted in Phase 2.
**Consequences:** Tests can build isolated state; background tasks are owned
and shut down from one registry (`app/tasks.rs`).

## ADR-007 — Typed contracts between Rust and TS

**Status:** accepted · **Context:** `api()` returns `any`; `any` appears 429
times in `carbon-ui/src`; TS DTOs are hand-copied from Rust structs.
**Decision:** Each frontend feature owns a typed `api.ts` + `types.ts`
mirroring its Rust DTOs. Pages never call the raw `api()` helper. `any` is
allowed only at the `shared/api` boundary.
**Consequences:** Burned down feature-by-feature in Phase 5. Backend
field renames should become UI compile errors, not runtime surprises.
(Full codegen/OpenAPI is explicitly out of scope for this programme.)

## ADR-008 — `mcp/` stays a semi-detached island

**Status:** accepted · **Context:** `mcp/` is the only pre-existing subfolder
and its `router()/rest_router()/public_router()` pattern is the model for
Phase 2. But `mcp/tools.rs` (3,048 LOC) mirrors the whole REST API by calling
handlers/siblings directly.
**Decision:** `mcp/` moves to `features/mcp/` keeping its internal split
(`oauth`, `tokens`, `pair`, `policy`, `approvals`, `jobs`, `undo`, `runbook`,
`rest`). `tools.rs` splits by domain and delegates to feature **services**.
Tool names/scopes/approval semantics frozen.
**Consequences:** MCP stops being a second, divergent API implementation.

## ADR-009 — Hardest work is gated, not first

**Status:** accepted · **Context:** The hardest tasks are splitting
`mcp/tools.rs`, `deploys.rs`, `docker.rs`, `auth.rs`, `acme.rs`, `sites.rs`
(Phase 3). They are also the most breakage-prone.
**Decision:** Phase order is safety-first: golden snapshot (0) → pure moves
(1) → router/state ownership (2) → god-file splits (3). "Hardest first" is
rejected: without the snapshot and folder structure, a mid-split stoppage
leaves an unreviewable tree.
**Consequences:** If a session dies mid-Phase-3 task, the fallback is always
"revert to last green commit" — which Phase 0–2 guarantee exists.

**Amendment (2026-12-29, operator instruction "hardest stuff done first"):**
Phase order is overridden — foundational-hard work is pulled forward:
(1) finish Phase 1 backend moves (prerequisite scaffolding, mechanical),
(2) Phase 2 🔴 next — kill both global-state smuggles (`profile::GLOBAL_AUTH`,
`mcp::init/state()`) and extract `app/` assembly, (3) Phase 3 god-file splits
starting with the Docker client extraction. Frontend moves/typing (E1.14+,
Phase 5) defer behind backend foundations. Phase 0's golden inventory remains
the non-negotiable precondition that makes hardest-first safe.

## ADR-010 — Foundations before remaining splits, separated contract/structure gates

**Status:** accepted (2026-12-29) · **Supersedes:** ADR-009 amendment order for remaining work.
**Context:** Full audit after E3.1 found that splitting god-files before `core/{time,error,exec}`
and a real `app::AppState` existed caused avoidable churn (e.g., the uncommitted E3.2 split of
`deploys/pipelines.rs` broke compilation, orphaned a doc comment, kept lock races, and duplicated
helpers). In addition, `baseline/INVENTORY.md` mixed volatile file paths and LOC stats with the
frozen API contract, causing guaranteed diffs on every move.
**Decision:**
1. Split inventory into `baseline/CONTRACT.md` (pure routes/verbs/tools/scopes/resources — zero
   paths or LOC) and `baseline/STRUCTURE.md` (live structural report).
2. Add `scripts/check_boundaries.py` + `baseline/boundaries.json` ratchet so debt metrics can
   only decrease.
3. Execution order: Phase A (stabilize + bug fixes + `platform/distro.rs`) → Phase B (safety
   net v2 + tracker sync) → Phase C (`core/{time,error,exec,validate}` + `store::Repository` +
   real `app::AppState`) → Phase D (surgical splits, cycle breaking, shim/glob removal) →
   Phase E (frontend tokens, History API routing, mirrored features, `any` burn-down, untrack
   `dist/`) → Phase F (contract tests, security hardening, blocking CI gates) → Phase G (docs
   consolidation).
