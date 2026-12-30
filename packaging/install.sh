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
#
# When no GitHub release exists yet (or CARBON_INSTALL_MODE=source), falls
# back to building the binary from the matching source checkout. Override
# with CARBON_INSTALL_MODE=release to fail closed instead of building.
set -euo pipefail

REPO="${CARBON_REPO:-krishnakrsingh/carbon-panel}"
VERSION="${1:-latest}"
MODE="${CARBON_INSTALL_MODE:-auto}"
BIN=/usr/local/bin/carbon
CONFIG_DIR="${CARBON_CONFIG_DIR:-/etc/carbon-panel}"

if [ "$(id -u)" -ne 0 ]; then
  echo "error: run with sudo" >&2; exit 1
fi

# Carbon Panel officially targets Ubuntu 22.04 / 24.04 LTS.
if [ -r /etc/os-release ]; then
  # shellcheck disable=SC1091
  . /etc/os-release
  if [ "${ID:-}" != "ubuntu" ]; then
    if [ "${CARBON_ALLOW_NON_UBUNTU:-0}" = "1" ]; then
      echo "warning: detected '${PRETTY_NAME:-${ID:-unknown}}' — Carbon Panel officially targets Ubuntu 22.04/24.04 LTS; continuing because CARBON_ALLOW_NON_UBUNTU=1" >&2
    else
      echo "error: Carbon Panel officially supports Ubuntu 22.04/24.04 LTS (detected '${PRETTY_NAME:-${ID:-unknown}}'). Set CARBON_ALLOW_NON_UBUNTU=1 to override." >&2
      exit 1
    fi
  fi
fi

case "$MODE" in
  auto|release|source) ;;
  *) echo "error: CARBON_INSTALL_MODE must be auto, release, or source" >&2; exit 1 ;;
esac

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

ensure_build_tools() {
  echo "==> Checking build toolchain"
  local missing=""
  for tool in curl tar node npm cargo rustc gcc pkg-config; do
    command -v "$tool" >/dev/null 2>&1 || missing="${missing:+$missing }$tool"
  done
  if [ -n "$missing" ]; then
    echo "==> Installing build dependencies (${missing})"
    if command -v apt-get >/dev/null 2>&1; then
      DEBIAN_FRONTEND=noninteractive apt-get update -qq
      DEBIAN_FRONTEND=noninteractive apt-get install -y -qq \
        ca-certificates curl build-essential pkg-config libssl-dev nodejs npm
    else
      echo "error: missing build tools (${missing[*]}) and apt-get is unavailable; install them manually" >&2
      return 1
    fi
  fi
  if ! command -v cargo >/dev/null 2>&1; then
    echo "==> Installing Rust toolchain via rustup"
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
    # shellcheck disable=SC1091
    . "$HOME/.cargo/env"
  fi
}

build_from_source() {
  echo "==> No signed release binary available; building from source (${VERSION})"
  ensure_build_tools

  local SRC_REF SRC_URL
  if [ "$VERSION" = "latest" ]; then
    SRC_REF=main
    SRC_URL="https://codeload.github.com/${REPO}/tar.gz/refs/heads/${SRC_REF}"
  else
    SRC_REF="$VERSION"
    SRC_URL="https://codeload.github.com/${REPO}/tar.gz/refs/tags/${SRC_REF}"
  fi

  curl -fsSL --retry 3 -o "$TMP/source.tar.gz" "$SRC_URL"
  tar -xzf "$TMP/source.tar.gz" -C "$TMP"
  local SRC_DIR
  SRC_DIR="$(find "$TMP" -maxdepth 1 -type d -name 'carbon-panel-*' | head -n 1)"
  if [ -z "$SRC_DIR" ] || [ ! -f "$SRC_DIR/carbon-server/Cargo.toml" ]; then
    echo "error: downloaded source archive has an unexpected layout" >&2
    return 1
  fi

  echo "==> Building embedded UI"
  (cd "$SRC_DIR/carbon-ui" && npm ci && npm run build)
  echo "==> Building static binary"
  (cd "$SRC_DIR/carbon-server" && cargo build --release --locked)
  cp "$SRC_DIR/carbon-server/target/release/carbon" "$TMP/$ART"
  chmod 0755 "$TMP/$ART"
}

download_release() {
  echo "==> Downloading ${ART} (${VERSION})"
  curl -fsSL --retry 3 -o "$TMP/$ART" "$BASE/$ART" || return 1
  if curl -fsSL -o "$TMP/$ART.sha256" "$BASE/$ART.sha256"; then
    (cd "$TMP" && sha256sum -c "$ART.sha256") || return 1
  else
    echo "error: .sha256 checksum file unavailable for ${ART} (${VERSION}); aborting install" >&2
    return 1
  fi
  # Optional cryptographic signature verification (DIST-03): when a minisign
  # public key is provided (via CARBON_MINISIGN_PUBKEY), fail closed if the
  # signature is missing or invalid.
  if [ -n "${CARBON_MINISIGN_PUBKEY:-}" ]; then
    if ! command -v minisign >/dev/null 2>&1; then
      echo "error: CARBON_MINISIGN_PUBKEY is set but minisign is not installed; aborting" >&2
      return 1
    fi
    curl -fsSL -o "$TMP/$ART.minisig" "$BASE/$ART.minisig" || {
      echo "error: .minisig signature unavailable for ${ART} (${VERSION}); aborting" >&2
      return 1
    }
    minisign -Vm "$TMP/$ART" -P "$CARBON_MINISIGN_PUBKEY" -x "$TMP/$ART.minisig" || return 1
  fi
}

