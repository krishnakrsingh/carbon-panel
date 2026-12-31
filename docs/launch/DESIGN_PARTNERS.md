# Carbon Panel — Design Partner Program

*Last updated: 2026-12-31. This is a working program doc; the program is
pre-launch alongside Phase 4 distribution (see [`docs/ROADMAP.md`](../ROADMAP.md)).*

> **The goal:** make "give your AI agent a safe server" work on a real
> operator's real box — not just in CI and WSL. Design partners get
> white-glove setup and a direct line to the builder; in return we get honest
> usage data, a run of the golden path, and four weeks of structured feedback.

---

## 1. Who this is for

The target partner is a **vibecoder / indie builder / small-team developer**
who fits most of these:

- Owns a **cheap Ubuntu VPS** (Hetzner, DigitalOcean, Vultr, Linode, OVH, …)
  running **Ubuntu 22.04 or 24.04 LTS**, with root or sudo.
- Has **at least one live app** (or one about to launch) on that box — a
  Node/Next.js service + Postgres, a static site behind Nginx, or a
  Dockerfile-based app — and uses a coding agent (**Claude Code, Codex,
  OpenCode, Cursor**, …) to build and deploy it.
- Is uncomfortable giving that agent an unrestricted SSH key or raw root,
  but still wants the agent to *do* real deployment work.
- Can spend ~30 minutes on a kickoff call, run one guided validation, and
  send short weekly feedback for four weeks.

You do **not** need to be a security expert or a Linux admin. If the golden
path fails on your box, that is exactly the kind of result this program is
for — please report it (use the
[golden-path bug template](../../.github/ISSUE_TEMPLATE/golden_path_bug.yml)).

**Less ideal for the first cohort:** multi-tenant hosting providers,
Kubernetes clusters, teams that need SSO/RBAC today, or anyone expecting a
full Coolify/Dokploy feature set. Carbon's scope is deliberately narrow (see
the non-goals in [`docs/PRODUCT.md`](../PRODUCT.md)).

---

## 2. What partners get

- **White-glove install and pairing** on your VPS: we run
  [`packaging/install.sh`](../../packaging/install.sh) together, choose a safe
  bind/tunnel setup, and pair your agent with a least-privilege
  `launchpad` token.
- **A direct feedback channel** with the maintainer (the exact channel —
  GitHub issue thread, a shared chat, or office-hours call — is agreed at
  kickoff; the repository's public issue tracker remains the system of record
  for bugs).
- **Priority triage of blockers** you hit during the four weeks, and early
  access to release builds (including the new checksummed/cosign-signed
  artifacts from
  [`.github/workflows/release.yml`](../../.github/workflows/release.yml) once the
  first tagged release ships).
- **Influence over the roadmap:** partner findings are appended to the
  learnings table below and feed [`docs/ROADMAP.md`](../ROADMAP.md) and
  [`docs/ROADMAP.md`](../ROADMAP.md).
- Optional **public credit** (name/handle) if you want it; your apps, domains,
  IPs and data stay private by default.
- Carbon itself is MIT-licensed and free to use; the program is a
  **feedback exchange**, not a paid engagement.

---

## 3. What we ask of you

1. **One 30-minute kickoff call** — your setup, the apps you care about,
   your risk tolerance (which actions must always ask first), and how you
   prefer to give feedback.
2. **Run the golden path once** with support:
   - on a disposable/test VPS, run
     [`scripts/vps_golden_path.py`](../../scripts/vps_golden_path.py)
     (public mode, real TLS) or
     [`scripts/remote_golden_path.py`](../../scripts/remote_golden_path.py)
     against an existing box;
   - on a workstation/WSL2, use
     [`scripts/demo_wsl.sh`](../../scripts/demo_wsl.sh)
     (`--local --pebble`) as the fast reference run.
   Share the redacted result so we can record it in
   [`docs/VERIFICATION.md`](../VERIFICATION.md).
3. **Use Carbon for real (or realistic) agent work for ~4 weeks** — deploy
   an app, trigger backups/restores, exercise approvals and undo.
4. **Send one short feedback note per week** using the template in §5 (async
   is fine; we can also do a 15-minute weekly call if easier).
5. **Report honestly**, including what is confusing, slow, scary, or missing.
   Do not soften failures — a reproducible bug report is the most valuable
   output.
