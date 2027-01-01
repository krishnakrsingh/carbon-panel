#!/usr/bin/env bash
# End-to-end installer smoke test on a Linux host/container (run as root).
#
#   1. Serves a fake published release (linux binary + .sha256) over localhost.
#   2. Runs packaging/install.sh in release mode against it.
#   3. Asserts binary + config + public_url were written, and that `init`
#      refuses to overwrite an initialised panel.
#   4. Re-runs the installer to verify the upgrade path keeps a .bak binary
#      and a timestamped config backup.
#   5. Removes the installed artifacts again.
#
# Usage: sudo bash scripts/install_smoke.sh [path-to-linux-carbon-binary]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_SRC="${1:-$ROOT/carbon-server/target/debug/carbon}"
if [ ! -x "$BIN_SRC" ]; then
  echo "error: linux carbon binary not found/executable at $BIN_SRC (build it first)" >&2
  exit 1
fi
if [ "$(id -u)" -ne 0 ]; then
  echo "error: run as root (install script writes /usr/local/bin and config)" >&2
  exit 1
fi

PORT="${INSTALL_SMOKE_PORT:-18765}"
WORK="$(mktemp -d)"
# Install into the throwaway work dir by default so running this on a host
# that already has Carbon never touches the real /usr/local/bin/carbon.
BIN="${CARBON_INSTALL_BIN:-$WORK/bin/carbon}"
CONFIG_DIR="$WORK/config"
# Every CLI/daemon call below must resolve the same throwaway state dirs as
# the installer; otherwise steps like `init`/`set-public-url` would silently
# touch the host's real /etc/carbon-panel.
export CARBON_CONFIG_DIR="$CONFIG_DIR"
export CARBON_DATA_DIR="$WORK/data"

cleanup() {
  if [ -n "${SRV_PID:-}" ]; then kill "$SRV_PID" 2>/dev/null || true; fi
  rm -f "$BIN" "$BIN.bak" "$BIN.new"
  rm -rf "$WORK"
}
trap cleanup EXIT

mkdir -p "$WORK/release" "$CONFIG_DIR"
cp "$BIN_SRC" "$WORK/release/carbon-linux-amd64"
chmod 0755 "$WORK/release/carbon-linux-amd64"
(cd "$WORK/release" && sha256sum carbon-linux-amd64 > carbon-linux-amd64.sha256)

python3 -m http.server "$PORT" --bind 127.0.0.1 --directory "$WORK/release" >/dev/null 2>&1 &
SRV_PID=$!
sleep 1
curl -fsS "http://127.0.0.1:$PORT/carbon-linux-amd64.sha256" >/dev/null

rm -f "$BIN" "$BIN.bak"
PASSWORD='install-smoke-12+char'

echo "==> First install (release mode, local fake release)"
env \
  CARBON_DOWNLOAD_BASE="http://127.0.0.1:$PORT" \
  CARBON_INSTALL_MODE=release \
  CARBON_SKIP_SYSTEMD=1 \
  CARBON_SKIP_DEPS=1 \
  CARBON_INSTALL_BIN="$BIN" \
  CARBON_CONFIG_DIR="$CONFIG_DIR" \
  CARBON_ADMIN_USER=smoke \
  CARBON_ADMIN_PASSWORD="$PASSWORD" \
  CARBON_BIND="127.0.0.1:18099" \
  CARBON_PUBLIC_URL="https://panel.example.com" \
  bash "$ROOT/packaging/install.sh" v3.0.0 >/dev/null

test -x "$BIN"
"$BIN" version
grep -q '"bind": "127.0.0.1:18099"' "$CONFIG_DIR/config.json"
grep -q '"public_url": "https://panel.example.com"' "$CONFIG_DIR/config.json"

# `init` must refuse to clobber an existing panel.
if printf '%s' "$PASSWORD" | "$BIN" init --user smoke --password-stdin --bind 127.0.0.1:18099 >/dev/null 2>&1; then
  echo "error: carbon init should have refused on an initialised panel" >&2
  exit 1
fi

echo "==> Upgrade re-run keeps .bak and config backup"
sleep 1
env \
  CARBON_DOWNLOAD_BASE="http://127.0.0.1:$PORT" \
  CARBON_INSTALL_MODE=release \
  CARBON_SKIP_SYSTEMD=1 \
  CARBON_SKIP_DEPS=1 \
  CARBON_INSTALL_BIN="$BIN" \
  CARBON_CONFIG_DIR="$CONFIG_DIR" \
  bash "$ROOT/packaging/install.sh" v3.0.0 >/dev/null
test -f "$BIN.bak"
ls "$CONFIG_DIR"/backups/config.json.bak-* >/dev/null
ls "$CONFIG_DIR"/backups/state.redb.bak-* >/dev/null

echo "==> set-public-url CLI"
"$BIN" set-public-url --url "https://ops.example.com/"
"$BIN" set-public-url --clear
grep -q '"public_url": null' "$CONFIG_DIR/config.json"

echo "==> Missing checksum fails closed (release mode) and keeps the old binary"
mv "$WORK/release/carbon-linux-amd64.sha256" "$WORK/release/carbon-linux-amd64.sha256.off"
if env \
  CARBON_DOWNLOAD_BASE="http://127.0.0.1:$PORT" \
  CARBON_INSTALL_MODE=release \
  CARBON_SKIP_SYSTEMD=1 \
  CARBON_SKIP_DEPS=1 \
  CARBON_INSTALL_BIN="$BIN" \
  bash "$ROOT/packaging/install.sh" v3.0.0 >/dev/null 2>&1; then
  echo "error: installer should have failed closed without a .sha256 file" >&2
  exit 1
fi
mv "$WORK/release/carbon-linux-amd64.sha256.off" "$WORK/release/carbon-linux-amd64.sha256"
test -x "$BIN"

echo "INSTALL SMOKE OK"
