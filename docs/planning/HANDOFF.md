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

---

## 2026-12-29 — Session 4 (hardest-first: backend moves + both globals killed)

- **Operator instruction:** hardest/foundational first. ADR-009 amended:
  Phase 1 backend moves → Phase 2 globals → Phase 3 splits; frontend deferred.
- **Did:** All backend Phase-1 moves E1.3–E1.13 (9 commits, 175 tests green
  after each; one `features::mcp::mcp` re-export typo caught+fixed).
  Flat `carbon-server/src/` now contains only `main.rs` + module dirs.
  **E2.5b:** deleted `mcp` `MCP_STATE`/`init`/`state()`; `Arc<McpState>`
  injected via service factory + auth middleware state + `Extension` layers
  in `rest_router(state)`/`public_router(state)`; converted call sites in
  `oauth.rs` (1), `pair.rs` (2), `rest.rs` (4 handlers).
  Clippy then caught 5× `module_inception` — fixed by adopting planned
  Phase-3 filenames now (`backups/local.rs`, `catalog/templates.rs`,
  `databases/engines.rs`, `deploys/pipelines.rs`, `sites/vhosts.rs`),
  aliased at the `main.rs` shim (`crate::backups` etc. unchanged).
  **E2.5a:** deleted `profile::GLOBAL_AUTH` entirely; `publish.rs` split
  into handler + `publish_with_mode(...)` service; `deploys` uses config
  snapshot; `McpState` carries `auth: AuthState` and all 7 former
  `global_auth()` sites in `tools.rs` use `self.state.auth.clone()`.
- **Verification:** `cargo test` 175 passed after every commit; final
  `cargo fmt --check` ✓, clippy `-D warnings` ✓; inventory `--check` ✓
  (234/104/13 unchanged throughout — only path column moved);
  grep: zero remaining global-state refs (only the `mcp_state` local var).
- **Commits:** `a824d09`…`83c7ffc` (moves), `99fef2c` (E2.5b), this commit (E2.5a).
- **Tree state:** clean, green.
- **Next:** E2.1–E2.4/E2.6 — extract `app/{router,tasks,health,middleware,cli}`
  from `main.rs` (213 route registrations move into per-feature `router()`s,
  containers first as pattern), then E3.1 docker-client extraction 🔴.

---

## 2026-12-29 — Session 5 (Phase 2 completed: router ownership)

- **Did:** E2.2/E2.3/E2.4/E2.6 sliced `app/{middleware,health,tasks,cli}.rs`
  out of `main.rs` (`88c18bb`, 1007→624 LOC). E2.1: scripted extraction of
  all route registrations — 201 protected routes into per-feature
  `router()`s in each feature `mod.rs`, 9 public into
  `identity/deploys/observability::public_router()`, counts asserted
  (201+9+3 health = 213) (`94b95af`). Then `app/router.rs::build()`
  assembly (public vs protected, MCP merges, fallback, layers) — `main.rs`
  is now **114 LOC**: parse CLI → load auth → resolve bind → spawn tasks →
  build MCP state → build router → bind/serve. This commit.
- **Gotchas found+fixed:** verb-import inference counted chained `.put()`
  (unused-import errors → trimmed per feature); 8 dead shim re-exports
  removed; `Router::with_state` consumes state so `build()` returns
  `Router<()>` (fixes `into_make_service_with_connect_info`).
- **Verification:** after each commit — `cargo test` **175 passed**,
  clippy `-D warnings` ✓, fmt ✓, inventory `--check` ✓ (234/104/13).
- **Tree state:** clean, green.
- **Next:** Phase 3 🔴 — E3.1 docker-client extraction from
  `features/containers/docker.rs` (2,109 LOC), then containers split,
  E3.2 deploys split, E3.3 `mcp/tools.rs` domain split.

---

## 2026-12-29 — Session 6 (E3.1: docker split)

- **Did:** `docker.rs` (2,109 LOC) deleted. Socket client →
  `platform/docker_client.rs` (`docker_http*`, chunked decode, stream-header
  strip, `redact_env`); generic bounded runner → `core/exec.rs::run_bounded`
  (it was already used for nft/iptables/curl — never docker-specific).
  Feature files: `lifecycle` (637) / `logs` / `images` / `stacks` (567) /
  `registries` / `volumes` / `networks` / `log_rotation` / `validate`
  (pure restart/mount/port validators, tests followed their subjects).
  `crate::docker::*` facade preserved: `main.rs` shim now aliases
  `features::containers as docker`, feature `mod.rs` glob re-exports.
