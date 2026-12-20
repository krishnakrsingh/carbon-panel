# Deployment Guide

## 1. Install Binary

Copy the compiled `carbon` binary to `/usr/local/bin/carbon`:

```bash
sudo install -m 0755 carbon /usr/local/bin/carbon
carbon version
```

Initialize configuration (stored in `/etc/carbon-panel/config.json` with `0600` permissions):

```bash
sudo carbon init --user admin --password "choose-a-strong-password" --bind 0.0.0.0:18080
```

## 2. Systemd Service

Create `/etc/systemd/system/carbon.service`:

```ini
[Unit]
Description=Carbon Panel Server
After=network-online.target docker.service
Wants=network-online.target

[Service]
Type=simple
ExecStart=/usr/local/bin/carbon serve
Restart=always
RestartSec=2
Environment=RUST_BACKTRACE=1

[Install]
WantedBy=multi-user.target
```

Enable and start:

```bash
sudo systemctl daemon-reload
sudo systemctl enable --now carbon.service
sudo systemctl status carbon.service
```

Verify health:

```bash
curl -fsS http://127.0.0.1:18080/healthz
```

## 3. LAN Firewall Hardening

Never expose port `18080`, port `22`, Docker TCP sockets, or database ports directly to the public internet. Restrict management traffic to private RFC1918 LAN ranges (or loopback when accessed solely through a Cloudflare Tunnel).

## 4. Publish Safely with Cloudflare Tunnel + Access

1. Create a remote-managed Cloudflare Tunnel routing `panel.yourdomain.com` → `http://127.0.0.1:18080`.
2. Install `cloudflared` as a systemd service using `--token-file /etc/cloudflared/token` (`chmod 0600`).
3. Put a **Cloudflare Access** self-hosted application in front of `panel.yourdomain.com` with an Allow policy limited to your verified email (one-time PIN or SSO).
4. Optional: paste a scoped Cloudflare API token under **Settings → Cloudflare API** inside Carbon Panel to publish additional app subdomains in one click.

## 5. Backups & Upgrades

- Use **Backups → Snapshot Config** and **Snapshot Compose Stacks** before major changes.
- To upgrade Carbon Panel, replace `/usr/local/bin/carbon` and run `sudo systemctl restart carbon.service`. Existing config in `/etc/carbon-panel/` and Docker stacks in `/home/arduino/server-data/compose/` remain untouched.
