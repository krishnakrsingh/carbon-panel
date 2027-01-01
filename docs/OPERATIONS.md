# Operations

## Install (Ubuntu 22.04 / 24.04, x86_64 or arm64)

```bash
curl -fsSL https://raw.githubusercontent.com/krishnakrsingh/carbon-panel/main/packaging/install.sh | sudo bash
```

What the installer does:

1. **Preflight:** checks Ubuntu 22.04/24.04 (override only with `CARBON_ALLOW_NON_UBUNTU=1`), detects an existing install, and inspects `:80/:443` listeners. If Caddy/Apache already owns those ports it does **not** install or start Nginx; if Nginx already serves them it reuses it. It also warns if `:18080` is already in use.
2. **Fetch + verify:** downloads the arch-matched binary from the pinned/latest GitHub release, verifies its SHA-256 (missing checksum fails), and optionally verifies keyless cosign `.sig`/`.pem` (`CARBON_VERIFY_COSIGN=1`) or a minisign signature (`CARBON_MINISIGN_PUBKEY`, older releases). `CARBON_INSTALL_MODE=release` fails closed; the default `auto` falls back to a source build of the matching tag (or `main`) if no release asset exists, installing Node 22.22+/24.15+ and Rust as needed — warn: a source build takes 20-40 minutes and needs ~2 GiB RAM / ~5 GiB disk.
3. **Install:** stages the new binary and atomically renames it over `/usr/local/bin/carbon`, keeping the previous binary as `/usr/local/bin/carbon.bak` for rollback.
4. **Dependencies:** installs missing `docker.io`, `nginx` (unless another proxy owns `:80/:443`), `git`, `curl`, `openssl` via apt; `CARBON_SKIP_DEPS=1` skips this.
5. **Unit + state:** installs `packaging/carbon.service`, briefly stops an existing `carbon.service`, and on upgrade copies `config.json` and `state.redb` to `/etc/carbon-panel/backups/*.bak-<timestamp>`. First run with `CARBON_ADMIN_PASSWORD` (or `CARBON_ADMIN_PASSWORD_FILE`) runs `carbon init --password-stdin`; without it the panel starts in loopback-only setup mode. `CARBON_BIND` and `CARBON_PUBLIC_URL` are honoured on first init.
6. **Start + probe:** starts/restarts `carbon.service` and polls `/livez` on the configured bind (wildcard binds are probed on loopback). If a failed upgrade stopped a running service, the exit trap restarts it.

## First run

Default config dir: `/etc/carbon-panel` (`0600` files). Without credentials Carbon binds `127.0.0.1:18080` and prints a one-time setup token to the journal.

```bash
ssh -L 18080:127.0.0.1:18080 <user>@<server>
sudo journalctl -u carbon | grep 'setup token'
```

Headless init (prefer `--password-stdin` so the password is not in argv/history):

```bash
printf '%s' 'a-12+-char-password' | sudo carbon init --user admin --password-stdin --bind 127.0.0.1:18080
# optional: set the reachable public origin used by pairing commands/webhooks
sudo carbon init --user admin --password-stdin --bind 127.0.0.1:18080 --public-url https://panel.example.com
sudo systemctl restart carbon
```

Other CLI commands:

```bash
carbon version
carbon reset-password --password 'new-12+-char-password'
carbon set-public-url --url https://panel.example.com   # or --clear
carbon mcp-token create --name agent --scopes read,deploy --preset launchpad
carbon mcp-token list
carbon mcp-token revoke --id <id>
```

## Configuration (environment)

