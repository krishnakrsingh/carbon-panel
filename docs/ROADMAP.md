# Roadmap

Principle: **validation beats features.** Every phase ends with an observable, testable outcome — not a LOC metric.

## Phase 0 — Reset (done in v3.0)

- [x] Delete tracker/planning/ceremony docs; replace with product, roadmap, architecture, security, operations, development docs.
- [x] Fresh honest README; remove architecture-metric ratchets from CI.
- [x] Remove dead `TokenPolicy` code that was never wired; document only controls that are actually enforced.
- [x] Hard deny-list for catastrophic commands in MCP `run_command` (tested).
- [x] Add repeatable end-to-end binary test (`scripts/golden_path.py`) to CI.
- [x] Make the agent console the first item in the UI navigation.

## Phase 1 — Prove the golden path (4 weeks)

Outcome: an agent deploys a repo to a fresh Ubuntu VPS with DB + TLS + backups + rollback, reliably.

- [ ] Nightly CI job on a disposable Ubuntu 22.04 and 24.04 VPS (provision → install → init → pair token → launch → verify → rollback → destroy).
- [ ] Fix everything that job uncovers. No feature work until 14 consecutive green nights.
- [ ] Restrict templates to 3 golden-path stacks (Next.js/Node + Postgres, static site + Nginx/TLS, generic Dockerfile).
- [ ] `launch_app` dry-run output must be actionable and match what actually executes.
- [ ] Real Let's Encrypt HTTP-01 issued on a real domain (not Pebble) during the nightly run.
- [ ] Backup → destroy → restore proven in the nightly run.
- [ ] Rollback proven in the nightly run (container + DB + config).
- [ ] One-page verification log per release with dates and host details.

**Exit criteria:** 60-second demo video from a real VPS; zero manual steps outside install + pairing.

## Phase 2 — Safety moat (4 weeks)

Outcome: a compromised or hallucinating agent cannot trivially destroy the host, and an operator can undo what it does.

- [ ] **Privilege separation:** unprivileged `carbon` service + narrow privileged helper (or systemd-run/polkit-style operations) for Docker/systemd/nginx/apt actions. Remove `User=root` from the default unit where possible.
- [ ] **Exec sandboxing:** per-token workspace root enforced on `run_command`; deny-list extended with tests (redirects to block devices, `chmod -R 777 /`, `kill -9 -1`, privilege escalation patterns); optional container/namespace sandbox mode (`CARBON_MCP_EXEC_SANDBOX=container`).
- [ ] **Real undo:** snapshot container definition + named volumes + DB dump + nginx config before mutating deploy/DB/site operations; restore verified by an automated test.
- [ ] **Secrets at rest:** encrypt stored deploy/DB/Cloudflare/OAuth credentials with a key derived from an operator passphrase or key file; document rotation.
- [ ] **Approval hardening:** approvals bound to token + tool + payload digest + expiry (already partly in place); audit trail exportable; failed/denied attempts logged.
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