if [ "$MODE" = "source" ]; then
  build_from_source
elif download_release; then
  :
elif [ "$MODE" = "auto" ]; then
  echo "warning: release download failed (no published release for ${VERSION}?); falling back to source build" >&2
  build_from_source
else
  echo "error: release download failed and CARBON_INSTALL_MODE=release" >&2
  exit 1
fi

"$TMP/$ART" version

if [ -f "$BIN" ]; then
  echo "==> Backing up previous binary to ${BIN}.bak (rollback: cp ${BIN}.bak $BIN && systemctl restart carbon)"
  cp "$BIN" "${BIN}.bak"
fi
install -m 0755 "$TMP/$ART" "$BIN"

ensure_runtime_deps() {
  echo "==> Ensuring runtime dependencies (docker, nginx, git, curl, openssl)"
  local missing=""
  for tool in docker nginx git curl openssl; do
    command -v "$tool" >/dev/null 2>&1 || missing="${missing:+$missing }$tool"
  done
  if [ -n "$missing" ] && command -v apt-get >/dev/null 2>&1; then
    DEBIAN_FRONTEND=noninteractive apt-get update -qq
    DEBIAN_FRONTEND=noninteractive apt-get install -y -qq \
      docker.io nginx git curl openssl ca-certificates
  fi
  systemctl enable --now docker >/dev/null 2>&1 || true
  systemctl enable --now nginx >/dev/null 2>&1 || true
}
ensure_runtime_deps

echo "==> Installing systemd unit"
UNIT_SRC="$(dirname "$0")/carbon.service"
if [ -f "$UNIT_SRC" ]; then
  install -m 0644 "$UNIT_SRC" /etc/systemd/system/carbon.service
else
  # Pin the unit file to the requested release tag when possible.
  if [ "$VERSION" != "latest" ]; then
    UNIT_REF="$VERSION"
  else
    UNIT_REF="main"
    echo "warning: VERSION=latest; fetching carbon.service from ${UNIT_REF} (pass an explicit tag to pin)" >&2
  fi
  curl -fsSL -o /etc/systemd/system/carbon.service \
    "https://raw.githubusercontent.com/${REPO}/${UNIT_REF}/packaging/carbon.service"
fi
systemctl daemon-reload

# First-run init: with CARBON_ADMIN_PASSWORD we init headlessly; without it
# the panel starts in first-run setup mode and the web wizard creates the
# admin (finish promptly — setup mode only works pre-init by design).
if [ ! -f "$CONFIG_DIR/config.json" ]; then
  if [ -z "${CARBON_ADMIN_PASSWORD:-}" ]; then
    echo "==> No config yet and no CARBON_ADMIN_PASSWORD: starting in loopback-only setup mode."
    echo "    1. Forward port 18080 over SSH:  ssh -L 18080:127.0.0.1:18080 <user>@<this-host>"
    echo "    2. Grab the one-time setup token: sudo journalctl -u carbon | grep 'setup token'"
    echo "    3. Open http://127.0.0.1:18080/ and complete the wizard, then:"
    echo "       sudo systemctl restart carbon   # applies the bind you chose in the wizard"
  else
    BIND="${CARBON_BIND:-127.0.0.1:18080}"
    echo "==> Initialising panel for admin@${BIND} (set CARBON_BIND=0.0.0.0:18080 only behind a firewall/tunnel)"
    "$BIN" init --user "${CARBON_ADMIN_USER:-admin}" --password "$CARBON_ADMIN_PASSWORD" --bind "$BIND"
  fi
else
  echo "==> Existing config found at ${CONFIG_DIR}/config.json — keeping it"
fi

echo "==> Enabling and starting carbon.service"
systemctl enable --now carbon.service
sleep 1
BIND="${CARBON_BIND:-$(sed -n 's/.*"bind"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$CONFIG_DIR/config.json" 2>/dev/null | head -n 1)}"
BIND="${BIND:-127.0.0.1:18080}"
# Health-check the configured bind when the config was just created.
if curl -fsS "http://${BIND}/livez" >/dev/null 2>&1; then
  echo "OK: Carbon Panel is up at http://${BIND}/ (publish via Cloudflare Tunnel + Access, never raw internet)"
else
  echo "warning: health check at http://${BIND}/livez did not answer yet — inspect: journalctl -u carbon -n 50" >&2
fi
