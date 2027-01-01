# Security model

## Scope and trust assumptions

Carbon is a **single-operator** control plane for a host you own. The operator is trusted. AI agents are treated as **untrusted, potentially compromised** principals.

The default install runs the service as root with baseline systemd hardening, because it needs Docker socket, systemd, nginx and apt access (root-equivalent host access). That is a known limitation, not a design goal. An opt-in privilege-separation path exists (`carbon-hardened.service` + `carbon-priv-helper.service`, installed by `packaging/harden-privsep.sh`), but WAF/cron/apt mutations and Docker-group access still need migration before it can become the default - see Phase 2 of `docs/ROADMAP.md`.

## Threat model

| Threat | Mitigation today | Gap / roadmap |
| --- | --- | --- |
| Unauthenticated access to the panel | Loopback-first setup token, Argon2id, revocable server-side sessions, IP/CIDR allowlist, login rate limit, security headers/CSP, origin check on mutating requests | - |
| Stolen/leaked agent token | Scoped tokens, hashed at rest (SHA-256 of 256-bit random secret), display-only prefix, expiry, revocation, per-token rate limit (default 120 req/min), global pause switch | Token file is `0600` plaintext-hashed; no key rotation ceremony |
| Agent runs destructive commands | `exec`/`admin` **and `deploy`/`files`** scopes default to requiring approval; in-turn approval gate with single-use pass bound to token + tool + **full payload digest** + expiry; **container sandbox is ON by default** (`exec_sandbox.rs`: `--cap-drop ALL`, `no-new-privileges`, `--read-only` + `tmpfs /tmp`, `--network none`, `--user 65534:65534`, pids/mem caps, workspace-only bind mount) for both `run_command` and `start_job`; explicit `CARBON_MCP_EXEC_SANDBOX=host` opt-out logs a warning; hard deny-list (`blocked_reason`) acts as *secondary* defense-in-depth | Container sandbox is not a VM boundary against kernel exploits; `blocked_reason()` alone is bypassable and is never treated as the security boundary |
| Approval fatigue / blind approval | Display detail raised to 2000 chars with an explicit truncation marker while the digest still binds every byte; high-impact tools (`NO_LONG_GRANT`: exec/admin/file/deploy/db/dns/etc.) cannot be granted argument-independent 15-minute passes; approvals bind full commands, compose YAML (hash), env keys + hash, build commands, file patch hashes, route/tunnel targets | Operator UI review still required |
| Prompt injection via repo/tool output drives bad calls | Toolset/preset narrowing on **tools, resources and prompts**; approvals; activity audit; deny-list | No content-level defense; approval detail text should be reviewed by operator |
| Agent touches sensitive files | Path traversal + protected-path guards on write/delete/chmod; **read-side deny-list** for `/proc`, `/sys`, `/dev`, `/etc/shadow`, sudoers, `/root/.ssh|.aws|.gnupg|.docker|.kube`, `/etc/ssl/private`, `/etc/letsencrypt`, panel config dir, backup dir, applied to read/list/search/download/compress/share/export/patch; `chmod` rejects setuid/setgid/sticky; `bulk_delete` is recycle-bin recoverable; archive extraction rejects traversal and tar/zip symlink entries; backups only archive allowlisted roots | - |
| Secrets at rest leaked | State dir/files `0600`; passwords hashed; MCP tokens hashed; **deploy/pipeline/Cloudflare/GitHub/Tunnel/notification secrets sealed with XChaCha20-Poly1305** (`enc:v1:` format); container inspect env redaction broadened | Key file lives beside state; copying state without the key loses secrets; see "Secrets at rest" |
| Runaway process / resource exhaustion | Exec timeout, process-group kill, output cap, concurrency semaphore, per-token rate limit, cron timeout/input caps, start_job concurrency cap, MCP request rate limit; axum default body cap on JSON routes; default container sandbox applies memory (`CARBON_MCP_EXEC_SANDBOX_MEMORY`, 1 GiB) and pids (`CARBON_MCP_EXEC_SANDBOX_PIDS`, 256) caps to agent shell commands | Explicit `CARBON_MCP_EXEC_SANDBOX=host` opt-out has no cgroup/memory caps (bounded only by timeout/concurrency); panel/cron host processes are not cgroup-limited |
| Compromised panel process | Default `carbon.service` runs as root with baseline flags (`NoNewPrivileges`, `PrivateTmp`, `ProtectKernelTunables`, `ProtectKernelModules`, `ProtectControlGroups`, `RestrictSUIDSGID`); opt-in hardened mode adds an unprivileged `carbon` user with privileged Nginx/WAF/cron mutations delegated over a root-owned Unix socket (`/run/carbon/priv.sock`, `SO_PEERCRED`-verified) to `carbon-priv-helper.service` (replaces `sudo`, which `NoNewPrivileges=true` blocks) | Default install still runs as root until the operator runs `packaging/harden-privsep.sh`; even the hardened unit has `SupplementaryGroups=docker` (root-equivalent on Linux) and `ProtectSystem=full` rather than `strict`; `apt` actions not yet migrated to the helper |
| Large MCP attack surface | **Minimal default surface**: only `launchpad` (23) ∪ `observer` (18) = **34 unique tools** are active by default; extended catalog (124 total) requires explicit `CARBON_MCP_FULL_SURFACE=1`; REST `POST /api/mcp/tokens` defaults to `preset=launchpad` and scopes `["read", "deploy"]` (never `exec`/`admin`) | Full-surface mode still exposes all 124 tools when explicitly opted into |
| Lost/corrupt state | Atomic writes + fsync, `redb` authoritative store, best-effort JSON mirrors, installer config/state backups on upgrade (`/etc/carbon-panel/backups/`); **undo** covers file write/create/delete/move/chmod, DB restore and drop (pre-drop snapshot enforced), trash restore, Nginx config history, `launch_app` composite undo; undo step types include `RestoreContainerSpec` (non-secret recreate recipe) and `RestoreVolumeArchive` (validated tar/tar.gz under `<data-dir>/undo-volumes/`); every snapshot carries explicit `RollbackFidelity` (`complete` / `partial` / `irreversible`) | Container/volume snapshot steps are not captured automatically before every destructive container/volume mutation (operators/agents must record them explicitly); secret container env values are not stored in recreate recipes; backup/restore of panel state is manual (archive the config dir + `secret.key`) |
| Audit log tampering | Activity entries carry `seq`/`prev`/`hash` (SHA-256 chain, genesis = 64 zeros); `GET /api/activity/export` downloads the chain; `GET /api/activity/verify` recomputes and reports first break; log rotation continues the chain via `activity.log.1` | Tamper-evident, not external/anchor-signed; an attacker with root can rewrite the whole chain |
| SSRF via outbound fetch tools | Repo URL validation rejects loopback/link-local/private literal hosts and non-https/git schemes; branch names reject option/ref injection; Cloudflare Tunnel origin must be a loopback service (`localhost`/`127.0.0.1`/`[::1]`); allow_email validated | Other integrations (GitHub/Cloudflare API) use configured endpoints |