| Variable | Default | Purpose |
| --- | --- | --- |
| `CARBON_BIND` | `127.0.0.1:18080` (first run) / saved config | Listen address. |
| `CARBON_CONFIG_DIR` | `/etc/carbon-panel` | State dir (config, tokens, approvals, redb). |
| `CARBON_DATA_DIR` | `$HOME/server-data` | Deploy stacks, sites, backups. |
| `CARBON_COOKIE_SECURE` | auto | Force `Secure` cookies behind a TLS proxy. |
| `CARBON_TRUSTED_PROXIES` | none | Comma-separated IPs/CIDRs allowed to set forwarded headers. |
| `CARBON_MCP_WORKSPACE` | `$HOME` / `/root` / `/srv` / `/opt` | Default cwd for agent `run_command`. |
| `CARBON_MCP_EXEC_TIMEOUT` | `300` | Default per-command timeout (seconds). |
| `CARBON_MCP_EXEC_MAX_TIMEOUT` | `1800` | Max caller-supplied timeout. |
| `CARBON_MCP_EXEC_MAX_OUTPUT` | `1048576` | Captured bytes per stream. |
| `CARBON_MCP_EXEC_CONCURRENCY` | `4` | Concurrent shell commands. |
| `CARBON_MCP_RATE_LIMIT` | `120` | Requests/minute per token (0 disables). |
| `CARBON_SECRET_KEY` | generated file `<config-dir>/secret.key` (`0600`) | 64-hex key used to seal stored secrets (deploy env vars, Cloudflare/GitHub/tunnel credentials, webhooks) with XChaCha20-Poly1305. |
| `CARBON_ACME_WEBROOT` | `/var/lib/carbon/acme-webroot` | Directory Nginx serves `/.well-known/acme-challenge/` from for HTTP-01. Must be readable/traversable by the Nginx user; Carbon manages `0755`/`0644` permissions. Override only if you also change the generated vhost root. |
| `CARBON_ACME_DIRECTORY` | Let's Encrypt production | ACME directory URL override (used by the Pebble local test CA; not for normal operation). |
| `CARBON_MCP_EXEC_SANDBOX` | unset (`container`) | Agent shell commands (`run_command`, `start_job`) run inside a locked-down ephemeral Docker container by default: `--cap-drop ALL`, `no-new-privileges`, `--read-only` + tmpfs `/tmp`, `--network none`, `--user 65534:65534`, pids/mem caps, workspace-only bind mount. Only an explicit `host` (also `unsafe-host`/`none`/`0`/`false`) opts out and logs a warning on every run. |
| `CARBON_MCP_EXEC_SANDBOX_ROOT` / `CARBON_MCP_WORKSPACE` | unset | Root directory bind-mounted into the sandbox. `run_command` uses the token's `workspace_root`, else `CARBON_MCP_EXEC_SANDBOX_ROOT`, else `CARBON_MCP_WORKSPACE`; `start_job` background jobs read only `CARBON_MCP_EXEC_SANDBOX_ROOT` / `CARBON_MCP_WORKSPACE`. Without a root the sandbox fails closed ("container sandbox requires ..."). The default host cwd (`$HOME`, `/root`, `/srv`, `/opt`) is **not** implicitly mounted. |
| `CARBON_MCP_EXEC_SANDBOX_IMAGE` | `ubuntu:24.04` | Image used by the exec sandbox. |
| `CARBON_MCP_EXEC_SANDBOX_NETWORK` | `none` | Container network mode (`none` prevents exfiltration/SSRF; override only if the command truly needs network). |
| `CARBON_MCP_EXEC_SANDBOX_USER` | `65534:65534` | UID:GID inside the sandbox container. |
| `CARBON_MCP_EXEC_SANDBOX_MEMORY` / `CARBON_MCP_EXEC_SANDBOX_PIDS` | `1073741824` / `256` | Sandbox memory (bytes) and pids limits. |
| `CARBON_MCP_FULL_SURFACE` | unset | Set `1` to expose the extended 124-tool catalog. Default surface is only `launchpad` (23) + `observer` (18) = 34 unique tools. |
| `CARBON_PRIV_HELPER` | `/usr/local/libexec/carbon-priv-helper` | Root helper used by the optional unprivileged `carbon` service for Nginx writes/reload. |
| `CARBON_CADDY_SITES_DIR` / `CARBON_CADDYFILE` | `/etc/caddy/sites.d`, `/etc/caddy/Caddyfile` | Caddy coexistence adapter paths (used when Caddy owns :80/:443). |
| `CARBON_ALLOW_LOCAL_REPO_HOSTS` | unset | **Test-only.** Set `1` to let the golden-path runner clone its loopback fixture repo. Never set in production. |
| `CARBON_ALLOW_NON_UBUNTU` | unset | Set `1` to install on other Debian-family hosts. |

Systemd environment file: `/etc/carbon-panel/carbon.env`.

`CARBON_ALLOW_LOCAL_REPO_HOSTS=1` is a **test-only** escape hatch that lets the WSL golden-path runner clone its loopback fixture repo (`https://127.0.0.1:<port>`); never set it in production.

**Secret-key operations:** back up `<config-dir>/secret.key` (or set `CARBON_SECRET_KEY` in `carbon.env`) together with `/etc/carbon-panel` and the state database. Stored secret fields are `enc:v1:` sealed; restoring state onto a new host without the same key makes those fields unreadable (startup migration only seals legacy plaintext and does not recover a wrong key). Rotating the key is manual: unseal with the old key, write the new key, restart/rewrite state (no automatic rotation ceremony yet).

## Pairing an agent

