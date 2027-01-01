#!/usr/bin/env bash
# Carbon Panel installer / upgrader (DIST-01).
#
#   curl -fsSL https://raw.githubusercontent.com/krishnakrsingh/carbon-panel/main/packaging/install.sh | sudo bash
#   # or pin a release:
#   sudo CARBON_ADMIN_PASSWORD='a-12+-char-password' CARBON_INSTALL_MODE=release \
#        bash install.sh v3.0.0
#
# Downloads the checksummed binary for this arch, verifies its SHA-256 (and
# optional minisign / cosign signatures), keeps the previous binary as
# /usr/local/bin/carbon.bak for rollback, installs the systemd unit, runs
# first-time init (loopback bind by default) and starts/restarts the service.
# Re-running the installer upgrades in place: the config is backed up, the
# previous binary is kept as .bak, and the service is restarted.
#
# When no GitHub release exists yet (or CARBON_INSTALL_MODE=source), falls
# back to building the binary from the matching source checkout. Override
# with CARBON_INSTALL_MODE=release to fail closed instead of building.
#
# Environment:
#   CARBON_INSTALL_MODE=auto|release|source   (default auto)
#   CARBON_ADMIN_PASSWORD / CARBON_ADMIN_PASSWORD_FILE
#   CARBON_ADMIN_USER, CARBON_BIND, CARBON_PUBLIC_URL
#   CARBON_PANEL_DOMAIN / CARBON_ACME_EMAIL  auto-configure the panel's own
#                          Nginx reverse proxy + Let's Encrypt certificate
#                          after install (written to carbon.env for the service)
#   CARBON_DOWNLOAD_BASE   override release asset base URL (mirrors/tests)
#   CARBON_MINISIGN_PUBKEY optional minisign public key
#   CARBON_VERIFY_COSIGN=1 verify keyless cosign .sig/.pem (requires cosign)
#   CARBON_SKIP_DEPS=1     do not install runtime packages (docker/nginx/...)
#   CARBON_SKIP_SANDBOX_IMAGE=1 do not build the agent exec-sandbox image
#   CARBON_REPO=owner/repo override the GitHub repository
#   CARBON_INSTALL_BIN     override install path (default /usr/local/bin/carbon)
#   CARBON_DATA_DIR        override data directory (default /var/lib/carbon/data)
#   CARBON_SKIP_SYSTEMD=1  skip unit install/service management/health check
#                          (used by scripts/install_smoke.sh)
#
# Integrity policy: an existing release that fails checksum or signature
# verification aborts the install. Auto mode only falls back to a source
# build when the release/assets genuinely do not exist (HTTP 404).
set -euo pipefail

REPO="${CARBON_REPO:-krishnakrsingh/carbon-panel}"
VERSION="${1:-latest}"
MODE="${CARBON_INSTALL_MODE:-auto}"
BIN="${CARBON_INSTALL_BIN:-/usr/local/bin/carbon}"
CONFIG_DIR="${CARBON_CONFIG_DIR:-/etc/carbon-panel}"
DATA_DIR="${CARBON_DATA_DIR:-/var/lib/carbon/data}"
SERVICE_WAS_ACTIVE=0
SERVICE_STARTED=0
RESOLVED_REF=""

if [ "$(id -u)" -ne 0 ]; then
  echo "error: run with sudo" >&2; exit 1
fi

cleanup() {
  local rc=$?
  # If an upgrade stopped a running service and then failed before starting it
  # again (bad init input, disk error, ...), bring the old install back up.
  if [ "$SERVICE_WAS_ACTIVE" = "1" ] && [ "$SERVICE_STARTED" != "1" ]; then
    echo "warning: install failed after stopping carbon.service; restarting previous service" >&2
    systemctl start carbon.service >/dev/null 2>&1 || true
  fi
  rm -rf "${TMP:-}"
  exit "$rc"
}
trap cleanup EXIT

