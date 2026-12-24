# Deployment Guide

## 1. Install (one line, checksum-verified)

```bash
sudo CARBON_REPO=krishnakrsingh/carbon-panel \
     CARBON_ADMIN_PASSWORD='a-12+-character-password' \
     bash packaging/install.sh            # or: bash install.sh v2.1.0
```

The installer downloads the prebuilt musl binary for your arch from GitHub
Releases, verifies its `.sha256`, backs up any previous binary to
`/usr/local/bin/carbon.bak` (rollback: `cp /usr/local/bin/carbon.bak
/usr/local/bin/carbon && sudo systemctl restart carbon`), installs the
hardened unit from [`packaging/carbon.service`](../packaging/carbon.service),
runs first-time `carbon init`, and starts the service. The panel **refuses
to start** without a valid config — there is no default `admin/admin`
(any more; `CARBON_ALLOW_INSECURE_DEFAULT_ADMIN=1` permits it for throwaway
local dev only).

Prefer doing it by hand? Same steps manually:

```bash
sudo install -m 0755 carbon /usr/local/bin/carbon
carbon version
# Loopback by default — widen only behind a firewall / Cloudflare Tunnel:
sudo carbon init --user admin --password "12+-chars" --bind 127.0.0.1:18080
```

Config: `/etc/carbon-panel/config.json` (`0600`, written atomically).
Bulk data (compose stacks, backups, sites) defaults to
`$HOME/server-data` — legacy `/home/arduino/server-data` is honoured when
present. Override with `CARBON_DATA_DIR`, and state with `CARBON_CONFIG_DIR`.

## 2. Systemd service

`packaging/carbon.service` ships: `Restart=on-failure` with a start-limit
burst window (no crash loops), `TimeoutStopSec=20` for graceful shutdown,
`NoNewPrivileges`, `PrivateTmp`, kernel/PS protections. The panel runs as
root by necessity (docker.sock, systemd, apt, iptables) — that trade-off is
documented in the unit. Optional overrides go in
`/etc/carbon-panel/carbon.env` (`EnvironmentFile`):

| Variable | Purpose |
|---|---|
| `CARBON_BIND` | Listen address (overrides config bind) |
| `CARBON_CONFIG_DIR` / `CARBON_DATA_DIR` | State / bulk-data locations |
| `CARBON_COOKIE_SECURE=1` | Force `Secure` session cookies (auto-detected from `X-Forwarded-Proto` behind proxies/tunnels) |
| `CARBON_MCP_*` | MCP exec limits, rate limit, allowed hosts (see README) |

Enable and verify:

```bash
sudo systemctl daemon-reload
sudo systemctl enable --now carbon.service
curl -fsS http://127.0.0.1:18080/healthz   # readiness: config + docker checks
curl -fsS http://127.0.0.1:18080/livez     # liveness only
```

## 3. LAN firewall hardening

Never expose port `18080`, `22`, Docker TCP sockets, or database ports
directly to the public internet. The panel now defaults to loopback; widen
the bind only on a trusted LAN or inside a tunnel, restrict with the
Firewall page (single-rule editor, dry-run first) and/or the panel IP
allowlist (Settings → Access). Login throttling is per-source-IP.

## 4. Publish safely with Cloudflare Tunnel + Access

1. Create a remote-managed Cloudflare Tunnel routing `panel.yourdomain.com` → `http://127.0.0.1:18080`.
2. Install `cloudflared` as a systemd service using `--token-file /etc/cloudflared/token` (`chmod 0600`).
3. Put a **Cloudflare Access** self-hosted application in front of `panel.yourdomain.com` with an Allow policy limited to your verified email (one-time PIN or SSO).
4. Session cookies pick up `Secure` automatically from the forwarded proto; pin it with `CARBON_COOKIE_SECURE=1` in `carbon.env` if your proxy strips headers.
5. Optional: paste a scoped Cloudflare API token under **Settings → Cloudflare API** inside Carbon Panel to publish additional app subdomains in one click.

## 5. Backups & upgrades

- Use **Backups → Snapshot Config** and **Snapshot Compose Stacks** before major changes. Backups are local tar.gz (+ optional scp destination per policy); encryption/offsite object storage is still on the roadmap — copy them off-box yourself meanwhile.
- To upgrade: re-run the installer with the new tag (it checksum-verifies and keeps `carbon.bak` for rollback), or replace `/usr/local/bin/carbon` and `sudo systemctl restart carbon.service`. Existing config in `/etc/carbon-panel/` and stacks under the data dir remain untouched. All JSON state writes are atomic (temp + fsync + rename), so an interrupted upgrade can't leave a half-written config.
