# Carbon Panel — 60-second demo script & storyboard

**Wedge:** *"Give your AI coding agent a safe server."*

This is a **storyboard for an edited ~60-second screen recording**, not a
single live 60-second run. The real golden path builds and deploys containers
and takes several minutes the first time; the video uses cuts, time-lapse and
two captures so every claim on screen is real.

The automated backbone is [`scripts/vps_golden_path.py`](../../scripts/vps_golden_path.py)
run in WSL2 with the Pebble ACME test CA — the exact same validator documented
in [`docs/VERIFICATION.md`](../VERIFICATION.md). A thin wrapper,
[`scripts/demo_wsl.sh`](../../scripts/demo_wsl.sh), runs it with the right flags.

> **Honesty rule for the recording:** the automated validator mints a token
> with `require_approval: false` so it can run unattended
> (`scripts/vps_golden_path.py:501`). It therefore does **not** click the
> approval gate. The approval/audit beat is recorded separately against a
> local server with an approval-required token (Track B). Do not edit the
> validator output to imply an approval happened in the automated run.

---

## 0. Pre-flight (do this once, before recording)

All commands are for **WSL2 Ubuntu 24.04** (the tested environment: Docker
29.x, Nginx 1.24, Python 3.12). The repo is assumed at
`/mnt/c/Users/<you>/Downloads/carbon-panel`; adjust `cd` as needed.

```bash
# 0.1 Enter the repo (WSL path of the Windows checkout)
cd /mnt/c/Users/krish/Downloads/carbon-panel

# 0.2 Build the UI FIRST. rust-embed bakes carbon-ui/dist into the binary
#     (carbon-server/src/app/static_ui.rs:8). No native Node in this WSL?
#     Use the Node 24 container (or build on Windows with Node 24).
docker run --rm -v "$PWD/carbon-ui":/ui -w /ui node:24 \
  bash -lc "npm ci && npm run build"
test -f carbon-ui/dist/index.html && echo "UI dist OK"

# 0.3 Build the Linux binary in the Rust bookworm container. Mount the whole
#     repo so the sibling ../carbon-ui/dist is visible to rust-embed.
docker run --rm -v "$PWD":/src -w /src/carbon-server \
  -e CARGO_TARGET_DIR=/src/carbon-server/target-linux \
  rust:1-bookworm cargo build --locked

# 0.4 Sanity: it is a Linux ELF and the no-Docker MCP smoke passes.
file carbon-server/target-linux/debug/carbon
python3 scripts/golden_path.py \
  --binary carbon-server/target-linux/debug/carbon
#   expected final line:  GOLDEN PATH OK

# 0.5 Warm the Docker image cache once (the recorded run is faster/smoother).
docker pull postgres:16-alpine
docker pull ghcr.io/letsencrypt/pebble:2.7.0
docker pull ghcr.io/letsencrypt/pebble-challtestsrv:2.7.0
```

> The full Pebble run also installs/uses host `nginx` and `docker`; the
> validator installs missing packages itself when run as root. If you prefer
> to pre-install: `sudo apt-get update && sudo apt-get install -y nginx docker.io`.

### Verify the full proof run before you record

```bash
# One command — wrapper adds --local --pebble --keep-log and locates the binary:
bash scripts/demo_wsl.sh

# …or invoke the validator directly with identical flags:
sudo python3 scripts/vps_golden_path.py \
  --binary carbon-server/target-linux/debug/carbon \
  --local --pebble --keep-log
```

A green run ends with:

```
VPS GOLDEN PATH OK (Pebble TLS)
```

and leaves the server log path on screen (`server log: /tmp/carbon-vps-golden-*/server.log`).

---

## 1. The two captures

| Track | What it shows | How |
| --- | --- | --- |
| **A — terminal proof** | Real `launch_app` → TLS → backup → mutate → restore → `undo_change` | `bash scripts/demo_wsl.sh` (record the terminal; speed up the build) |
| **B — operator console** | Install/start, **pair an agent**, the **approval gate**, and the **audit trail** | Persistent local server + browser at `http://localhost:18080` + an MCP client/agent |