## MCP authorization pipeline

1. **Global pause**: `mcp::require_mcp_auth` rejects everything when the operator pause switch is set.
2. **Token verification**: bearer token must match an active (not revoked, not expired) token's hash; per-token sliding-window rate limit (default 120 req/min).
3. **Principal**: `McpAuth` carries scopes, `require_approval`, preset/toolsets, and identity into the tool call.
4. **Scope check**: `guard!`/`guard_tool!` verify the required scope (or `admin`) and that the tool is enabled by the token's preset/toolsets. Connection overrides can only narrow. Resources and prompts are filtered by the same profile. Corrected default scopes: `publish_app`/`rollback_deploy` → `deploy`; `set_exposure_mode`/`tunnel_bootstrap` → `admin`.
5. **Approval**: gated tools call `approval_gate!` when the token requires approval - creates a pending record, waits up to the configured window for an operator decision, and issues a single-use pass bound to token + tool + payload digest (10-minute TTL). Denials/expiry fail closed. `require_approval` defaults to `true` for `exec`, `admin`, `deploy`, and `files` scopes; read-only tokens stay frictionless.
6. **Execution**: tool calls the same domain handlers as the UI; `run_command` additionally goes through the bounded runner and deny-list.
7. **Audit**: mutating calls are appended to the hash-chained activity log with token name and detail. Denied calls (wrong toolset/preset, missing scope, approval denied/timeout, deny-list/workspace-root refusal) are recorded as `mcp.denied` with status `err`; operator decisions are recorded as `mcp.approval.approved` / `mcp.approval.denied`.