# Supported hosts: Ubuntu 22.04 / 24.04 LTS and Debian 12 / 13.
if [ -r /etc/os-release ]; then
  # shellcheck disable=SC1091
  . /etc/os-release
  OS_OK=0
  case "${ID:-}:${VERSION_ID:-}" in
    ubuntu:22.04|ubuntu:24.04|debian:12|debian:13) OS_OK=1 ;;
  esac
  if [ "$OS_OK" != "1" ]; then
    if [ "${CARBON_ALLOW_NON_UBUNTU:-0}" = "1" ]; then
      echo "warning: detected '${PRETTY_NAME:-${ID:-unknown}}' — Carbon Panel officially supports Ubuntu 22.04/24.04 LTS and Debian 12/13; continuing because CARBON_ALLOW_NON_UBUNTU=1" >&2
    else
      echo "error: Carbon Panel supports Ubuntu 22.04/24.04 LTS and Debian 12/13 (detected '${PRETTY_NAME:-${ID:-unknown}}'). Set CARBON_ALLOW_NON_UBUNTU=1 to override." >&2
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

if [ -n "${CARBON_DOWNLOAD_BASE:-}" ]; then
  BASE="${CARBON_DOWNLOAD_BASE%/}"
elif [ "$VERSION" = "latest" ]; then
  BASE="https://github.com/${REPO}/releases/latest/download"
else
  BASE="https://github.com/${REPO}/releases/download/${VERSION}"
fi

TMP="$(mktemp -d)"

OLD_VERSION=""
if [ -x "$BIN" ]; then
  OLD_VERSION="$("$BIN" version 2>/dev/null || true)"
fi

# ---- Preflight: existing install, listeners, proxy coexistence -------------
listener_lines() {
  # `ss -ltnp` is present on Ubuntu by default (iproute2).
  ss -ltnp 2>/dev/null || true
}

PROXY_OTHER=""
if command -v ss >/dev/null 2>&1; then
  LSN="$(listener_lines)"
  if printf '%s\n' "$LSN" | grep -Eq ':(80|443)[[:space:]].*(caddy|apache2|httpd)'; then
    PROXY_OTHER="$(printf '%s\n' "$LSN" | grep -E ':(80|443)[[:space:]].*(caddy|apache2|httpd)' | head -n 1 | sed 's/.*users:((//; s/".*//')"
    echo "==> Preflight: existing reverse proxy on :80/:443 (${PROXY_OTHER:-caddy/apache}); Carbon will not install or start its own Nginx."
  fi
  if [ -z "$PROXY_OTHER" ] && printf '%s\n' "$LSN" | grep -Eq ':(80|443)[[:space:]].*nginx'; then
    echo "==> Preflight: Nginx is already serving :80/:443; Carbon will reuse it for published sites."
  fi
  # First install defaults to 127.0.0.1:18080; warn (don't fail) if something
  # else already owns that port so the operator knows where to look if the
  # health check fails.
  if [ -z "$OLD_VERSION" ] && printf '%s\n' "$LSN" | grep -Eq ':(18080)[[:space:]]'; then
    echo "warning: port 18080 is already in use by another process; Carbon's default bind will fail unless you set CARBON_BIND (e.g. 127.0.0.1:18081) or free the port." >&2
  fi
fi
if [ -n "$OLD_VERSION" ]; then
  echo "==> Preflight: existing install detected (${OLD_VERSION}); this run will upgrade it."
fi

ensure_apt() {
  if command -v apt-get >/dev/null 2>&1; then
    DEBIAN_FRONTEND=noninteractive apt-get update -qq
    return 0
  fi
  return 1
}

