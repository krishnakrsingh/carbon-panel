#!/usr/bin/env bash
# Carbon Panel uninstaller.
#
#   sudo bash packaging/uninstall.sh            # asks for confirmation
#   sudo bash packaging/uninstall.sh --yes      # no prompt
#   sudo bash packaging/uninstall.sh --yes --purge   # also delete state
#
# Removes the Carbon service, systemd units, installed binary (and .bak/.new
# leftovers), privileged helper and sudoers entry. Keeps /etc/carbon-panel and
# /var/lib/carbon unless --purge is passed. Does NOT touch deployed app
# containers, volumes, Nginx sites or databases created through the panel —
# remove those first from the UI if you want them gone.
set -euo pipefail

ASSUME_YES=0
PURGE=0
for arg in "$@"; do
  case "$arg" in
    --yes|-y) ASSUME_YES=1 ;;
    --purge) PURGE=1 ;;
    -h|--help)
      sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *) echo "error: unknown argument '$arg'" >&2; exit 1 ;;
  esac
done

if [ "$(id -u)" -ne 0 ]; then
  echo "error: run with sudo" >&2; exit 1
fi

CONFIG_DIR="${CARBON_CONFIG_DIR:-/etc/carbon-panel}"
DATA_DIR="${CARBON_DATA_DIR:-/var/lib/carbon/data}"
if [ -f "${CONFIG_DIR}/carbon.env" ]; then
  ENV_DATA="$(sed -n 's/^CARBON_DATA_DIR=//p' "${CONFIG_DIR}/carbon.env" | tail -n 1)"
  if [ -n "$ENV_DATA" ]; then DATA_DIR="$ENV_DATA"; fi
fi

if [ "$ASSUME_YES" != "1" ]; then
  echo "This will stop and remove the Carbon service and /usr/local/bin/carbon."
  if [ "$PURGE" = "1" ]; then
    echo "It will ALSO delete ${CONFIG_DIR}, /var/lib/carbon, ${DATA_DIR} (state, secrets, config, backups) and the carbon service user."
  fi
  printf 'Continue? [y/N] '
  read -r answer
  case "$answer" in y|Y|yes|YES) ;; *) echo "aborted"; exit 1 ;; esac
fi

for unit in carbon.service carbon-hardened.service carbon-priv-helper.service; do
  if systemctl list-unit-files 2>/dev/null | grep -q "^${unit}"; then
    systemctl disable --now "$unit" >/dev/null 2>&1 || true
    rm -f "/etc/systemd/system/${unit}"
  fi
done
# Also remove unit symlinks if the unit files were already missing.
rm -f /etc/systemd/system/multi-user.target.wants/carbon.service \
      /etc/systemd/system/multi-user.target.wants/carbon-hardened.service
systemctl daemon-reload >/dev/null 2>&1 || true
rm -f /usr/local/bin/carbon /usr/local/bin/carbon.bak /usr/local/bin/carbon.new
rm -f /usr/local/libexec/carbon-priv-helper /etc/sudoers.d/carbon-panel
rm -rf /run/carbon

if [ "$PURGE" = "1" ]; then
  rm -rf "$CONFIG_DIR" /var/lib/carbon
  # Custom data dir configured via carbon.env (skip empty/root paths).
  case "$DATA_DIR" in
    /|/etc|/var|/var/lib|/home|/root) ;;
    *) rm -rf "$DATA_DIR" ;;
  esac
  if id -u carbon >/dev/null 2>&1; then
    userdel carbon >/dev/null 2>&1 || true
  fi
  if getent group carbon >/dev/null 2>&1; then
    groupdel carbon >/dev/null 2>&1 || true
  fi
  echo "Purged ${CONFIG_DIR}, /var/lib/carbon and ${DATA_DIR}."
else
  echo "Kept ${CONFIG_DIR} (config, secret.key, state) and /var/lib/carbon (data/backups)."
  echo "Re-install later to reuse them, or delete manually with --purge."
fi
echo "Carbon service and binary removed. Deployed containers/sites/databases were left untouched."
