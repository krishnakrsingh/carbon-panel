# Security model

## Scope and trust assumptions

Carbon is a **single-operator** control plane for a host you own. The operator is trusted. AI agents are treated as **untrusted, potentially compromised** principals.

Today the service runs with root-equivalent host access (Docker socket, systemd, nginx, apt). That is a known limitation, not a design goal — privilege separation is the top item of Phase 2 in `docs/ROADMAP.md`.

## Threat model

| Threat | Mitigation today | Gap / roadmap |
| --- | --- | --- |
| Unauthenticated access to the panel | Loopback-first setup token, Argon2id, revocable server-side sessions, IP/CIDR allowlist, security headers/CSP, origin check on mutating requests | — |
| Stolen/leaked agent token | Scoped tokens, hashed at rest (SHA-256 of 256-bit random secret), display-only prefix, expiry, revocation, per-token rate limit, global pause switch | Token file is `0600` plaintext-hashed; no key rotation ceremony |
| Agent runs destructive commands | `exec`/`admin` scopes default to requiring approval; in-turn approval gate with payload-digest-bound single-use pass; hard deny-list for catastrophic commands (incl. privilege-escalation writes, setuid on absolute paths, system-dir recursive chmod/chown, forced kill variants); optional per-token `workspace_root` confines working directories (symlink-canonicalized); bounded timeout/output/concurrency; denied attempts logged to activity | `run_command` is still a root shell after approval; workspace root confines cwd but does not mount-isolate the filesystem; no OS-level sandbox yet |
| Prompt injection via repo/tool output drives bad calls | Toolset narrowing, approvals, activity audit, deny-list | No content-level defense; approval detail text should be reviewed by operator |
| Agent touches sensitive files | Path traversal checks and protected-path guards in file handlers; write-only `.env` semantics | Verify every file-handling tool in the Phase 2 security review |
| Secrets at rest leaked | State dir/files `0600`; passwords hashed; MCP tokens hashed | Deploy/DB/cloud credentials are not encrypted at rest yet |
| Runaway process / resource exhaustion | Exec timeout, process-group kill, output cap, concurrency semaphore, per-token rate limit | No cgroup/memory limits; no container sandbox for exec |
| Compromised panel process | systemd hardening flags (`NoNewPrivileges`, `PrivateTmp`, `Protect*`) | Service runs as root; needs privilege separation |
| Lost/corrupt state | Atomic writes + fsync, `redb` authoritative store, best-effort JSON mirrors, config backups on install; `launch_app` undo removes app/DB containers, DB volume, site, policy, DNS/webhook/tunnel entries and pipeline; DB backups are restorable via `restore_db_backup` (approval-gated, snapshots current DB first) | Undo does not snapshot DB contents or images; backup/restore of panel state not automated |

## MCP authorization pipeline

1. **Global pause**: `mcp::require_mcp_auth` rejects everything when the operator pause switch is set.
2. **Token verification**: bearer token must match an active (not revoked, not expired) token's hash; per-token sliding-window rate limit (default 120 req/min).
3. **Principal**: `McpAuth` carries scopes, `require_approval`, preset/toolsets, and identity into the tool call.
4. **Scope check**: `guard!`/`guard_tool!` verify the required scope (or `admin`) and that the tool is enabled by the token's preset/toolsets. Connection overrides can only narrow.
5. **Approval**: gated tools call `approval_gate!` when the token requires approval — creates a pending record, waits up to the configured window for an operator decision, and issues a single-use pass bound to token + tool + payload digest (10-minute TTL). Denials/expiry fail closed.
6. **Execution**: tool calls the same domain handlers as the UI; `run_command` additionally goes through the bounded runner and deny-list.
7. **Audit**: mutating calls are appended to the activity log with token name and detail. Denied calls (wrong toolset/preset, missing scope, approval denied/timeout, deny-list/workspace-root refusal) are recorded as `mcp.denied` with status `err`; operator decisions are recorded as `mcp.approval.approved` / `mcp.approval.denied`.

## Hard deny-listed commands (MCP `run_command`)

Refused before spawn, regardless of approval state. The list targets unrecoverable operations: deleting the filesystem root or critical system directories, formatting/raw-writing block devices, fork bombs, `dd` to block devices, recursive `chmod`/`chown` on `/` or top-level system directories, setuid/setgid modes on absolute paths, writes to `/etc/sudoers*`, `/etc/ld.so.preload`, `/etc/passwd`, `/etc/shadow`, `mknod`, mass-killing all processes or init, and host power-state commands. Per-token `workspace_root` additionally rejects any `cwd` that canonicalizes outside the configured directory. See `mcp/exec.rs::blocked_reason` / `cwd_within_workspace` and their unit tests. This is defense-in-depth, not a sandbox.

## Target safety moat (Phase 2)

What we are building toward, in three concentric controls (see `docs/STATUS.md` and `docs/ROADMAP.md`):

- **Prevent** - privilege separation (unprivileged `carbon` service + narrow privileged helper for Docker/systemd/nginx/apt), per-token workspace root on `run_command`, extended hard deny-list (block-device redirects, `chmod -R 777 /`, `kill -9 -1`, privilege escalation), optional container/namespace exec sandbox.
- **Pause** - in-turn operator approvals bound to token + tool + payload digest + expiry, exportable audit trail, logged denied/failed attempts, global kill switch.
- **Recover** - real undo: snapshot container definitions, named volumes, DB dumps, and nginx config before mutating deploy/DB/site operations; restore verified by an automated test in the nightly run. Today's structural undo (`launch_app` removes containers/volume/site/policy/pipeline) and `restore_db_backup` are the first pieces of this, not the whole thing.

## Reporting

Do not open public issues for vulnerabilities. Email the maintainer listed in the repository profile or use GitHub private vulnerability reporting. Include reproduction steps and impact; expect an acknowledgement within 72 hours.