- **Gotchas:** slice boundaries dropping `#[derive]` lines (3 structs),
  last-test-block swallowing the tests-mod closing brace, copied headers
  bringing unused imports (clippy-guided trims), `containers::containers`
  inception → renamed `lifecycle.rs`.
- **Verification:** fmt ✓ clippy `-D warnings` ✓ test **175 passed** ✓
  inventory `--check` ✓ (234/104/13).
- **Next:** E3.2 🔴 split `deploys/pipelines.rs` (engine/webhook/live_logs/
  validate), then E3.3 `mcp/tools.rs` domain split.

---

## 2026-12-29 — Session 7 (Full audit, Phase A stabilize + Phase B safety net v2)

- **Audit findings (ADR-010):** The uncommitted E3.2 split of `deploys/pipelines.rs`
  left `main.rs:21` dangling, orphaned a doc comment on `deploys/store.rs`,
  dropped `pipelines_lock()` in `routes.rs`, and ran blocking `ssh-keygen` in
  an async handler. Also found 26 `static` globals (19 in `features/`), 42
  `main.rs` shims, 13 Rust files >700 LOC, 112 `Command::new` outside
  `core/platform`, 18 duplicate `fn now_secs()`, 549 raw `"error":` literals,
  404 explicit UI `any`s, 251 direct page `api()` calls, 104 tracked `dist/`
  files, and stale docs/trackers across the repo.
- **Phase A:** Reverted uncommitted `features/deploys/` to `42ccdce` so it can
  be split cleanly once on top of `core/` + `AppState`. Moved `host/distro.rs`
  → `platform/distro.rs`. Added UTF-8-safe `core::exec::truncate_utf8` (and
  used it in `db_ops.rs`). Hardened `paths.rs` (`.redb` private, log chmod
  errors) and `state_db.rs` (pre-create `0o600`, structured `core::log`).
  Enabled immutable caching for `assets/*` in `static_ui.rs`. Fixed real bug
  in `host/files.rs::normalize_for_protected("/")` returning `""`.
- **Phase B:** Split `scripts/route_inventory.py` into `baseline/CONTRACT.md`
  (234 routes, 104 MCP tools, 13 resources — zero paths/LOC) and
  `baseline/STRUCTURE.md`. Fixed balanced `.route()` verb parsing, cross-file
  MCP `required_scope()` parsing, and `#[tokio::test]` counting. Added
  `scripts/check_boundaries.py` + `baseline/boundaries.json` ratchet.
  Appended ADR-010 to `DECISIONS.md`.
- **Next:** Phase C — `core/{time,error,validate}.rs`, `store::update` /
  `Repository`, and `app::AppState`.

---

## 2026-12-29 — Session 8 (Phases C–G remediation completed)

- **Phase C (`1c94a34`):** Added `core/{time,error,validate}.rs`,
  `core::exec::run_bounded_opts`, `store::state_db::{update, Repository}`,
  and `app::state::AppState` wired through `main.rs` and `app/router.rs`.
- **Phase D (`a1f9561`, `ab42151`, `a580ee9`):**
  - Replaced all 19 duplicate `fn now_secs()` (`18 → 0`).
  - Removed all 42 `main.rs` legacy shims (`42 → 0`), rewriting 696 imports
    to canonical `crate::core/platform/store/features` paths.
  - Replaced all 8 wildcard `pub use *` globs in `containers/mod.rs` with
    explicit re-exports (`8 → 0`).
- **Phase E (`89232d0`):** Untracked 104 files in `carbon-ui/dist/`, expanded
  `vite.config.ts` dev proxy (`/api` WS, `/mcp`, health, `/status`), moved
  `@types/qrcode` to `devDependencies`, added History API routing
  (`app/router.ts`), `app/nav.ts`, `app/useTelemetryStream.ts`,
  `app/ErrorBoundary.tsx`, typed `ApiError`, stopped refetching
  notifications/hosts on every page switch, upgraded `TerminalPage.tsx`
  (`ResizeObserver`, closeable tabs, error fallback), and added vitest tests
  (`router.test.ts`, `api.test.ts` — 6/6 passed).