## Hard deny-listed commands

Refused before spawn, regardless of approval state, for `run_command`, `start_job`, and cron jobs (and deploy `build_command`). The list targets unrecoverable operations: deleting the filesystem root or critical system directories, formatting/raw-writing block devices, fork bombs, `dd` to block devices, recursive `chmod`/`chown` on `/` or top-level system directories, setuid/setgid modes on absolute paths, writes to `/etc/sudoers*`, `/etc/ld.so.preload`, `/etc/passwd`, `/etc/shadow`, `mknod`, mass-killing all processes or init, and host power-state commands. Per-token `workspace_root` additionally rejects any `cwd` that canonicalizes outside the configured directory, and every `files`-scope path tool (`list_directory`, `read_file`, `search_files`, `write_file`, `make_directory`, `move_path`, `delete_path`, `bulk_delete`, `chmod_path`, `compress_paths`, `extract_archive`, `patch_file`) requires absolute, traversal-free paths that resolve inside the same root (symlinks canonicalized, non-existent tails resolved through the deepest existing ancestor). With a root configured, omitted `list_directory`/`search_files` paths default to the root instead of the operator home. See `mcp/exec.rs::blocked_reason` / `cwd_within_workspace` / `path_within_workspace` and their unit tests. This is defense-in-depth, not a sandbox.

## Secrets at rest

- Encrypted fields use XChaCha20-Poly1305 (`chacha20poly1305`); stored format is `enc:v1:<hex(nonce || ciphertext || tag)>`.
- Master key: `CARBON_SECRET_KEY` (64 hex chars) if set, otherwise `<config-dir>/secret.key` (created on first use with mode `0600`).
- Sealed today: `config` (panel config), `github`, `github-app`, `cloudflare`, `deploys` (pipeline env vars and webhook secrets), `notifications` (webhook URLs/secrets), tunnel/API tokens. The API/UI still see plaintext values after unsealing (env values are redacted in listings).
- Legacy plaintext entries pass through on load; startup `migrate_at_rest()` re-seals existing state registries so old installs upgrade in place.
- **Operational note:** back up `secret.key` (or set `CARBON_SECRET_KEY`) together with the state directory. Moving state to a new host without the same key makes sealed fields unreadable; there is no automatic key rotation ceremony yet.

## Tamper-evident audit trail

- Every `ActivityEvent` has `seq`, `prev`, `hash`. The hash is SHA-256 over `carbon-activity-v1\n` + the JSON tuple `(seq, prev, ts, action, detail, status)`. Genesis `prev` is 64 zeros.
- Legacy unhashed entries are accepted only before the first chained entry (upgrade compatibility).
- `GET /api/activity/export` returns the chain for off-box archival; `GET /api/activity/verify` recomputes and reports the first broken entry. Rotation chains across `activity.log.1`.

## Phase 2 MCP tool review (124 tools)

A full read-through of all 124 MCP tools plus the handlers they call was completed. Findings fixed in this phase:

**P0 / high-impact**
- File read/list/search/download/compress/share/export now enforce the read-side deny-list; `patch_file` rejects protected/read-protected paths and oversized files/payloads; `compress_paths` validates sources; restore target paths are checked; `chmod` rejects special bits; `bulk_delete` keeps a 100-path cap and is now recycle-bin recoverable.
- Architecture/compose approvals now bind full content (hash + keys), not lengths; `start_job` and `batch_exec` approvals bind every full command; pipeline approvals bind `build_command` and branch; env values are fingerprint-bound.
- 26 previously unapproved mutating tools received approval gates (deploy/system/files/backup/container/tunnel/Cloudflare/GitHub/DB-user/runbook tools).
- `start_job` and cron now enforce the exec deny-list; `start_job` has a 30-minute wall-clock kill and max-4-running cap; `batch_exec` uses the shared exec semaphore; exec env rejects loader/PATH injection.
- Pipeline `build_command` is deny-listed and size-capped; repo URLs and branch names are validated everywhere (`detect_repo_url`, pipeline create/update, `launch_app` plan/execute).
- Resources and prompts are gated by the token's preset/toolset (e.g. an observer cannot read runbook/journal outside its profile).
- `inspect_container` env redaction expanded (`KEY`, `DSN`, `PASS`, `CONNECTION`, `WEBHOOK`, `DATABASE_URL`, `REDIS_URL`, `MONGO_URL`).
- Tunnel route publish refuses non-loopback origins and malformed `allow_email`; `detect_repo_stack` refuses private/loopback/metadata hosts.
- Zip extraction fails closed (`unzip -Z1` for names, `zipinfo` for symlink detection, 10k-entry cap); tar listing already rejected links/traversal.
- Redis ACL password/username validation blocks newline/space ACL injection.
- Backup targets no longer accept arbitrary absolute paths: only `config`, `compose`, `db:<container>:<db>`, or `/home`, `/var/www`, `/srv`, `/opt` (and never protected/read-protected paths).
- ACME HTTP-01 challenge files are written to a dedicated world-traversable webroot (`/var/lib/carbon/acme-webroot`, `0755` dirs / `0644` files) and every Nginx site exposes `/.well-known/acme-challenge/` from it. This avoids both Nginx 403s when the data dir is under mode-`0700` `/root` and any dependency on site-docroot traversal. The ACME contact is auto-provisioned as `admin@<domain>` only when none is configured.
- Public routes: login has a rate limiter, MCP has a per-token rate limiter and global pause, axum's default JSON body cap applies; no unauthenticated state-mutating route exists outside the explicitly public GitHub webhook/login/setup endpoints.

**Remaining / accepted risks**
- Default panel still runs as root. A privilege-separation foundation exists (`carbon-priv-helper`, broker, sudoers, hardened unit, `harden-privsep.sh`) and Nginx writes/reloads are delegated when non-root, but WAF include generation, `/etc/cron.d` install and apt actions still run in-process; migrate those before making the unprivileged unit the default.
- `run_command` and `start_job` run in the container sandbox by default (`CARBON_MCP_EXEC_SANDBOX=host` is an explicit opt-out that logs a warning); the sandbox is a container boundary, not a VM boundary, and relies on the host Docker daemon being healthy.
- Secrets key management/rotation is file-based; losing the key loses sealed values.
- Undo covers files, DB drops/restores, Nginx/Caddy vhost config, and `launch_app` cleanup; `RestoreContainerSpec` and `RestoreVolumeArchive` step types exist and restore manually-recorded snapshots, but destructive container/volume tools do not yet capture those snapshots automatically before every mutation.
- Audit chain is tamper-evident but not anchored off-box.
- Git clone of an allowed public host still makes outbound HTTPS connections by design.
- Reverse-proxy coexistence detects Nginx/Caddy/Apache; the Caddy adapter is unit-tested but not yet exercised against a live Caddy host in CI.

## Target safety moat (Phase 2)

What we are building toward, in three concentric controls (see `docs/ROADMAP.md`):

- **Prevent** - privilege separation (unprivileged `carbon` service + narrow privileged helper for Docker/systemd/nginx/apt), per-token workspace root on `run_command`, extended hard deny-list (block-device redirects, `chmod -R 777 /`, `kill -9 -1`, privilege escalation), optional container/namespace exec sandbox.
- **Pause** - in-turn operator approvals bound to token + tool + payload digest + expiry, exportable audit trail, logged denied/failed attempts, global kill switch.
- **Recover** - real undo: snapshot container definitions, named volumes, DB dumps, and nginx config before mutating deploy/DB/site operations; restore verified by an automated test in the nightly run.

## Reporting

Do not open public issues for vulnerabilities. Email the maintainer listed in the repository profile or use GitHub private vulnerability reporting. Include reproduction steps and impact; expect an acknowledgement within 72 hours.
