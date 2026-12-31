# Operations

## Install (Ubuntu 22.04 / 24.04, x86_64 or arm64)

```bash
curl -fsSL https://raw.githubusercontent.com/krishnakrsingh/carbon-panel/main/packaging/install.sh | sudo bash
```

The installer verifies the release checksum, backs up an existing binary, installs the systemd unit and starts `carbon`. If no GitHub release exists yet it builds from source (`CARBON_INSTALL_MODE=release` fails closed instead).

## First run

Default config dir: `/etc/carbon-panel` (`0600` files). Without credentials Carbon binds `127.0.0.1:18080` and prints a one-time setup token to the journal.

```bash
ssh -L 18080:127.0.0.1:18080 <user>@<server>
sudo journalctl -u carbon | grep 'setup token'
```

Headless init:

```bash
sudo carbon init --user admin --password 'a-12+-char-password' --bind 127.0.0.1:18080
sudo systemctl restart carbon
```

Other CLI commands:

```bash
carbon version
carbon reset-password --password 'new-12+-char-password'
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
| `CARBON_ALLOW_NON_UBUNTU` | unset | Set `1` to install on other Debian-family hosts. |

Systemd environment file: `/etc/carbon-panel/carbon.env`.

`CARBON_ALLOW_LOCAL_REPO_HOSTS=1` is a **test-only** escape hatch that lets the WSL golden-path runner clone its loopback fixture repo (`https://127.0.0.1:<port>`); never set it in production.

**Secret-key operations:** back up `<config-dir>/secret.key` (or set `CARBON_SECRET_KEY` in `carbon.env`) together with `/etc/carbon-panel` and the state database. Stored secret fields are `enc:v1:` sealed; restoring state onto a new host without the same key makes those fields unreadable (startup migration only seals legacy plaintext and does not recover a wrong key). Rotating the key is manual: unseal with the old key, write the new key, restart/rewrite state (no automatic rotation ceremony yet).

## Pairing an agent

1. In the panel, open **Agents & MCP** → pairing.
2. Choose client + preset (`launchpad` by default) and generate a one-time code (5-minute TTL).
3. Run the printed command on the machine where your agent runs; it exchanges the code for a scoped token and writes the client's MCP config (with a `.bak` of the existing file).

Manual fallback: mint a token via CLI/UI and point the client at `https://<your-panel-host>/mcp` with `Authorization: Bearer cbn_...`. Put the panel behind HTTPS (Cloudflare Tunnel or Nginx + Let's Encrypt) before exposing `/mcp` to the internet.

## Golden-path verification

Two levels of end-to-end checks:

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

The GitHub workflow `.github/workflows/nightly-vps.yml` runs this nightly on a disposable Hetzner Ubuntu 24.04 server when the repository secret `HCLOUD_TOKEN` is configured (optional vars: `HCLOUD_SERVER_TYPE`, `HCLOUD_LOCATION`, `CERT_DOMAIN`). Without the secret it skips cleanly. See `docs/VERIFICATION.md` for the dated verification log.

## Troubleshooting

- **Panel unreachable after install**: check `sudo systemctl status carbon` and `journalctl -u carbon`; first run only binds loopback.
- **Locked out**: `sudo carbon reset-password --password '...'`; sessions are invalidated.
- **Agent calls rejected**: check token scope/toolset (`/api/mcp/info`, Agents page), global pause state, and pending approvals.
- **MCP 401/403**: token revoked/expired, wrong `Authorization` header, or request blocked by origin/allowlist.
- **Commands refused**: check the deny-list (`mcp/exec.rs`) or approval prompt in the Agents page.