# ---- Release download ------------------------------------------------------
# Return codes: 0 = verified, 42 = release/asset does not exist (HTTP 404),
# 1 = integrity or network failure (fail closed, never fall back to source).
download_release() {
  echo "==> Downloading ${ART} (${VERSION}) from ${BASE}"
  local rc=0
  curl -fsSL --retry 3 -o "$TMP/$ART" "$BASE/$ART" || rc=$?
  if [ "$rc" -ne 0 ]; then
    # curl exit 22 = HTTP >= 400 (typical for a missing release/asset).
    if [ "$rc" -eq 22 ]; then return 42; fi
    echo "error: downloading ${ART} (${VERSION}) failed (curl exit ${rc})" >&2
    return 1
  fi
  rc=0
  curl -fsSL --retry 3 -o "$TMP/$ART.sha256" "$BASE/$ART.sha256" || rc=$?
  if [ "$rc" -ne 0 ]; then
    rm -f "$TMP/$ART"
    if [ "$rc" -eq 22 ]; then
      return 42
    fi
    echo "error: downloading ${ART}.sha256 failed (curl exit ${rc}); aborting install" >&2
    return 1
  fi
  if ! (cd "$TMP" && sha256sum -c "$ART.sha256"); then
    echo "error: SHA-256 checksum verification FAILED for ${ART} (${VERSION}); refusing to install" >&2
    rm -f "$TMP/$ART"
    return 1
  fi
  # curl creates the asset 0644; make the verified candidate executable (it is
  # run for `version` below and later installed to $BIN).
  chmod 0755 "$TMP/$ART"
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
  # Optional keyless cosign verification of the release .sig/.pem emitted by
  # .github/workflows/release.yml (verify against the release workflow OIDC
  # identity on github.com).
  if [ "${CARBON_VERIFY_COSIGN:-0}" = "1" ]; then
    if ! command -v cosign >/dev/null 2>&1; then
      echo "error: CARBON_VERIFY_COSIGN=1 but cosign is not installed; aborting" >&2
      return 1
    fi
    curl -fsSL -o "$TMP/$ART.sig" "$BASE/$ART.sig" || {
      echo "error: .sig signature unavailable for ${ART} (${VERSION}); aborting" >&2
      return 1
    }
    curl -fsSL -o "$TMP/$ART.pem" "$BASE/$ART.pem" || {
      echo "error: .pem certificate unavailable for ${ART} (${VERSION}); aborting" >&2
      return 1
    }
    cosign verify-blob \
      --certificate "$TMP/$ART.pem" \
      --signature "$TMP/$ART.sig" \
      --certificate-identity-regexp "^https://github\\.com/${REPO}/\\.github/workflows/release\\.yml@.*" \
      --certificate-oidc-issuer https://token.actions.githubusercontent.com \
      "$TMP/$ART" || return 1
  fi
}

# ---- Source build fallback -------------------------------------------------
# The locked UI toolchain requires Node 22.22+, 24.15+, or >=26.
node_version_ok() {
  command -v node >/dev/null 2>&1 || return 1
  local v major minor
  v="$(node -v 2>/dev/null | sed 's/^v//')"
  major="$(printf '%s' "$v" | cut -d. -f1)"
  minor="$(printf '%s' "$v" | cut -d. -f2)"
  case "$major" in ''|*[!0-9]*) return 1 ;; esac
  case "$minor" in ''|*[!0-9]*) minor=0 ;; esac
  if [ "$major" -ge 26 ]; then return 0; fi
  if [ "$major" -eq 24 ] && [ "$minor" -ge 15 ]; then return 0; fi
  if [ "$major" -eq 22 ] && [ "$minor" -ge 22 ]; then return 0; fi
  return 1
}

ensure_node() {
  if node_version_ok && command -v npm >/dev/null 2>&1; then
    return 0
  fi
  echo "==> Installing Node.js 22 (required to build the embedded UI)"
  if ! command -v curl >/dev/null 2>&1 || ! command -v apt-get >/dev/null 2>&1; then
    echo "error: need apt-get + curl to install Node.js 22; install Node 22.22+, 24.15+ or 26+ and re-run" >&2
    return 1
  fi
  ensure_apt
  DEBIAN_FRONTEND=noninteractive apt-get install -y -qq ca-certificates curl gnupg
  curl -fsSL https://deb.nodesource.com/setup_22.x | bash -
  DEBIAN_FRONTEND=noninteractive apt-get install -y -qq nodejs
  if ! node_version_ok; then
    echo "error: Node.js 22.22+ / 24.15+ / 26+ is required to build from source (found $(node -v 2>/dev/null || echo none))" >&2
    return 1
  fi
}

