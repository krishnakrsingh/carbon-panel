# Deployment Guide

Carbon Panel is a single static Rust binary with the React UI embedded at compile time. It officially targets **Ubuntu 22.04 / 24.04 LTS** (`x86_64` or `aarch64`) and runs as root so it can manage Docker, systemd, Nginx, firewall rules, and files.

## Requirements

- Ubuntu 22.04 or 24.04 LTS on `x86_64` or `aarch64` (set `CARBON_ALLOW_NON_UBUNTU=1` to bypass the installer check on other Debian-family hosts)
- Root / `sudo`
- `curl`, `systemd`
- For **source-build installation** (used automatically when no GitHub release is published): `git`/`tar`, `build-essential`, `pkg-config`, `libssl-dev`, `nodejs`, `npm`, `rustc`, `cargo`. The installer installs these via `apt` and `rustup` when needed.

## Install

```bash
curl -fsSL https://raw.githubusercontent.com/krishnakrsingh/carbon-panel/main/packaging/install.sh | sudo bash
```

The installer tries the latest GitHub release binary first and verifies its SHA-256 checksum. If no release has been published for the requested version yet, it falls back to downloading the matching source tree and building the UI and binary locally. Set `CARBON_INSTALL_MODE=release` to disable the fallback, or `CARBON_INSTALL_MODE=source` to skip release downloads.

Headless install with a 12+ character admin password:

```bash
curl -fsSL https://raw.githubusercontent.com/krishnakrsingh/carbon-panel/main/packaging/install.sh \
  | sudo CARBON_ADMIN_PASSWORD='your-strong-password' bash
```

Additional installer variables:

| Variable | Default | Purpose |
|---|---|---|
| `CARBON_REPO` | `krishnakrsingh/carbon-panel` | GitHub `owner/repo` |
| `CARBON_INSTALL_MODE` | `auto` | `auto`, `release`, or `source` |
| `CARBON_ADMIN_USER` | `admin` | Initial admin username |
| `CARBON_ADMIN_PASSWORD` | _(unset)_ | Initial password; omit for the web setup wizard |
| `CARBON_BIND` | `127.0.0.1:18080` | Listen address for first-run init |
| `CARBON_CONFIG_DIR` | `/etc/carbon-panel` | State directory |
| `CARBON_MINISIGN_PUBKEY` | _(unset)_ | Require minisign signature verification on release downloads |

Pass an explicit release tag as the first argument to pin a version: `bash install.sh v2.0.0`.

## First-run setup (no `CARBON_ADMIN_PASSWORD`)

Without a password the panel binds to loopback only (`127.0.0.1:18080`) and prints a one-time setup token to the journal:

```bash
ssh -L 18080:127.0.0.1:18080 <user>@<server>
sudo journalctl -u carbon | grep 'setup token'
```

Open `http://127.0.0.1:18080/`, enter the token and choose an admin password. Restart the service to apply the bind address chosen in the wizard:

```bash
sudo systemctl restart carbon
```

## Publishing safely

Never expose port 18080 directly to the internet. Put the panel behind Cloudflare Tunnel + Access, an SSH tunnel, or a TLS-terminating reverse proxy with authentication. If TLS terminates upstream, set `CARBON_COOKIE_SECURE=1` in `/etc/carbon-panel/carbon.env` and restart.

For direct HTTPS certificate management of hosted sites, the panel listens on port 80/443 via Nginx; keep those ports open for ACME HTTP-01 challenges.

## ACME / Let's Encrypt notes

Real issuance prerequisites: the domain must resolve publicly to this host and port 80 (HTTP-01) or the Cloudflare DNS zone (DNS-01) must be reachable by Let's Encrypt's validators. The panel cannot complete issuance for domains it doesn't control — by design.

For local end-to-end testing without a public domain, point the panel at a [Pebble](https://github.com/letsencrypt/pebble) test CA:

- Set `CARBON_ACME_DIRECTORY=https://<pebble-host>:14000/dir` (used when `staging` is false) and trust Pebble's root CA in the panel container's CA store.
- Pebble's VA connects to `<domain>:80` (configurable via its `httpPort`); map the test domain to the panel host in Pebble's resolver (e.g. `--add-host smoke.test:<panel-ip>`) and serve the site from the panel's nginx.
- This exercises account registration, HTTP-01 validation, issuance, and site TLS application exactly like production, against a throwaway CA.

### Cloudflare DNS-01 and Tunnel publishing prerequisites

DNS-01 issuance and Tunnel publishing both talk to the Cloudflare API (`https://api.cloudflare.com/client/v4`, overridable for testing via `CARBON_CLOUDFLARE_API_BASE`). They cannot be exercised without a real Cloudflare account — there is no local substitute, because issuance requires Let's Encrypt's validators to resolve the TXT record publicly, and tunnel publish creates real objects in your zone/account. Exact prerequisites:

- **DNS-01** (`challenge: "dns-01"`): a Cloudflare zone for the domain with an API token granting **Zone → DNS → Edit** and **Zone → Zone → Read** on that zone. The panel (Settings → Cloudflare, or Domains → Tunnel bootstrap) stores the token; DNS-01 then creates/deletes `_acme-challenge` TXT records via the API. Wildcard certificates require DNS-01.
- **Tunnel publish**: a Cloudflare account + zone, an API token with **Account → Cloudflare Tunnel → Edit** (plus zone DNS edit for the hostname record), and the `cloudflared` binary on the host (the panel can download/manage it via Tunnel settings). Bootstrap flow: paste API token → discover zones/accounts → pick zone → create tunnel → publish routes. Exposing the panel itself via tunnel should always be combined with Cloudflare Access (`protect_access`) — never publish the panel raw.
- **Local testing**: `CARBON_CLOUDFLARE_API_BASE` can point the panel at a mock Cloudflare API (same overlap pattern as `CARBON_ACME_DIRECTORY` for Pebble), which exercises request/response handling up to the external boundary. A complete offline DNS-01 rig: Pebble (with `CARBON_ACME_DIRECTORY`), its `challtestsrv` sibling as Pebble's `-dnsserver`, and a mock CF API that forwards TXT create/delete into challtestsrv's `/set-txt` + `/clear-txt`. The panel then completes account → order → DNS-01 validation → issuance → site TLS application without any network egress.

## Service management

```bash
sudo systemctl status carbon
sudo journalctl -u carbon -n 100 -f
sudo systemctl restart carbon
```

Probes: `/livez` (always 200 while serving), `/healthz` and `/readyz` (503 until initialized).

## Configuration & data

| Path | Contents |
|---|---|
| `/etc/carbon-panel/config.json` | Admin credentials, session secret, bind address, TOTP settings (`0600`) |
| `/etc/carbon-panel/carbon.env` | Optional systemd `EnvironmentFile` overrides |
| `$CARBON_DATA_DIR` or `$HOME/server-data` | Compose stacks, backups, site docroots, deploy checkouts |

## Rollback & recovery

Every install backs up the previous binary to `/usr/local/bin/carbon.bak`:

```bash
sudo cp /usr/local/bin/carbon.bak /usr/local/bin/carbon
sudo systemctl restart carbon
```

Reset a lost admin password from the console:

```bash
sudo carbon reset-password --password 'new-strong-password'
```

## Updating

From the dashboard: **Settings → Updates** checks GitHub Releases and performs a SHA-256-verified atomic binary swap with `.bak` rollback. From the shell, re-run the installer (or pass a version tag). In-place self-update requires published release assets named `carbon-linux-amd64` / `carbon-linux-arm64` with matching `.sha256` files, which CI produces on `v*` tags.
