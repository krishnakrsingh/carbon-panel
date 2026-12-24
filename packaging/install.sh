#!/usr/bin/env bash
# Carbon Panel installer (DIST-01).
#
#   sudo CARBON_REPO=krishnakrsingh/carbon-panel \
#        CARBON_ADMIN_PASSWORD='a-12+-char-password' \
#        bash install.sh [version-tag]      # default: latest release
#
# Downloads the checksummed static binary for this arch, verifies its
# SHA-256, keeps the previous binary as /usr/local/bin/carbon.bak for
# rollback, installs the hardened systemd unit, runs first-time init
# (loopback bind by default!) and starts the service.
set -euo pipefail

REPO="${CARBON_REPO:-krishnakrsingh/carbon-panel}"
VERSION="${1:-latest}"
BIN=/usr/local/bin/carbon

if [ "$(id -u)" -ne 0 ]; then
  echo "error: run with sudo" >&2; exit 1
fi

case "$(uname -m)" in
  x86_64)        ART=carbon-linux-amd64 ;;
  aarch64|arm64) ART=carbon-linux-arm64 ;;
  *) echo "error: unsupported arch $(uname -m)" >&2; exit 1 ;;
esac

if [ "$VERSION" = "latest" ]; then
  BASE="https://github.com/${REPO}/releases/latest/download"
else
  BASE="https://github.com/${REPO}/releases/download/${VERSION}"
fi

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

echo "==> Downloading ${ART} (${VERSION})"
curl -fsSL --retry 3 -o "$TMP/$ART" "$BASE/$ART"
if curl -fsSL -o "$TMP/$ART.sha256" "$BASE/$ART.sha256"; then
  (cd "$TMP" && sha256sum -c "$ART.sha256")
else
  echo "warning: no .sha256 available for this release; skipping checksum" >&2
fi
chmod 0755 "$TMP/$ART"
"$TMP/$ART" version

if [ -f "$BIN" ]; then
  echo "==> Backing up previous binary to ${BIN}.bak (rollback: cp ${BIN}.bak $BIN && systemctl restart carbon)"
  cp "$BIN" "${BIN}.bak"
fi
install -m 0755 "$TMP/$ART" "$BIN"

echo "==> Installing systemd unit"
UNIT_SRC="$(dirname "$0")/carbon.service"
if [ -f "$UNIT_SRC" ]; then
  install -m 0644 "$UNIT_SRC" /etc/systemd/system/carbon.service
else
  # Running from a release tarball / curl-pipe: unit path is best-effort.
  curl -fsSL -o /etc/systemd/system/carbon.service \
    "https://raw.githubusercontent.com/${REPO}/main/packaging/carbon.service"
fi
systemctl daemon-reload

# First-run init: with CARBON_ADMIN_PASSWORD we init headlessly; without it
# the panel starts in first-run setup mode and the web wizard creates the
# admin (finish promptly — setup mode only works pre-init by design).
if [ ! -f /etc/carbon-panel/config.json ]; then
  if [ -z "${CARBON_ADMIN_PASSWORD:-}" ]; then
    echo "==> No config yet and no CARBON_ADMIN_PASSWORD: starting in setup mode."
    echo "    Open http://<this-host>:18080/ now and complete the web setup wizard (trusted network only),"
    echo "    then: sudo systemctl restart carbon   # applies the bind you chose in the wizard"
  else
    BIND="${CARBON_BIND:-127.0.0.1:18080}"
    echo "==> Initialising panel for admin@${BIND} (set CARBON_BIND=0.0.0.0:18080 only behind a firewall/tunnel)"
    "$BIN" init --user "${CARBON_ADMIN_USER:-admin}" --password "$CARBON_ADMIN_PASSWORD" --bind "$BIND"
  fi
else
  echo "==> Existing config found at /etc/carbon-panel/config.json — keeping it"
fi

echo "==> Enabling and starting carbon.service"
systemctl enable --now carbon.service
sleep 1
BIND="${CARBON_BIND:-127.0.0.1:18080}"
# Health-check the configured bind when the config was just created.
if curl -fsS "http://${BIND}/healthz" >/dev/null 2>&1; then
  echo "OK: Carbon Panel is up at http://${BIND}/ (publish via Cloudflare Tunnel + Access, never raw internet)"
else
  echo "warning: health check at http://${BIND}/healthz did not answer yet — inspect: journalctl -u carbon -n 50" >&2
fi