- **Phase F & G (this commit):** Added `npm test`,
  `route_inventory.py --check-contract`, and `check_boundaries.py` to CI
  (`.github/workflows/build.yml`); hardened `db_ops.rs` SQL query runner to
  pass `db_arg` via positional `"$1"`; added router contract tests (`livez`,
  JSON 404 on `/api`/`/mcp`/`/ws`, SPA `no-store` fallback); updated
  `docs/ARCHITECTURE.md`, `docs/DEVELOPMENT.md`, `docs/COMPETITIVE.md`,
  `docs/GAP_TRACKER.md` (count 19, fixed paths), `carbon-server/README.md`,
  and `carbon-ui/README.md`.
- **Remaining ratcheted debt (tracked in `baseline/boundaries.json`):**
  `rust_files_over_700_loc: 14`, `feature_static_globals: 19`,
  `command_new_outside_exec_platform: 112`, `raw_error_json_literals: 549`,
  `ui_explicit_any: 396`, `ui_direct_page_api_calls: 251`.
- **Verification:** `cargo fmt --check` ✓ · `cargo clippy --locked --all-targets -- -D warnings` ✓ ·
  `cargo test --locked` **183 passed** ✓ · `npm test` **6 passed** ✓ ·
  `npm run build` ✓ · `route_inventory.py --check-contract` ✓ ·
  `check_boundaries.py` ✓.

---

## 2026-12-29 — Session 9 (Follow-up splits, wp-cli verification, UI split, docs cleanup)

- **Backend splits (`c795f1a`, `92b4d09`):** Split `catalog/templates.rs` →
  `data.rs`, `edge/certs.rs` → `certs_pem.rs`, `backups/local.rs` →
  `policies.rs`, `databases/engines.rs` → `engines_dump.rs`,
  `host/network.rs` → `firewall_rules.rs`, `edge/tunnel.rs` → `tunnel_ops.rs`,
  `databases/db_ops.rs` → `db_ops_users.rs`, `host/files.rs` →
  `files_guard.rs` + `files_trash.rs`. Files > 700 LOC cut from **14 → 7**
  (`boundaries.json` `rust_files_over_700_loc: 8` incl. trailing newline),
  `command_new_outside_exec_platform: 112 → 105`,
  `raw_error_json_literals: 549 → 500`.
- **Security:** Hardened `sites/wordpress.rs::wp_cli` to verify upstream
  `wp-cli.phar.sha512` (or operator-pinned `CARBON_WP_CLI_SHA256`) before
  executing.
- **Frontend:** Split `SystemPages.tsx` into 5 individual lazy chunks
  (`ProcessesPage`, `SystemLogsPage`, `FirewallPage`, `ServicesPage`,
  `PackagesPage`); replaced `!important` dark-mode overrides in `index.css`
  with semantic CSS custom properties.
- **Docs cleanup:** Removed superseded `docs/planning/baseline/INVENTORY.md`,
  tightened `docs/README.md` & `docs/planning/README.md`, and updated
  `docs/ARCHITECTURE.md` and `docs/planning/TRACKER.md`.

---

## 2026-12-29 — Session 10 (Merge to main + final big splits, async exec, CarbonError, UI typing)

- **Merged to `main`:** Fast-forwarded `refactor/module-based-reorg` → `main`
  and deleted local branch. Merged 6 compatible Dependabot branches
  (`libc 0.2.192`, `tokio 1.55.0`, `actions/checkout@v7`,
  `actions/download-artifact@v8`, `actions/setup-node@v7`,
  `actions/upload-artifact@v7`). Left 7 breaking major PRs unmerged on origin.
- **Big backend splits:** Split `edge/acme.rs` (`2a8c66c`), `identity/auth.rs`
  (`2a8c66c`), `sites/vhosts.rs` (`28a6c9c`), `deploys/pipelines.rs`
  (`d8703a5`, incl. async `ssh-keygen` + `pipelines_lock` fix `219d506`), and
  `mcp/tools.rs` (`4c74f63` — extracted `tools_inputs.rs` & `tools_support.rs`,
  added `required_scope` unit test).
- **Async exec & CarbonError:** Migrated direct blocking `Command::new` async
  handlers (`processes`, `services`, `fail2ban`, `ssh_hardening`) onto
  `core::exec::run_bounded` (`b4609b1`). Migrated **433** raw `"error":` JSON
  literals across 53 files onto `core::error::CarbonError` (`35764f5`;
  `raw_error_json_literals: 549 → 131`, net -1,372 LOC).