ensure_build_tools() {
  echo "==> Checking build toolchain (source build)"
  local missing=""
  for tool in curl tar gcc pkg-config; do
    command -v "$tool" >/dev/null 2>&1 || missing="${missing:+$missing }$tool"
  done
  if [ -n "$missing" ]; then
    if command -v apt-get >/dev/null 2>&1; then
      ensure_apt
      DEBIAN_FRONTEND=noninteractive apt-get install -y -qq \
        ca-certificates curl build-essential pkg-config libssl-dev
    else
      echo "error: missing build tools (${missing[*]}) and apt-get is unavailable; install them manually" >&2
      return 1
    fi
  fi
  ensure_node
  if ! command -v cargo >/dev/null 2>&1; then
    echo "==> Installing Rust toolchain via rustup"
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
    # shellcheck disable=SC1091
    . "$HOME/.cargo/env"
  fi
  # Rust release builds of Carbon need a few GB of RAM/disk; warn early.
  local mem_kb avail_kb
  mem_kb="$(awk '/MemTotal/ {print $2}' /proc/meminfo 2>/dev/null || echo 0)"
  avail_kb="$(df -Pk /tmp | awk 'NR==2 {print $4}' 2>/dev/null || echo 0)"
  if [ "${mem_kb:-0}" -gt 0 ] && [ "$mem_kb" -lt 1800000 ]; then
    echo "warning: less than ~1.8 GiB RAM detected; the source build may fail or be killed by the OOM killer. Prefer a published release (CARBON_INSTALL_MODE=release)." >&2
  fi
  if [ "${avail_kb:-0}" -gt 0 ] && [ "$avail_kb" -lt 5000000 ]; then
    echo "warning: less than ~5 GiB free disk in /tmp; the source build may run out of space." >&2
  fi
}

build_from_source() {
  echo "==> Building from source (${VERSION}); this can take 20-40 minutes on a small VPS"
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
  RESOLVED_REF="$SRC_REF"
}

# Resolve the tag behind `latest` so the systemd unit is fetched from the same
# commit as the binary (never a moving branch when a release was downloaded).
resolve_release_tag() {
  [ -n "$RESOLVED_REF" ] && return 0
  if [ "$VERSION" != "latest" ]; then
    RESOLVED_REF="$VERSION"
    return 0
  fi
  if [ -z "${CARBON_DOWNLOAD_BASE:-}" ]; then
    local eff
    eff="$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/${REPO}/releases/latest" 2>/dev/null || true)"
    case "$eff" in
      */tag/v*) RESOLVED_REF="${eff##*/}" ;;
    esac
  fi
}

if [ "$MODE" = "source" ]; then
  build_from_source
else
  DL_RC=0
  download_release || DL_RC=$?
  if [ "$DL_RC" -eq 0 ]; then
    resolve_release_tag
  elif [ "$DL_RC" -eq 42 ] && [ "$MODE" = "auto" ]; then
    echo "warning: no published release found for ${VERSION}; falling back to a source build" >&2
    build_from_source
  elif [ "$DL_RC" -eq 42 ]; then
    echo "error: no published release found for ${VERSION} and CARBON_INSTALL_MODE=release" >&2
    exit 1
  else
    echo "error: release verification failed for ${VERSION}; refusing to install (set CARBON_INSTALL_MODE=source to build from source)" >&2
    exit 1
  fi
fi

"$TMP/$ART" version

# ---- Install binary (keep previous as .bak for rollback) -------------------
# Stage beside the destination and rename: an atomic rename over a running
# executable never hits ETXTBSY (truncating /usr/local/bin/carbon in place
# while carbon.service is running would).
install -d -m 0755 "$(dirname "$BIN")"
if [ -f "$BIN" ]; then
  echo "==> Backing up previous binary to ${BIN}.bak (rollback: cp ${BIN}.bak $BIN && systemctl restart carbon)"
  cp "$BIN" "${BIN}.bak"
fi
install -m 0755 "$TMP/$ART" "${BIN}.new"
mv -f "${BIN}.new" "$BIN"

