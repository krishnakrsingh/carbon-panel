# Scripts

Runnable validation, smoke, audit, and demo helpers. Paths stay flat here so GitHub Actions workflows stay stable.

| Script | Purpose | Requires Docker / Root |
| --- | --- | --- |
| `golden_path.py` | End-to-end binary smoke (`init` → login → default security checks → MCP handshake → `observer` tools → revoke → `401`) | No |
| `security_sandbox_probe.py` | Adversarial check verifying minimal surface, default container sandbox, base64 bypass containment, `uid=65534`, read-only rootfs, and `--network none` | `--docker-probe` needs Docker |
| `vps_golden_path.py` | Full golden path (`launch_app` → TLS/Pebble → DB reachability → backup/restore → `undo_change`) | Yes (Ubuntu + Docker + Nginx) |
| `remote_golden_path.py` | Runs `vps_golden_path.py` against any remote Ubuntu VPS over SSH | SSH access to VPS |
| `priv_helper_smoke.sh` | Smoke tests `carbon-priv-helper` vhost validation, install, curl, and removal | Yes (root + Nginx) |
| `install_smoke.sh` | Serves a fake local release and tests `packaging/install.sh` in strict release mode: init, `.bak`/state backups on upgrade, `carbon init` refusing overwrite, `set-public-url` | Yes (root, Linux; no Docker/Nginx needed) |
| `demo_wsl.sh` | Wrapper for recording the WSL2/Pebble golden-path capture (storyboard: [docs/launch/demo_60s.md](../docs/launch/demo_60s.md)) | Yes (WSL2 Ubuntu + Docker + Nginx) |
| `audit_vps_readonly.sh` | Read-only host inventory (ports, proxy, Docker, OS) | No mutations |
| `audit_remote.sh` | Runs `audit_vps_readonly.sh` over SSH | SSH access to VPS |