- **Frontend (`f6be96c`):** Replaced **149** `catch (e: any)` with typed
  `errMsg(unknown)` (`ui_explicit_any: 404 → 237`), added typed
  `features/host/api.ts` and migrated all 5 host/system pages off direct
  `api()` calls (`251 → 234`), split `AuthScreen.tsx` into `AuthShared` +
  `SetupScreen` + `LoginScreen`, added `errMsg` unit test (7/7 Vitest).

---

## 2026-12-29 — Session 11 (MCP state, named_lock, CarbonError sweep, full UI typed APIs)

- **Feature static globals (`19 → 1`):**
  - `15d7210`: Moved all 5 MCP runtime stores (`approvals`, `jobs`, `oauth`,
    `pair`, `policy` sessions) into `McpState` (`18 → 9`).
  - `60526b1`: Centralized 6 file-serialization `Mutex<()>` locks into
    `platform::paths::named_lock` (`9 → 3`).
  - `929a6e8`: Moved `terminal::TerminalSlots` and `edge::tunnel::QuickTunnelStore`
    into `AppState` (`3 → 1`; only `deploys/pipelines.rs::LIVE` remains).
- **Error JSON literals (`549 → 40`):** `615a316` migrated 91 more single-field
  responses to `core::error::CarbonError`. The remaining 40 are multi-field API
  contract payloads (`ok: false`, `output`, `engine`, `totp_required`, `updates`,
  etc.), `Json<Value>` helpers, static bytes, or the nginx `error` log field.
- **MCP tools modularization (`72ef8fa`):** Extracted `tools_resources.rs` and
  moved all remaining 10 `input!` definitions into `tools_inputs.rs`.
- **Frontend typed APIs & zero `any` (`ui_explicit_any: 404 → 0`,
  `ui_direct_page_api_calls: 251 → 0 actual calls`):**
  - Added typed `api.ts` modules for `observability`, `cron`, `backups`, `files`,
    `security`, `settings`, `apps`, `databases`, `agents`, `domains`, `deploys`,
    `containers`, and `sites` (plus `getWifiInfo` in `host/api.ts`).
  - Migrated all remaining 16 pages off direct `api()` calls and eliminated all
    explicit `any`s across `carbon-ui/src/` (the `1` reported by
    `check_boundaries.py` is JSX literal text `/api</span>` in `Sites.tsx:643`).
  - Fixed a real runtime bug in `Databases.tsx` SQL Console tab
    (`stats.length > 0` → `Array.isArray(stats?.tables) && stats.tables.length > 0`).
  - Removed orphaned `declare global { Window.Terminal }` from `BackupsPage.tsx`
    and added proper typed `XtermInstance`/`FitAddonInstance` in `TerminalPage.tsx`.
- **Verification (all green):** `cargo fmt --check` ✓ ·
  `cargo clippy --locked --all-targets -- -D warnings` ✓ ·
  `cargo test --locked` **184/184 passed** ✓ ·
  `npm --prefix carbon-ui test` **3 files / 7 passed** ✓ ·
  `npm --prefix carbon-ui run build` ✓ ·
  `route_inventory.py --check-contract` ✓ ·
  `check_boundaries.py --update` ✓.

---

## 2026-12-29 — Session 12 (zero feature static globals + split 5 largest UI pages)

- **Moved `deploys/pipelines.rs::LIVE` into `AppState` & `McpState`:**
  Added `LiveBuildStore` (`Arc<Mutex<HashMap<String, LiveBuild>>>`) shared between
  the HTTP/SSE/webhook deploy routes and MCP `trigger_deploy`.
  `feature_static_globals` is now **0** (down from 19).
- **Split all 5 largest UI pages under 700 LOC:**
  - `Sites.tsx`: 851 → **658 LOC** (`features/sites/{WordPressPanel,CertsPanel}.tsx`)
  - `Containers.tsx`: 754 → **673 LOC** (`features/containers/ContainerModals.tsx`)
  - `Agents.tsx`: 730 → **569 LOC** (`features/agents/AgentSnippets.tsx`)
  - `ProjectsPage.tsx`: 704 → **538 LOC** (`features/deploys/DeployModals.tsx`)
  - `DomainsPage.tsx`: 701 → **581 LOC** (`features/domains/DomainModals.tsx`)
- **Verification (all green):** `cargo fmt` ✓ · clippy `-D warnings` ✓ ·
  `cargo test --locked` **184/184 passed** ✓ · `npm test` **7/7 passed** ✓ ·
  `npm run build` ✓ · `route_inventory.py --check-contract` ✓ ·
  `check_boundaries.py --update` ✓.