# ---- Runtime dependencies --------------------------------------------------
ensure_runtime_deps() {
  [ "${CARBON_SKIP_DEPS:-0}" = "1" ] && return 0
  echo "==> Ensuring runtime dependencies (docker, compose, nginx, git, curl, openssl, zip, rclone, python3)"
  local missing=""
  for tool in docker git curl openssl unzip zip rclone python3; do
    command -v "$tool" >/dev/null 2>&1 || missing="${missing:+$missing }$tool"
  done
  local want_compose=1
  if command -v docker >/dev/null 2>&1 && docker compose version >/dev/null 2>&1; then
    want_compose=0
  fi
  local want_nginx=1
  if [ -n "$PROXY_OTHER" ]; then
    want_nginx=0
  fi
  if [ "$want_nginx" = "1" ] && ! command -v nginx >/dev/null 2>&1; then
    missing="${missing:+$missing }nginx"
  fi
  if [ -n "$missing" ] && command -v apt-get >/dev/null 2>&1; then
    ensure_apt
    local pkgs=""
    for tool in $missing; do
      case "$tool" in
        docker)  pkgs="$pkgs docker.io" ;;
        nginx)   pkgs="$pkgs nginx" ;;
        git)     pkgs="$pkgs git" ;;
        curl)    pkgs="$pkgs curl" ;;
        openssl) pkgs="$pkgs openssl" ;;
        zip)     pkgs="$pkgs zip" ;;
        unzip)   pkgs="$pkgs unzip" ;;
        rclone)  pkgs="$pkgs rclone" ;;
        python3) pkgs="$pkgs python3" ;;
      esac
    done
    # shellcheck disable=SC2086
    DEBIAN_FRONTEND=noninteractive apt-get install -y -qq $pkgs ca-certificates
  fi
  if [ "$want_compose" = "1" ] && command -v apt-get >/dev/null 2>&1; then
    local compose_pkg=""
    if apt-cache show docker-compose-v2 >/dev/null 2>&1; then
      compose_pkg="docker-compose-v2"
    elif apt-cache show docker-compose-plugin >/dev/null 2>&1; then
      compose_pkg="docker-compose-plugin"
    fi
    if [ -n "$compose_pkg" ]; then
      DEBIAN_FRONTEND=noninteractive apt-get install -y -qq "$compose_pkg" || true
    fi
    # Fallback for older distros: install the official compose plugin binary.
    if ! docker compose version >/dev/null 2>&1 && command -v docker >/dev/null 2>&1; then
      local arch
      arch="$(uname -m)"
      case "$arch" in aarch64|arm64) arch="aarch64" ;; *) arch="x86_64" ;; esac
      install -d -m 0755 /usr/local/lib/docker/cli-plugins
      if curl -fsSL --retry 3 -o /usr/local/lib/docker/cli-plugins/docker-compose \
        "https://github.com/docker/compose/releases/latest/download/docker-compose-linux-${arch}"; then
        chmod 0755 /usr/local/lib/docker/cli-plugins/docker-compose
      else
        echo "warning: could not install docker compose plugin; Compose stacks will not work until 'docker compose' is available" >&2
      fi
    fi
  fi
  if command -v docker >/dev/null 2>&1; then
    systemctl enable --now docker >/dev/null 2>&1 || true
  fi
  if [ "$want_nginx" = "1" ] && command -v nginx >/dev/null 2>&1; then
    systemctl enable --now nginx >/dev/null 2>&1 || true
  elif [ -n "$PROXY_OTHER" ]; then
    echo "==> Skipping Nginx enable: ${PROXY_OTHER} already owns :80/:443. Carbon will detect it and use its coexistence path."
  fi
  install -d -m 0755 /var/lib/carbon/acme-webroot
  install -d -m 0700 "$DATA_DIR"
}
ensure_runtime_deps