6. **Respect the safety rules:** do not paste secrets, live tokens, private
   keys, customer data, or unredacted logs into public issues. Real
   vulnerabilities go through
   [private reporting](https://github.com/krishnakrsingh/carbon-panel/security/advisories/new),
   not a public issue.

**Time commitment:** ~30 min kickoff + ~30–45 min golden-path run + ~15 min/week
for four weeks (about 2 hours total, excluding your normal usage).

---

## 4. Onboarding checklist

### Before the kickoff (partner)

- [ ] Confirm you have an Ubuntu 22.04/24.04 VPS (or a WSL2 Ubuntu 24.04 box
      for the local/Pebble path) with sudo/root.
- [ ] Note the app(s) you want Carbon to manage and how they run today
      (Docker Compose, systemd, bare process, …).
- [ ] Make sure you can reach the box (SSH key/password) and that ports
      **80/443** are free if you want real TLS; otherwise plan to use a
      test domain or the Pebble path.
- [ ] Have a coding-agent CLI installed or know which one you will use
      (Claude Code, Codex, OpenCode, Cursor).

### Kickoff call (together)

- [ ] Agree on the **environment**: production box vs disposable test VPS
      (recommended for the first golden-path run).
- [ ] Run the installer or the local binary; verify `carbon version` and
      `GET /livez`.
- [ ] Choose access: loopback + SSH tunnel, or Cloudflare Tunnel + Access
      (do **not** expose the panel directly on `0.0.0.0:18080` without TLS
      and an allowlist).
- [ ] Set the admin password (12+ chars), enable TOTP if available, and
      confirm the bind address.
- [ ] Create a **launchpad** token for the agent with approvals enabled;
      complete pairing via the UI one-line setup command.
- [ ] Run the no-Docker smoke (`python3 scripts/golden_path.py`) and then the
      appropriate golden path; capture the result and server log.
- [ ] Walk through one **approval** and one **undo/backup** flow in the UI so
      the partner knows where the controls are.
- [ ] Agree on the feedback channel, weekly cadence, and whether anonymized
      learnings may be published (default: yes, fully anonymized).

### Week-by-week focus

| Week | Focus | Suggested activity |
| --- | --- | --- |
| 1 | Install & first deploy | Golden path + first real `launch_app` (or dry-run + approval) |
| 2 | Safety controls | Approvals, deny-list false positives, workspace root, pause switch |
| 3 | Data safety | Backups, `restore_db_backup`, undo snapshots, audit export/verify |
| 4 | Daily use & retention | Keep one app running under Carbon; upgrade path; would-you-rely-on-it score |

### Graduation

- [ ] Final feedback note + optional 30-minute retrospective.
- [ ] Decide: keep Carbon managing the app, or remove it (the installer keeps
      `/usr/local/bin/carbon.bak`; the golden path cleans its own resources).
- [ ] Opt-in decision for a public case study / quote.
- [ ] Any reproducible bug becomes a GitHub issue linked from the learnings
      table below.

---

## 5. Weekly feedback template

Copy this into the agreed channel or a private doc each week:

```markdown
## Carbon partner weekly note — Week N — <alias>

- Date: YYYY-MM-DD
- Environment: <provider / Ubuntu version / arch; WSL or public VPS>
- Carbon version / commit: <carbon version or git SHA>
- Agent client: <Claude Code / Codex / OpenCode / Cursor / other + version>
- App/stack this week: <e.g. Node 22 + Postgres 16, static site, Dockerfile>

### What I tried
1.
2.

### What worked
-

### What blocked or confused me
- Step / screen / tool:
- Expected:
- Actual:
- Repro / issue link (redacted logs):

### Safety experience
- Approvals: <too many / about right / too few; any scary prompt?>
- Audit trail: <could I find what the agent did?>
- Undo/backup: <did rollback/restore work? would I trust it?>

### Ratings (1–5)
- Install & pair:
- First deploy:
- Safety/control:
- Trust in rollback:
- Overall likelihood to keep using:

### One quote (optional, publishable with permission)
>

### Next week I plan to
-
```

When a note contains a reproducible defect, open the matching issue template
([golden-path bug](../../.github/ISSUE_TEMPLATE/golden_path_bug.yml) or
[safety feedback](../../.github/ISSUE_TEMPLATE/safety_issue.yml)) and put the
issue number in the learnings table.

---

## 6. Anonymized learnings

**Privacy rules before adding a row:**

- Use a partner **alias** (e.g. `partner-01`), never a name, domain, IP,
  email, repo URL, token or secret.
- Generalize infrastructure ("a European budget VPS provider", "a US
  provider") unless the provider name itself is useful and the partner agrees.
- Do not paste log lines containing hostnames, paths with usernames, or
  payloads with secrets; summarize and link the (redacted) issue instead.
- One row per **distinct learning**; a single weekly note may produce several
  rows.

**How to append a row:** after each weekly note, add one line to the table
below (newest at the bottom), keeping the column order. Use `—` for unknown
fields. Keep cells short; put detail in a linked issue or the weekly note.
Example row *format* (not real data):

```text
| 2026-01-07 | partner-01 | budget EU VPS / Ubuntu 24.04 / x86_64 | Node+Postgres | First launch hit a host-port conflict | Default Postgres port was busy; fallback worked but the warning was easy to miss | Usability | #123 | Open |
```

| Date | Alias | Environment (provider / OS / arch) | App / stack | Scenario | What we learned | Severity | Action / issue | Status |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
|  |  |  |  |  |  |  |  |  |
|  |  |  |  |  |  |  |  |  |
|  |  |  |  |  |  |  |  |  |
|  |  |  |  |  |  |  |  |  |
|  |  |  |  |  |  |  |  |  |
|  |  |  |  |  |  |  |  |  |
|  |  |  |  |  |  |  |  |  |
|  |  |  |  |  |  |  |  |  |
|  |  |  |  |  |  |  |  |  |
|  |  |  |  |  |  |  |  |  |

**Severity scale:** `blocker` (could not complete the goal) · `high`
(workaround required / safety concern) · `medium` (friction or confusion) ·
`low` (polish) · `positive` (something worked especially well).

**Status values:** `Open` · `Issue filed` · `In progress` · `Shipped` ·
`Won't fix (with rationale)` · `Needs more data`.

---

## 7. Applying

Open a GitHub issue on
<https://github.com/krishnakrsingh/carbon-panel/issues> using the **Golden-path
failure report** or **Feature request** template as the closest fit, prefix
the title with `[design-partner]`, and include:

- the kind of VPS/OS you run and the app stack,
- whether you can use a disposable test box for the first run,
- which agent client you use,
- what you most want Carbon to make safe.

Alternatively, use the maintainer contact listed on the GitHub repository
profile. We will reply with kickoff times and the pre-call checklist.
