#!/usr/bin/env bash
# Harden a Carbon Panel installation: run the service as an unprivileged
# `carbon` user and delegate Nginx mutations to the root helper.
#
# Usage (as root, from the repo root or a release directory):
#   sudo packaging/harden-privsep.sh [path/to/carbon-priv-helper]
#
# Idempotent. Existing state under /etc/carbon-panel and /var/lib/carbon is
# preserved and re-owned to the service user. The current root-run service is
# replaced by the hardened unit (a backup is kept).
set -euo pipefail

if [ "$(id -u)" -ne 0 ]; then
  echo "run this script as root" >&2
  exit 2
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
HELPER_SRC="${1:-}"
if [ -z "$HELPER_SRC" ]; then
  for cand in \
    "$SCRIPT_DIR/../carbon-server/target/release/carbon-priv-helper" \
    "$SCRIPT_DIR/../carbon-server/target/debug/carbon-priv-helper" \
    "$(command -v carbon-priv-helper 2>/dev/null || true)"; do
    if [ -n "$cand" ] && [ -f "$cand" ]; then HELPER_SRC="$cand"; break; fi
  done
fi
if [ -z "$HELPER_SRC" ] || [ ! -f "$HELPER_SRC" ]; then
  echo "carbon-priv-helper binary not found. Build it with:" >&2
  echo "  cd carbon-server && cargo build --release --bin carbon-priv-helper" >&2
  exit 2
fi

echo "[1/6] creating carbon system user (if missing)"
if ! id carbon >/dev/null 2>&1; then
  useradd --system --home /var/lib/carbon --shell /usr/sbin/nologin carbon
fi
if getent group docker >/dev/null 2>&1; then
  usermod -aG docker carbon
fi

echo "[2/6] installing privileged helper"
install -d -m 0755 /usr/local/libexec
install -m 0755 "$HELPER_SRC" /usr/local/libexec/carbon-priv-helper

echo "[3/6] preparing state directories"
install -d -o carbon -g carbon -m 0750 /var/lib/carbon
install -d -o carbon -g carbon -m 0750 /var/lib/carbon/data
install -d -o carbon -g carbon -m 0750 /etc/carbon-panel
# Existing root-owned state (redb, JSON mirrors, secret.key, certs) must be
# writable by the service identity.
chown -R carbon:carbon /etc/carbon-panel /var/lib/carbon

echo "[4/6] installing sudoers policy"
install -o root -g root -m 0440 "$SCRIPT_DIR/carbon.sudoers" /etc/sudoers.d/carbon-panel
if command -v visudo >/dev/null 2>&1; then
  visudo -cf /etc/sudoers.d/carbon-panel
fi

echo "[5/6] installing hardened systemd unit"
if [ -f /etc/systemd/system/carbon.service ] && [ ! -f /etc/systemd/system/carbon.service.root-bak ]; then
  cp -a /etc/systemd/system/carbon.service /etc/systemd/system/carbon.service.root-bak
fi
install -m 0644 "$SCRIPT_DIR/carbon-hardened.service" /etc/systemd/system/carbon.service
systemctl daemon-reload

echo "[6/6] restarting Carbon"
systemctl enable carbon >/dev/null 2>&1 || true
systemctl restart carbon
sleep 2
systemctl --no-pager --full status carbon | head -n 12 || true

cat <<'NOTE'

Done. Carbon now runs as the unprivileged `carbon` user.

What is delegated to root today:
  - Nginx vhost install/remove/reload via /usr/local/libexec/carbon-priv-helper
    (sudoers: /etc/sudoers.d/carbon-panel).
  - Docker control via membership in the `docker` group.

Still performed in-process (documented remaining work in docs/SECURITY.md):
  - WAF include-file generation under /etc/nginx,
  - /etc/cron.d job installation,
  - package installation.
On failure, restore the previous unit:
  cp /etc/systemd/system/carbon.service.root-bak /etc/systemd/system/carbon.service \
    && systemctl daemon-reload && systemctl restart carbon
NOTE