# ---- Agent exec-sandbox image ----------------------------------------------
# A real coding sandbox needs git, node, python and build basics, and must run
# as the workspace owner so bind-mounted files are writable. Built locally so
# first agent commands don't pay a surprise docker-pull.
ensure_sandbox_image() {
  [ "${CARBON_SKIP_DEPS:-0}" = "1" ] && return 0
  [ "${CARBON_SKIP_SANDBOX_IMAGE:-0}" = "1" ] && return 0
  command -v docker >/dev/null 2>&1 || return 0
  local tag="${CARBON_EXEC_SANDBOX_IMAGE:-carbon-exec-sandbox:latest}"
  local dockerfile="$(dirname "$0")/sandbox.Dockerfile"
  if docker image inspect "$tag" >/dev/null 2>&1; then
    return 0
  fi
  if [ -f "$dockerfile" ]; then
    echo "==> Building agent sandbox image ${tag} (contains git, node, python, build tools)"
    if docker build -q -t "$tag" -f "$dockerfile" "$(dirname "$dockerfile")" >/dev/null; then
      return 0
    fi
  fi
  # Fallback: pull a maintained batteries-included dev image.
  echo "==> Pulling agent sandbox image ${tag}"
  docker pull -q "$tag" >/dev/null 2>&1 || echo "warning: could not build/pull sandbox image ${tag}; the first sandboxed command may fail until it is available" >&2
}
ensure_sandbox_image

# ---- systemd unit ----------------------------------------------------------
SKIP_SYSTEMD="${CARBON_SKIP_SYSTEMD:-0}"
if [ "$SKIP_SYSTEMD" != "1" ]; then
  echo "==> Installing systemd unit"
  UNIT_SRC="$(dirname "$0")/carbon.service"
  if [ -f "$UNIT_SRC" ]; then
    install -m 0644 "$UNIT_SRC" /etc/systemd/system/carbon.service
  else
    # Piped install (curl | sudo bash): fetch the unit from the exact commit
    # the binary came from (resolved tag for releases, matching ref for source
    # builds) — never a moving branch when a release was downloaded.
    UNIT_REF="$RESOLVED_REF"
    if [ -z "$UNIT_REF" ]; then
      echo "error: could not resolve the release tag to fetch carbon.service; pass an explicit version tag (e.g. v3.0.0)" >&2
      exit 1
    fi
    curl -fsSL -o /etc/systemd/system/carbon.service \
      "https://raw.githubusercontent.com/${REPO}/${UNIT_REF}/packaging/carbon.service"
  fi
  systemctl daemon-reload
fi

# ---- Stop service briefly for a consistent state backup --------------------
# state.redb is authoritative (config.json is only a mirror), so state is
# copied after stopping the old process rather than from under a live DB.
if [ "$SKIP_SYSTEMD" != "1" ] && command -v systemctl >/dev/null 2>&1; then
  if systemctl is-active --quiet carbon.service; then
    SERVICE_WAS_ACTIVE=1
    systemctl stop carbon.service
  fi
fi

# ---- Standard data directory + legacy migration ----------------------------
# Production data lives in /var/lib/carbon/data. Older installs kept it under
# the operator home (/root/server-data) or the legacy board path; move it once
# when the standard location is still empty.
install -d -m 0700 "$DATA_DIR"
if [ "$DATA_DIR" = "/var/lib/carbon/data" ]; then
  for cand in /home/arduino/server-data /root/server-data "${HOME:-/root}/server-data"; do
    [ "$cand" = "$DATA_DIR" ] && continue
    if [ -d "$cand" ] && [ -z "$(ls -A "$DATA_DIR" 2>/dev/null)" ]; then
      echo "==> Migrating existing data ${cand} -> ${DATA_DIR}"
      cp -a "$cand/." "$DATA_DIR/" 2>/dev/null || \
        echo "warning: could not copy all data from ${cand}; old files were left in place" >&2
      break
    fi
  done
fi

# Persist a custom data directory (and optional panel TLS onboarding) for the
# systemd service via the unit's EnvironmentFile.
upsert_env() {
  local key="$1" val="$2" file="${CONFIG_DIR}/carbon.env"
  [ -z "$val" ] && return 0
  mkdir -p "$CONFIG_DIR"
  if [ -f "$file" ]; then
    grep -v "^${key}=" "$file" > "${file}.tmp" 2>/dev/null || true
    mv -f "${file}.tmp" "$file"
  fi
  printf '%s=%s\n' "$key" "$val" >> "$file"
  chmod 0600 "$file"
}
if [ "$DATA_DIR" != "/var/lib/carbon/data" ]; then
  upsert_env CARBON_DATA_DIR "$DATA_DIR"