The 60-second cut interleaves them. Track A is the evidence for the deploy /
backup / restore / undo beats; Track B is the evidence for pairing, approvals
and audit.

### Start a persistent server for Track B

Use a throwaway state directory (not the system install), as root:

```bash
cd /mnt/c/Users/krish/Downloads/carbon-panel
export CARBON_CONFIG_DIR=/opt/carbon-demo/config
export CARBON_DATA_DIR=/opt/carbon-demo/data
export CARBON_MCP_WORKSPACE=/opt/carbon-demo/workspace
mkdir -p "$CARBON_CONFIG_DIR" "$CARBON_DATA_DIR" "$CARBON_MCP_WORKSPACE"
B=carbon-server/target-linux/debug/carbon

"$B" init --user admin --password 'demo-pass-12345' --bind 127.0.0.1:18080
"$B" serve        # leave this running in this terminal pane
```

Open **http://localhost:18080** in the Windows browser (WSL2 forwards
localhost). Log in as `admin` / `demo-pass-12345`.

---

## 2. Exact commands for the live beats

### 0:00–0:10 — install / start / pair

The polished install one-liner (shown as a title card; the release workflow in
`.github/workflows/release.yml` is new, so a published signed release may not
exist yet — **do not show a fake download**):

```bash
curl -fsSL https://raw.githubusercontent.com/krishnakrsingh/carbon-panel/main/packaging/install.sh | sudo bash
```

For the recorded WSL demo, show the real local start instead:

```bash
carbon-server/target-linux/debug/carbon version
# carbon v3.0.0
```

Then in the UI: **Agents & MCP → Pairing → preset `launchpad` → Generate
pairing code**. Copy the printed command and run it in the terminal where your
agent CLI runs (it exchanges the 5-minute code for a scoped token and merges
the MCP config, keeping a `.bak`):

```bash
curl -fsSL "http://127.0.0.1:18080/mcp/setup.sh?code=PASTE_CODE" | bash
```

Manual fallback (the exact snippet the UI generates for Claude Code):

```bash
claude mcp add --transport http carbon http://127.0.0.1:18080/mcp \
  --header "Authorization: Bearer cbn_PASTE_TOKEN"
```

OpenCode uses the JSON snippet from the same screen
(`mcp.servers.carbon` with `type: "remote"` and the bearer header).

### 0:10–0:25 — the agent calls `launch_app`

Paste this prompt into the paired agent:

> Use the Carbon MCP server. Call `launch_app` for a small Node + Postgres
> app: repo `https://github.com/your-name/your-node-app.git`, branch `main`,
> name `demo`, domain `demo.carbon.test`, database `postgres`,
> `daily_backup: true`, `port: 3000`, `mode: direct`, `ssl: false`,
> `auto_dns: false`, `auto_webhook: false`. Do not run anything outside
> Carbon. If a call needs my approval, wait for me.

The agent emits the `launch_app` tool call. Note: a `dry_run: true` call
returns the plan **without** an approval prompt by design
(`carbon-server/src/features/mcp/tools.rs:1654-1659`); the **real** call is
what raises the gate. For the video, have the agent make the real call (the
gate blocks before any deploy work starts).

**No LLM/agent CLI installed?** Trigger the exact same gate with the repo's
own `McpClient` (reuses `scripts/golden_path.py`, no logic copied). Create an
**approval-required** token in **Agents & MCP → Tokens** first, copy it, then:

```bash
cd /mnt/c/Users/krish/Downloads/carbon-panel
TOKEN='cbn_PASTE_APPROVAL_REQUIRED_TOKEN'
python3 - "$TOKEN" <<'PY'
import sys, urllib.request
sys.path.insert(0, "scripts")
import golden_path as gp

mcp = gp.McpClient(urllib.request.build_opener(),
                   "http://127.0.0.1:18080", sys.argv[1])
mcp.initialize()
args = {
    "repo_url": "https://github.com/your-name/your-node-app.git",
    "branch": "main", "name": "demo", "domain": "demo.carbon.test",
    "database": "postgres", "ssl": False, "daily_backup": True,
    "backup_retention": 3, "port": 3000, "mode": "direct",
    "auto_dns": False, "auto_webhook": False, "dry_run": False,
}
print("launch_app sent — approve or deny in the browser (Agents & MCP).")
try:
    print(gp.tool_payload(mcp.call_tool("launch_app", args, timeout=300)))
except Exception as e:
    print("call ended:", e)
PY
```

