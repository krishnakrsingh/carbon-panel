#!/usr/bin/env bash
# demo_wsl.sh — run the automated WSL2 + Pebble golden path for Carbon Panel.
#
# This is the scripted backbone of docs/launch/demo_60s.md. It deliberately does
# NOT re-implement any validation logic: it locates a Linux carbon binary and
# execs the existing scripts/vps_golden_path.py with the WSL/Pebble flags.
#
# The run uses REAL Docker + Nginx and the Pebble ACME test CA (no public VPS,
# no real domain) and exercises:
#   launch_app -> Postgres on the shared carbon-apps network -> Nginx ->
#   HTTP-01 TLS (Pebble) -> create_backup -> mutate -> restore_db_backup ->
#   undo_change (containers/volume/site/policy/pipeline removed).
#
# REQUIREMENTS (inside WSL Ubuntu 22.04/24.04):
#   * root (or a sudo-capable user) — the validator controls docker/nginx
#   * docker + nginx installed and the docker daemon running
#   * a Linux carbon binary with the UI embedded. Build one from the repo root
#     (build the UI FIRST so rust-embed can find carbon-ui/dist):
#
#       ( cd carbon-ui && npm ci && npm run build )
#       docker run --rm -v "$PWD":/src -w /src/carbon-server \
#         -e CARGO_TARGET_DIR=/src/carbon-server/target-linux \
#         rust:1-bookworm cargo build --locked
#
#     The binary then lands at:
#       carbon-server/target-linux/debug/carbon
#
# USAGE:
#   bash scripts/demo_wsl.sh                          # auto-find binary
#   bash scripts/demo_wsl.sh /path/to/carbon          # explicit binary
#   CARBON_BIN=/path/to/carbon bash scripts/demo_wsl.sh
#   GOLDEN_ARGS="--keep-resources" bash scripts/demo_wsl.sh   # extra flags
#
# The validator is always called with: --local --pebble --keep-log
# (--keep-log leaves the temp dir + server.log and prints their paths, which
# is useful for the recording and for golden-path bug reports).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
SELF="$SCRIPT_DIR/$(basename "${BASH_SOURCE[0]}")"

# --- locate a Linux carbon binary -------------------------------------------
BIN="${1:-${CARBON_BIN:-}}"

if [ -z "$BIN" ]; then
  # Keep this candidate order in sync with scripts/remote_golden_path.py.
  for cand in \
    "$REPO_ROOT/carbon-server/target-linux/debug/carbon" \
    "$REPO_ROOT/carbon-server/target-linux/release/carbon" \
    "$REPO_ROOT/carbon-server/target/release/carbon" \
    "$REPO_ROOT/carbon-server/target/debug/carbon"; do
    if [ -f "$cand" ]; then
      BIN="$cand"
      break
    fi
  done
fi

if [ -z "${BIN:-}" ] || [ ! -f "$BIN" ]; then
  cat >&2 <<'EOF'
error: no Linux carbon binary found.

Build one from the repo root. Build the UI FIRST so rust-embed finds
carbon-ui/dist at compile time:

  ( cd carbon-ui && npm ci && npm run build )
  docker run --rm -v "$PWD":/src -w /src/carbon-server \
    -e CARGO_TARGET_DIR=/src/carbon-server/target-linux \
    rust:1-bookworm cargo build --locked

Then re-run this script, or pass the binary explicitly:

  bash scripts/demo_wsl.sh carbon-server/target-linux/debug/carbon
EOF
  exit 2
fi

# Make a relative path absolute before any directory change / re-exec.
case "$BIN" in
  /*) : ;;
  *)  BIN="$PWD/$BIN" ;;
esac

# A common WSL mistake is pointing at the Windows carbon.exe under /mnt/c.
# The validator must exec a Linux ELF binary (it also runs apt/docker/nginx).
if command -v file >/dev/null 2>&1; then
  KIND="$(file -b "$BIN" 2>/dev/null || true)"
  case "$KIND" in
    *ELF*) : ;;
    *)
      echo "error: $BIN is not a Linux ELF binary (file says: ${KIND:-unknown})." >&2
      echo "       Build a Linux binary with the rust:1-bookworm command above." >&2
      exit 2
      ;;
  esac
fi

# The validator requires euid 0. Re-exec under sudo for a smooth recording.
if [ "$(id -u)" -ne 0 ]; then
  if command -v sudo >/dev/null 2>&1; then
    echo "[demo] not root — re-running via sudo (you may be prompted for your password)..."
    exec sudo -E bash "$SELF" "$BIN"
  fi
  echo "error: this demo must run as root (it controls docker/nginx); install sudo or switch to root." >&2
  exit 2
fi

echo "=============================================================="
echo " Carbon Panel — 60-second demo backbone (WSL2 + Pebble)"
echo " repo   : $REPO_ROOT"
echo " binary : $BIN"
echo " path   : launch_app -> TLS -> backup -> mutate -> restore -> undo"
echo " note   : the automated validator mints a non-approval token, so"
echo "          it does NOT click the approval gate. Record the approval"
echo "          and audit beats separately — see docs/launch/demo_60s.md."
echo "=============================================================="

cd "$REPO_ROOT"

# GOLDEN_ARGS is intentionally word-split so callers can append validator flags.
# shellcheck disable=SC2086
exec python3 scripts/vps_golden_path.py \
  --binary "$BIN" \
  --local \
  --pebble \
  --keep-log \
  ${GOLDEN_ARGS:-}