fi
if [ -n "${CARBON_PANEL_DOMAIN:-}" ]; then
  upsert_env CARBON_PANEL_DOMAIN "$CARBON_PANEL_DOMAIN"
fi
if [ -n "${CARBON_ACME_EMAIL:-}" ]; then
  upsert_env CARBON_ACME_EMAIL "$CARBON_ACME_EMAIL"
fi

# ---- First-run init / config backup ---------------------------------------
CONFIG_BACKUP_DIR=""
if [ ! -f "$CONFIG_DIR/config.json" ]; then
  ADMIN_PASSWORD="${CARBON_ADMIN_PASSWORD:-}"
  if [ -z "$ADMIN_PASSWORD" ] && [ -n "${CARBON_ADMIN_PASSWORD_FILE:-}" ] && [ -r "${CARBON_ADMIN_PASSWORD_FILE}" ]; then
    ADMIN_PASSWORD="$(cat "${CARBON_ADMIN_PASSWORD_FILE}")"
  fi
  if [ -z "$ADMIN_PASSWORD" ]; then
    echo "==> No config yet and no CARBON_ADMIN_PASSWORD: starting in loopback-only setup mode."
    echo "    1. Forward port 18080 over SSH:  ssh -L 18080:127.0.0.1:18080 <user>@<this-host>"
    echo "    2. Grab the one-time setup token: sudo journalctl -u carbon | grep 'setup token'"
    echo "    3. Open http://127.0.0.1:18080/ and complete the wizard."
    echo "    4. To reach the panel from other machines, add a panel domain or Cloudflare Tunnel"
    echo "       under Settings, or set CARBON_PUBLIC_URL / run: sudo carbon set-public-url --url https://panel.example.com"
  else
    BIND="${CARBON_BIND:-127.0.0.1:18080}"
    echo "==> Initialising panel at ${BIND} (set CARBON_BIND=0.0.0.0:18080 only behind a firewall/tunnel)"
    INIT_ARGS=(init --user "${CARBON_ADMIN_USER:-admin}" --password-stdin --bind "$BIND")
    if [ -n "${CARBON_PUBLIC_URL:-}" ]; then
      INIT_ARGS+=(--public-url "$CARBON_PUBLIC_URL")
    fi
    # Pass the password over stdin so it never appears in argv / shell history.
    printf '%s' "$ADMIN_PASSWORD" | "$BIN" "${INIT_ARGS[@]}"
  fi
else
  STAMP="$(date +%Y%m%d-%H%M%S)"
  BACKUP_ROOT="${CONFIG_DIR}/backups"
  CONFIG_BACKUP_DIR="${BACKUP_ROOT}/full-${STAMP}"
  mkdir -p "$CONFIG_BACKUP_DIR"
  # Full snapshot of every config-dir entry (secret.key, mcp tokens,
  # approvals, undo history, activity, backup policies, ...), excluding the
  # backups directory itself.
  find "$CONFIG_DIR" -mindepth 1 -maxdepth 1 ! -name backups \
    -exec cp -a {} "$CONFIG_BACKUP_DIR/" \; 2>/dev/null || true
  # Flat copies kept for compatibility with older rollback docs/tests.
  for state_file in config.json state.redb; do
    if [ -f "${CONFIG_DIR}/${state_file}" ]; then
      cp -p "${CONFIG_DIR}/${state_file}" "${BACKUP_ROOT}/${state_file}.bak-${STAMP}" 2>/dev/null || true
    fi
  done
  # Retention: keep the 10 most recent full snapshots and flat copies.
  ls -1dt "$BACKUP_ROOT"/full-* 2>/dev/null | tail -n +11 | xargs -r rm -rf
  for state_file in config.json state.redb; do
    ls -1t "$BACKUP_ROOT/${state_file}".bak-* 2>/dev/null | tail -n +11 | xargs -r rm -f
  done
  echo "==> Existing state found at ${CONFIG_DIR} - keeping it (backup: ${CONFIG_BACKUP_DIR})"