### 0:25–0:40 — approval gate + audit

1. Switch to the browser → **Agents & MCP → Approval Requests**.
2. Show the pending `launch_app` card: tool name, full argument detail and
   the payload digest binding. Buttons: **Once**, **Allow 15m**, **Deny**.
3. For a clean, instant, safe result click **Deny** and show the agent receive
   the denial (fail-closed). For the hero cut, click **Once** and immediately
   cut to Track A's successful accelerated run.
4. Open **Activity** (nav: *Agent control → Activity*). Point at the chained
   entries: `mcp.approval.denied` / `mcp.approval.approved`, the `launch_app`
   record, and any `mcp.denied` entries. Mention the SHA-256 hash chain
   (`GET /api/activity/verify` verifies it).

### 0:40–0:52 — backup → mutate → restore

Use Track A footage of the validator's `[6/7]` block. The real lines to
capture (they are printed by `scripts/vps_golden_path.py:670-703`):

```
[6/7] backup -> mutate -> restore -> verify
  ok  DB backup created: golden-....sql.gz
  ok  database mutated after backup
  ok  restore_db_backup reports restored
  ok  restored data matches pre-backup state
```

Narration: *"Carbon takes a real Postgres dump, the agent mutates a row, then
`restore_db_backup` puts the data back — and the check proves the original
value returns."*

### 0:52–1:00 — undo

Use Track A's `[7/7]` block (`scripts/vps_golden_path.py:705-747`):

```
[7/7] undo_change rollback
  actions: removed container ...; removed volume ...; removed nginx site ...;
           removed backup policy ...; deleted deploy pipeline ...
  ok  undo removed app/DB containers
  ok  undo removed DB volume
  ok  undo removed nginx site
  ok  undo removed backup policy
  ok  undo deleted deploy pipeline
...
VPS GOLDEN PATH OK (Pebble TLS)
```

For a UI closing shot, open **Agents & MCP → Live Agent Sessions & Undo
Snapshots** and click **Undo** on a snapshot from a persistent run
(`AgentsPage.tsx` "Undo Snapshots"). End on the terminal banner or the
Activity chain.

---

## 3. Beat sheet (the 60-second cut)

| Time | Beat | On screen | Exact action / command | Narration (≈ words) |
| --- | --- | --- | --- | --- |
| 0:00–0:04 | Hook | Terminal + logo card | Title: *"Your agent has root on your VPS."* | "Your coding agent can write an app in minutes — and delete your server in seconds." |
| 0:04–0:10 | Install + pair | Terminal `carbon version`, then UI pairing modal | `carbon ... version`; **Agents & MCP → Generate pairing code**; run the `curl … /mcp/setup.sh?code=… \| bash` line | "One binary, one MCP endpoint. Pair the agent with a scoped, revocable token." |
| 0:10–0:18 | Agent prompt | Agent CLI | Paste the `launch_app` prompt (§2) | "One prompt: deploy this repo with Postgres, TLS and daily backups." |
| 0:18–0:25 | Tool call | Agent shows `launch_app`; cut to Approval Requests appearing | Agent emits the real `launch_app` call (or the Python trigger) | "The agent calls `launch_app` — but the privileged call does not run yet." |
| 0:25–0:34 | Approval gate | Browser approval card, payload + digest | Hover detail; click **Deny** (clean) or **Once** (then cut) | "It pauses in-turn. I see the exact command and payload, and one click allows or stops it." |
| 0:34–0:40 | Audit | Activity page | Scroll `mcp.approval.*`, `launch_app`, hash chain | "Every call, approval and denial is hash-chained into an audit trail." |
| 0:40–0:46 | Backup | Terminal `[6/7]` | Track A: `create_backup` line | "Before risky changes, a real database backup." |
| 0:46–0:52 | Restore | Terminal mutate/restore checks | Track A: `database mutated` → `restored data matches` | "The agent mutates the data; restore brings it back and the test proves it." |
| 0:52–0:57 | Undo | Terminal `[7/7]` actions | Track A: removed container/volume/site/policy | "One `undo_change` removes the app, database, volume, site and backup policy." |
| 0:57–1:00 | Close | `VPS GOLDEN PATH OK (Pebble TLS)` + repo URL | Hold banner; end card with GitHub + docs | "Give your agent a safe server. Carbon Panel — link in the notes." |