1. In the panel, open **Agents & MCP** and the pairing tab.
2. Choose client + preset (`launchpad` by default), optionally set a workspace root (e.g. `/srv/my-app`), and generate a one-time code (5-minute TTL). The workspace root is attached to the token created at exchange time and confines its `files`-scope paths as well as shell working directories; the default container sandbox also fails closed for shell commands until a root (token or `CARBON_MCP_EXEC_SANDBOX_ROOT`/`CARBON_MCP_WORKSPACE`) is set.
3. Run the printed command on the machine where your agent runs; it exchanges the code for a scoped token and writes the client's MCP config (with a `.bak` of the existing file).

**Reachable address:** pairing commands and the exchange endpoint use the configured `public_url` when set (`https://panel.example.com`, set via the setup API/wizard, Settings panel domain, `CARBON_PUBLIC_URL` on init, or `carbon set-public-url --url ...`). Without it they fall back to the request `Host`/`X-Forwarded-Proto`, which behind an SSH tunnel is `127.0.0.1:18080` and will not work on another machine. The API returns `public_url_configured` and the UI warns when the generated command is loopback-only.

Manual fallback: mint a token via CLI/UI and point the client at `https://<your-panel-host>/mcp` with `Authorization: Bearer cbn_...`. Put the panel behind HTTPS (Cloudflare Tunnel or Nginx + Let's Encrypt) before exposing `/mcp` to the internet.

## Upgrades, rollback, backups, uninstall

- **Upgrade:** re-run the installer (same command, or `sudo bash install.sh v3.0.0` for a pinned release). It verifies the new binary, keeps the old one as `/usr/local/bin/carbon.bak`, stops `carbon.service`, copies `/etc/carbon-panel/config.json` and `state.redb` into `/etc/carbon-panel/backups/*.bak-<timestamp>`, keeps existing config, restarts the service and probes `/livez`. Re-running the installer is idempotent for config and unit files.
- **Rollback binary:** `sudo cp /usr/local/bin/carbon.bak /usr/local/bin/carbon && sudo systemctl restart carbon`. If a release upgrade fails partway before restarting, the installer's exit trap restarts the previous service.
- **Back up state:** archive `/etc/carbon-panel/` **including `secret.key`** (or set `CARBON_SECRET_KEY`) and `/var/lib/carbon` (or your `CARBON_DATA_DIR`). Copying state without the key makes sealed fields unreadable. `state.redb` is the authoritative store; `config.json` is a mirror.
- **Public URL:** `sudo carbon set-public-url --url https://panel.example.com` (or `--clear`), then restart `carbon.service` if it is running.
- **Uninstall:** `sudo bash packaging/uninstall.sh` (prompts; `--yes` skips, `--purge` also removes `/etc/carbon-panel` and `/var/lib/carbon`). It removes the Carbon service/binary/helper but leaves containers, volumes, Nginx sites and databases created through the panel untouched.
- **Installer smoke test (Linux root):** `sudo bash scripts/install_smoke.sh <linux-carbon-binary>` serves a fake local release, runs the installer in strict release mode, checks init/upgrade backups and `set-public-url`. It runs in CI as the `installer-smoke` job.

## Golden-path verification

Four ways to validate end-to-end (plus the installer smoke test above):

**1. Any machine / CI (`scripts/golden_path.py`, no Docker):** boots the compiled binary against a temp config dir, runs init, logs in, mints a scoped token, speaks MCP (`initialize` → `tools/list` → `tools/call whoami`), revokes the token and asserts 401.

```bash
cd carbon-server && cargo build --locked && cd ..
python3 scripts/golden_path.py
```

**2. Disposable real Ubuntu VPS (`scripts/vps_golden_path.py`, root, Docker + Nginx):** boots the binary, mints a `launchpad` token, serves a fixture Node app over HTTPS, calls `launch_app` (build → Postgres on the shared `carbon-apps` network → Nginx → real Let's Encrypt HTTP-01 → daily backup policy → undo snapshot), verifies HTTPS + DB reachability, creates a DB backup, mutates the DB, restores from the backup, verifies the data, then runs `undo_change` and asserts containers/volume/site/policy/pipeline are gone.

```bash
# on a fresh Ubuntu 22.04/24.04 host as root
sudo python3 scripts/vps_golden_path.py --binary /opt/carbon/carbon
# or point at an existing DNS name instead of <ip-dashed>.sslip.io:
sudo python3 scripts/vps_golden_path.py --binary /opt/carbon/carbon --domain app.example.com
```

**3. Full TLS locally with Pebble (`--local --pebble`, WSL/dev box):** runs the exact ACME HTTP-01 code path against [Pebble](https://github.com/letsencrypt/pebble) (Let's Encrypt's test CA) in Docker, no public IP or domain needed. The script starts Pebble + `pebble-challtestsrv` (DNS resolves the test name to `127.0.0.1`), points Carbon at the local ACME directory with a trusted CA bundle, and verifies the issued chain with `openssl s_client`.

```bash
# inside WSL2 Ubuntu with Docker + Nginx, from the repo root
python3 scripts/vps_golden_path.py \
  --binary carbon-server/target-linux/debug/carbon --local --pebble
```

**4. Any existing VPS over SSH (`scripts/remote_golden_path.py`):** provider-neutral — it uploads a Linux binary and the validators to any Ubuntu 22.04/24.04 box (the cheap KVM VPS an operator actually buys) and runs check #2 in public mode. Key/agent auth or password via `sshpass`; prints a preflight report and asks for typed confirmation unless `--yes`.

```bash
export CARBON_VPS_PASSWORD='...'          # or use --ssh-key ~/.ssh/id_ed25519
python3 scripts/remote_golden_path.py --host 203.0.113.10 --user root --yes
#   --domain app.example.com   # optional; defaults to <ip-dashed>.sslip.io
#   --binary <linux-carbon>    # defaults to target-linux/debug/carbon
```

The manual workflow `.github/workflows/golden-path-remote.yml` runs the same over `workflow_dispatch` using the `VPS_SSH_KEY` or `VPS_PASSWORD` repository secret. `.github/workflows/golden-path-pebble.yml` runs the real Docker + Nginx + Pebble golden path on every pull request, on a daily schedule, and on demand (no cloud secret). The scheduled `.github/workflows/nightly-vps.yml` remains the *disposable Hetzner* option and skips cleanly without `HCLOUD_TOKEN`; Hetzner is only one way to obtain a throwaway public box - the product and validators do not depend on it. See `docs/VERIFICATION.md` for the dated verification log.

### ACME / TLS notes

- HTTP-01 challenges are served from `/var/lib/carbon/acme-webroot` (override `CARBON_ACME_WEBROOT`), **not** the site docroot. This matters because the panel may run as root with its data under `/root` (mode `0700`), which Nginx workers cannot traverse; the dedicated webroot is explicitly `0755`/`0644`.
- If no ACME account email is configured, the first TLS issuance auto-provisions `admin@<domain>` so agent-driven `launch_app` TLS is zero-touch. Set the real contact in Settings/TLS afterwards.
- Real Let's Encrypt issuance needs the domain to resolve to the host and port 80 reachable from the internet (provider firewall/security group included).

## Privilege separation (optional hardening)

The default install runs the panel as root (needed for Docker/Nginx/systemd) with baseline unit flags (`NoNewPrivileges`, `PrivateTmp`, `ProtectKernelTunables/Modules/ControlGroups`, `RestrictSUIDSGID`). An opt-in hardened mode runs the service as an unprivileged `carbon` user and delegates Nginx mutations to a narrow root helper:

```bash
# build both binaries first
cd carbon-server && cargo build --release --bin carbon --bin carbon-priv-helper && cd ..
sudo install -m 0755 carbon-server/target/release/carbon /usr/local/bin/carbon
# from the repo root (or a release dir containing packaging/):
sudo packaging/harden-privsep.sh carbon-server/target/release/carbon-priv-helper
```

The script creates the `carbon` user (added to the `docker` group), installs the helper to `/usr/local/libexec`, installs the sudoers policy (`/etc/sudoers.d/carbon-panel`, validated with `visudo`), re-owns `/etc/carbon-panel` and `/var/lib/carbon`, and swaps in `carbon-hardened.service` (the previous unit is backed up to `carbon.service.root-bak`). Nginx vhost install/remove/reload then go through the helper, which validates the file name (`carbon-<slug>.conf`), caps content at 2 MiB, runs `nginx -t`, and rolls back on failure.

Current scope: Nginx + Docker-group access. WAF include generation, `/etc/cron.d` jobs and package installs still run in-process — see `docs/SECURITY.md` before treating this as a complete non-root deployment. Verify the helper safely with `sudo bash scripts/priv_helper_smoke.sh`.

## Troubleshooting

- **Panel unreachable after install**: check `sudo systemctl status carbon` and `journalctl -u carbon`; first run only binds loopback. If port 18080 was already in use, set `CARBON_BIND` on first init or edit the bind via setup/CLI and restart.
- **Upgrade failed after stopping the service**: the installer trap restarts the previous service; check `journalctl -u carbon -n 100`, fix the cause, or roll back with `cp /usr/local/bin/carbon.bak /usr/local/bin/carbon && systemctl restart carbon`.
- **Locked out**: `sudo carbon reset-password --password '...'`; sessions are invalidated.
- **Agent calls rejected**: check token scope/toolset (`/api/mcp/info`, Agents page), global pause state, and pending approvals.
- **MCP 401/403**: token revoked/expired, wrong `Authorization` header, or request blocked by origin/allowlist.
- **Commands refused**: check the deny-list (`mcp/exec.rs`) or approval prompt in the Agents page.