fi

if [ "$SKIP_SYSTEMD" = "1" ]; then
  echo "==> CARBON_SKIP_SYSTEMD=1: skipping service enable/restart and health check"
  exit 0
fi

if [ "$SERVICE_WAS_ACTIVE" = "1" ]; then
  echo "==> Restarting carbon.service (upgrade)"
  systemctl start carbon.service
else
  echo "==> Enabling and starting carbon.service"
  systemctl enable carbon.service >/dev/null 2>&1 || true
  systemctl restart carbon.service
fi
SERVICE_STARTED=1
sleep 1

# Resolve the address to probe from the saved config (wildcard binds are
# probed on loopback). Parsed with Python when available, sed fallback.
config_bind() {
  local file="${CONFIG_DIR}/config.json"
  [ -r "$file" ] || return 0
  if command -v python3 >/dev/null 2>&1; then
    python3 - "$file" <<'PY' 2>/dev/null || true
import json, sys
try:
    with open(sys.argv[1], encoding="utf-8") as f:
        bind = json.load(f).get("bind")
    if isinstance(bind, str):
        sys.stdout.write(bind)
except Exception:
    pass
PY
  else
    sed -n 's/.*"bind"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$file" 2>/dev/null | head -n 1
  fi
}
BIND="$(config_bind)"
BIND="${BIND:-${CARBON_BIND:-127.0.0.1:18080}}"
PROBE="$BIND"
case "$PROBE" in
  0.0.0.0:*) PROBE="127.0.0.1:${PROBE#0.0.0.0:}" ;;
  \[::\]:*)  PROBE="[::1]:${PROBE#\[::\]:}" ;;
  :::*)     PROBE="[::1]:${PROBE#:::}" ;;
esac
probe_livez() {
  local tries
  for tries in 1 2 3 4 5; do
    if curl -fsS --max-time 3 "http://${PROBE}/livez" >/dev/null 2>&1; then
      return 0
    fi
    sleep 1
  done
  return 1
}
if probe_livez; then
  NEW_VERSION="$("$BIN" version 2>/dev/null || true)"
  if [ -n "$OLD_VERSION" ] && [ "$OLD_VERSION" != "$NEW_VERSION" ]; then
    echo "OK: upgraded ${OLD_VERSION} -> ${NEW_VERSION}; carbon is up at http://${BIND}/"
  else
    echo "OK: Carbon Panel is up at http://${BIND}/ (${NEW_VERSION})"
  fi
  echo "    Next: reach the panel securely (panel domain = Nginx + Let's Encrypt, or Cloudflare Tunnel),"
  echo "    then pair your agent from Agents → Pair & Setup. See docs/OPERATIONS.md."
else
  echo "error: health check at http://${PROBE}/livez failed after starting carbon.service" >&2
  journalctl -u carbon -n 30 --no-pager 2>/dev/null | sed 's/^/    /' >&2 || true
  if [ -f "${BIN}.bak" ]; then
    echo "==> Rolling back to previous binary (${BIN}.bak)" >&2
    install -m 0755 "${BIN}.bak" "${BIN}.new"
    mv -f "${BIN}.new" "$BIN"
    if [ -n "$CONFIG_BACKUP_DIR" ] && [ -d "$CONFIG_BACKUP_DIR" ]; then
      find "$CONFIG_BACKUP_DIR" -mindepth 1 -maxdepth 1 \
        -exec cp -a {} "$CONFIG_DIR/" \; 2>/dev/null || true
    fi
    systemctl restart carbon.service >/dev/null 2>&1 || true
    if probe_livez; then
      echo "error: upgrade failed; rolled back to the previous version and pre-upgrade state." >&2
    else
      echo "error: upgrade failed and the rolled-back service is still unhealthy. Inspect: journalctl -u carbon -n 50" >&2
    fi
  else
    systemctl stop carbon.service >/dev/null 2>&1 || true
    echo "error: fresh install failed its health check; service stopped. Inspect: journalctl -u carbon -n 50" >&2
  fi
  exit 1
fi