---

## 4. Recording instructions

### Option A — terminal-only with asciinema (easy, reproducible)

```bash
sudo apt-get install -y asciinema     # or: python3 -m pip install --user asciinema

# Record the automated backbone (the wrapper prints narrative headers):
asciinema rec --command "bash scripts/demo_wsl.sh" carbon-demo.cast

# Review / speed up playback:
asciinema play carbon-demo.cast

# Export to GIF/MP4 with agg (https://github.com/asciinema/agg):
agg --speed 4 --font-size 16 carbon-demo.cast carbon-demo.gif
```

Record the persistent-server commands in a second cast and splice in an
editor, or just capture the browser with OBS (Option C).

Alternative: **Terminalizer** (needs Node): `terminalizer record demo`,
`terminalizer render demo`.

### Option B — Windows Terminal + OBS (recommended for the full story)

1. Open **Windows Terminal** into **Ubuntu-24.04**, `cd` to the repo.
   Font size 16–18, dark theme, window ~120×32; hide the tab bar if possible.
2. Open the Windows browser at **http://localhost:18080** (WSL2 localhost
   forwarding). Use a clean browser profile, zoom ~110%, hide bookmarks.
3. **OBS Studio** (on Windows): sources = *Window Capture* (Windows Terminal)
   + *Window Capture* (browser) or a single *Display Capture*; canvas
   1920×1080, 30 fps. Record each track separately — do not try to run the
   whole golden path live in 60 seconds.
4. Run Track A once **before** recording to warm caches, then record it and
   speed the build/pull sections 4–8× in the editor.
5. Record Track B live: start the persistent server, pair, trigger the gate,
   click approve/deny, open Activity.
6. Edit to the beat sheet; add the narration as voice-over or captions. Keep
   terminal text readable on a phone (crop unused width, scale up).

### Narration capture

- Record voice separately (quiet room, phone mic close) and lay it over the
  edit; or record live and re-record unclear lines.
- Keep sentences short; the table's word counts target ~150 words total.

### Redaction & safety before publishing

- The validator uses a throwaway admin password and temp state — safe to show.
- **Pairing codes expire in 5 minutes**, but the resulting `cbn_...` token is
  live until revoked. After recording, revoke demo tokens in **Agents & MCP**
  (or `carbon mcp-token revoke`) and delete `/opt/carbon-demo`.
- Do not show real domains, public IPs, SSH keys, cookies, or production
  `.env` values. Use `demo.carbon.test` / `127.0.0.1` placeholders.
- The Pebble run is local-only; it never touches a public host.

---

## 5. What the video may and may not claim

**Safe to claim (all exercised by the commands above):**

- One binary with an embedded React UI; one MCP endpoint.
- Scoped launchpad token, pairing flow, in-turn approval gate, deny-list,
  hash-chained Activity audit.
- `launch_app` → Postgres on `carbon-apps` → Nginx → ACME HTTP-01 (Pebble) →
  backup → mutate → restore → `undo_change`, green in WSL2 Ubuntu 24.04 with
  real Docker + Nginx.

**Do NOT claim yet (see [`docs/ROADMAP.md`](../ROADMAP.md)):**

- "14 nights green on a public VPS" — the public-VPS/real-Let's-Encrypt gate
  is still pending; Pebble proves the ACME code path locally, not public
  reachability.
- "Signed releases are published" — the keyless-cosign release workflow is
  newly added; point to the workflow file, not a release badge, until a tag
  has actually shipped.
- That the automated golden path clicks approvals — it runs with
  `require_approval: false`; the approval footage is the separate Track B.
- That the panel is a sandbox — it still runs as root; privilege separation
  and an exec container sandbox are on the roadmap.
