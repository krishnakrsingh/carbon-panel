# I built a control plane that makes AI coding agents safe to run on a real VPS

*A launch-post draft for Carbon Panel. Replace the bracketed placeholders
before posting. The short social cut-down and title options are at the end.*

---

## The post

I keep watching the same thing happen: someone lets a coding agent
(Claude Code, Codex, OpenCode, Cursor) loose on a cheap Ubuntu VPS, because
that is where their side project actually runs. The agent writes the feature
in minutes — and it also has **root on the box**. There is no scope, no
"are you sure?", no audit trail, and usually no undo. One hallucinated
`rm -rf`, one bad migration, one over-broad firewall rule, and the weekend is
gone.

We happily give agents the keys to production and then hope. I wanted the
opposite: **give the agent a real server, but keep a human in control of the
dangerous parts.**

So I built **Carbon Panel** — a guardrailed control plane that puts an AI
agent on your Ubuntu server through **one MCP endpoint**, with scoped tokens,
in-turn approvals, a hard blocklist for catastrophic commands, encrypted
secrets, a hash-chained audit log, and one-call undo. It is a single Rust
binary with the React UI embedded and an embedded `redb` store — no sidecar
database, no Node runtime on the server, no Docker Compose of control-plane
services.

### The wedge: one prompt, full stack, then roll it back

The whole product is built around one "golden path":

> *"Deploy this Git repo with its Postgres database, HTTPS on a domain, and
> daily backups — then prove you can restore the data and roll the whole
> thing back."*

Through MCP, the agent calls `launch_app` and Carbon orchestrates the same
hardened domain logic the web console uses: clone and detect the stack, put
the app and a loopback-bound Postgres on a shared `carbon-apps` Docker
network, publish an Nginx vhost, issue an ACME certificate, schedule a
database backup, and record a **composite undo snapshot**. Then
`create_backup` → mutate → `restore_db_backup` proves the backup works, and
`undo_change` removes the app container, database container, volume, Nginx
site, backup policy and pipeline.

The agent never gets an SSH key. It gets a narrow token and a curated
`launchpad` tool preset (23 tools instead of the full 124), and the
operator keeps the console: **watch, approve, roll back.**

### The safety model: prevent, pause, recover

- **Prevent** — scoped tokens (`read` / `deploy` / `files` / `exec` /
  `admin`), per-token `workspace_root` confinement for shell commands, a
  hard deny-list checked *before* a shell spawns (`rm -rf /`, `mkfs`, raw
  disk writes, `/etc/{passwd,shadow,sudoers}` tampering, recursive system-dir
  `chmod`/`chown`, mass-kill variants), path guards on file tools, and a
  global pause switch that cuts all agent access.
- **Pause** — privileged calls block **inside the agent's turn** until you
  approve or deny in the UI. Approvals are bound to the exact tool and a
  digest of the full payload, with short-lived single-use grants. Denied and
  blocked attempts are audited too.
- **Recover** — composite undo for launches plus file/permission changes,
  recycle-bin deletes, database backup/restore (with a safety snapshot before
  restore), and a tamper-evident, hash-chained Activity log you can export and
  verify.

Secrets the panel stores (deploy env vars, Cloudflare/GitHub/tunnel tokens,
webhooks) are encrypted at rest with XChaCha20-Poly1305.

### Try it — five lines

On a fresh Ubuntu 22.04/24.04 box (or a WSL2 Ubuntu 24.04 shell):

```bash
# 1) Install the checksummed binary + systemd unit with baseline hardening (loopback-first).
#    Add CARBON_ADMIN_PASSWORD='<12+ chars>' to initialise headlessly, or finish
#    the web setup wizard on first boot.
curl -fsSL https://raw.githubusercontent.com/krishnakrsingh/carbon-panel/main/packaging/install.sh | sudo bash

# 2) Remote VPS? Forward the port:  ssh -L 18080:127.0.0.1:18080 root@<server>
#    Open http://127.0.0.1:18080, finish the wizard (or log in), then
#    Agents & MCP -> Generate pairing code, and run the printed command:
curl -fsSL "http://127.0.0.1:18080/mcp/setup.sh?code=PASTE_CODE" | bash

# 3) In Claude Code / OpenCode / Cursor, paste:
#    "Use Carbon to deploy this repo with Postgres, HTTPS and daily backups.
#     Preview with dry_run first, and wait for my approval before anything destructive."
```

Prefer a fully headless setup? Install with
`CARBON_ADMIN_PASSWORD='<12+ chars>'` (the installer runs `carbon init` for
you), then mint a token:

```bash
sudo carbon mcp-token create --name agent \
  --scopes read,deploy,exec,files --preset launchpad --require-approval
```

Then point any MCP Streamable-HTTP client at
`http://127.0.0.1:18080/mcp` with the shown `cbn_...` token (the running
server picks up CLI-minted tokens automatically). If you run the raw binary
without the installer, do `carbon init --user admin --password '<12+ chars>'
--bind 127.0.0.1:18080` followed by `carbon serve` first.

> **A note on `carbon pair`:** a one-word `carbon pair` CLI is on the roadmap
> ([`docs/ROADMAP.md`](../ROADMAP.md), Phase 3). It is **not a shipped command
> yet** — the `curl … /mcp/setup.sh?code=… | bash` line above is the working
> equivalent today: it exchanges the pairing code for a scoped token and
> merges the MCP config for the clients it detects (keeping a `.bak`).

