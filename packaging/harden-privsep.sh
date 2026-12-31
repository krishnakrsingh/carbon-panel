#!/usr/bin/env bash
# Harden a Carbon Panel installation: run the service as an unprivileged
# `carbon` user and delegate Nginx/WAF/cron mutations to the root-owned
# `carbon-priv-helper.service` Unix-socket daemon (SO_PEERCRED gated).
#
# Usage (as root, from the repo root or a release directory):
#   sudo packaging/harden-privsep.sh [path/to/carbon-priv-helper]
#
# Idempotent. Existing state under /etc/carbon-panel and /var/lib/carbon is
# preserved and re-owned to the service user.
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
CARBON_UID="$(id -u carbon)"
CARBON_GID="$(id -g carbon)"

echo "[2/6] installing privileged helper"
install -d -m 0755 /usr/local/libexec
install -m 0755 "$HELPER_SRC" /usr/local/libexec/carbon-priv-helper

echo "[3/6] preparing state directories"
install -d -o carbon -g carbon -m 0750 /var/lib/carbon
install -d -o carbon -g carbon -m 0750 /var/lib/carbon/data
install -d -o carbon -g carbon -m 0750 /etc/carbon-panel
chown -R carbon:carbon /etc/carbon-panel /var/lib/carbon

echo "[4/6] installing carbon-priv-helper.service (SO_PEERCRED uid=${CARBON_UID}, gid=${CARBON_GID})"
sed \
  -e "s/__CARBON_UID__/${CARBON_UID}/g" \
  -e "s/__CARBON_GID__/${CARBON_GID}/g" \
  "$SCRIPT_DIR/carbon-priv-helper.service" > /etc/systemd/system/carbon-priv-helper.service
chmod 0644 /etc/systemd/system/carbon-priv-helper.service

echo "[5/6] installing hardened carbon.service"
if [ -f /etc/systemd/system/carbon.service ] && [ ! -f /etc/systemd/system/carbon.service.root-bak ]; then
  cp -a /etc/systemd/system/carbon.service /etc/systemd/system/carbon.service.root-bak
fi
install -m 0644 "$SCRIPT_DIR/carbon-hardened.service" /etc/systemd/system/carbon.service
systemctl daemon-reload

echo "[6/6] starting carbon-priv-helper and Carbon"
systemctl enable carbon-priv-helper carbon >/dev/null 2>&1 || true
systemctl restart carbon-priv-helper
sleep 1
systemctl restart carbon
sleep 2
systemctl --no-pager --full status carbon-priv-helper | head -n 10 || true
systemctl --no-pager --full status carbon | head -n 12 || true

cat <<'NOTE'

Done. Carbon now runs as the unprivileged `carbon` user with
NoNewPrivileges=true and RestrictSUIDSGID=true kept active.

Transport:
  - /run/carbon/priv.sock (root:carbon 0660, SO_PEERCRED uid verified)
  - Docker control via membership in the `docker` group (root-equiv caveat
    documented in docs/SECURITY.md).
  - Container exec sandbox enabled by default (CARBON_MCP_EXEC_SANDBOX=container).

On failure, restore the previous unit:
  cp /etc/systemd/system/carbon.service.root-bak /etc/systemd/system/carbon.service \
    && systemctl daemon-reload && systemctl restart carbon
NOTE