### What is actually proven (and what isn't)

I would rather under-claim. Here is the honest scoreboard from
[`docs/ROADMAP.md`](../ROADMAP.md) and [`docs/VERIFICATION.md`](../VERIFICATION.md):

**Verified:**

- The full golden path is green on **WSL2 Ubuntu 24.04** with real Docker and
  Nginx: launch → Postgres on `carbon-apps` → Nginx → backup → mutate →
  restore → undo, with every container/volume/site/policy asserted removed.
- The real ACME HTTP-01 code path (account, order, challenge, certificate
  attach) is verified locally against **Pebble**, Let's Encrypt's own test CA.
- The no-Docker MCP smoke (`scripts/golden_path.py`) runs in CI: handshake,
  tool list, authenticated call, token revocation → 401.
- The safety controls above have unit/integration coverage (deny-list cases,
  workspace escape denial, audit-chain verification, secret sealing).

**Not yet verified — please don't read this as done:**

- A run on a **public VPS with real Let's Encrypt**, and the target of **14
  consecutive green nights**, are still pending. The code path is proven
  locally; public reachability and ACME rate-limit behavior are not.
- The panel currently runs as **root** (it needs the Docker socket, systemd,
  Nginx). Privilege separation and an OS-level exec sandbox are roadmap items,
  not current features. The deny-list and workspace root are defense-in-depth,
  **not a container sandbox**.
- **Signed releases:** a release workflow
  ([`.github/workflows/release.yml`](../../.github/workflows/release.yml)) now
  builds x86_64/arm64 binaries with SHA-256 checksums and **keyless cosign**
  signatures (`.sig`/`.pem`) plus a versioned tarball. Until the first `v*` tag
  actually runs it, treat signed published releases as "in progress"; the
  installer's auto fallback builds from source. I'll update this post when the
  first signed release ships.

### How it fits together

One Rust binary serves the REST API (`/api/*`), the Streamable-HTTP MCP
endpoint (`/mcp`), the embedded React UI and health probes; state lives in a
`0600` `redb` directory. Every MCP call passes authentication, scope/preset
checks, an optional approval gate, and the same domain handlers as the web
console. The full picture is in
[`docs/ARCHITECTURE.md`](../ARCHITECTURE.md), and the threat model + open gaps
are in [`docs/SECURITY.md`](../SECURITY.md).

### Why not just use Coolify / Dokploy / Portainer?

Those are good **human-clicked** hosting panels. Carbon isn't trying to match
their feature breadth. It solves a different problem: **an untrusted language
model operating real infrastructure**, with scoped agent tokens, in-turn
approvals, command guardrails, audit and undo as the primary design — not
bolted on.

### I'm looking for design partners

If you are a vibecoder / indie builder with a cheap Ubuntu VPS running a live
app (or one about to launch), I want to white-glove your first run. You get
help installing and pairing, a direct line to me, and your feedback shapes
the roadmap; I ask for a 30-minute call, one golden-path run, and a few
weekly notes for a month. Details and the (anonymized) learnings table:
[`docs/launch/DESIGN_PARTNERS.md`](DESIGN_PARTNERS.md).

The 60-second demo storyboard and the exact WSL commands are in
[`docs/launch/demo_60s.md`](demo_60s.md) (the recorded video link goes
here once it's cut).

Repo: <https://github.com/krishnakrsingh/carbon-panel>

---

## Short variants

**X / Bluesky (~280 chars):**

> I built Carbon Panel: a control plane that makes AI coding agents safe to
> run on a real Ubuntu VPS. One MCP endpoint, scoped tokens, in-turn
> approvals, a command kill-list, undo, and a hash-chained audit log.
> Golden path (deploy+DB+TLS+backup+rollback) green in WSL/Pebble; public VPS
> next. Looking for design partners.
> https://github.com/krishnakrsingh/carbon-panel

**Hacker News title options:**

1. *Show HN: Carbon Panel – Make AI coding agents safe to run on a real VPS*
2. *Show HN: An MCP control plane with approvals, undo and audit for AI agents on Linux*
3. *I built a guardrailed MCP server so agents can deploy to my VPS without root-in-the-LLM*

**Reddit title options (r/selfhosted, r/ClaudeAI, r/cursor):**

1. *I stopped pasting SSH keys into agents, so I built an MCP control plane with approvals + undo*
2. *Carbon Panel: a single-binary panel that lets Claude/Codex/OpenCode deploy to Ubuntu safely*

---

## Pre-post checklist (do not skip)

- [ ] First signed `v*` release exists **or** the post keeps the "signing in
      progress" wording above (do not flip it early).
- [ ] Public-VPS golden path run recorded in `docs/VERIFICATION.md` **or** the
      post keeps the WSL/Pebble-only claim.
- [ ] Demo video recorded from `docs/launch/demo_60s.md` and the link inserted.
- [ ] All links in this file resolve (docs/launch/DESIGN_PARTNERS.md,
      docs/ARCHITECTURE.md, docs/SECURITY.md, docs/launch/demo_60s.md).
- [ ] Replace `<...>` placeholders and confirm the install URL works from a
      clean Ubuntu host.
