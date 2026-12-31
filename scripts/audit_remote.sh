#!/usr/bin/env bash
# Run the READ-ONLY VPS audit over SSH with a hidden password prompt.
#
#   bash scripts/audit_remote.sh [host] [ssh_user] [ssh_port]
#
# The report is printed and saved to audit-vps-<host>.txt in the repo root.
# The password is read with no echo and is never written to disk or argv.
set -euo pipefail

HOST="${1:-${CARBON_VPS_HOST:-45.195.129.27}}"
SSH_USER="${2:-${CARBON_VPS_USER:-root}}"
SSH_PORT="${3:-${CARBON_VPS_PORT:-22}}"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
AUDIT="$SCRIPT_DIR/audit_vps_readonly.sh"
OUT="$SCRIPT_DIR/../audit-vps-${HOST}.txt"

if [ ! -f "$AUDIT" ]; then
  echo "error: audit script not found: $AUDIT" >&2
  exit 2
fi

if ! command -v sshpass >/dev/null 2>&1; then
  echo "[audit] sshpass not found; installing..."
  if command -v apt-get >/dev/null 2>&1; then
    apt-get update -qq && apt-get install -y -qq sshpass
  elif command -v brew >/dev/null 2>&1; then
    brew install sshpass
  else
    echo "error: please install sshpass manually and re-run." >&2
    exit 2
  fi
fi

# If an SSH key/agent already works, no password is needed.
if ssh -p "$SSH_PORT" -o BatchMode=yes -o ConnectTimeout=8 \
     -o StrictHostKeyChecking=accept-new "${SSH_USER}@${HOST}" true 2>/dev/null; then
  echo "[audit] key/agent auth works; running audit..."
  ssh -p "$SSH_PORT" -o StrictHostKeyChecking=accept-new \
    "${SSH_USER}@${HOST}" 'bash -s' < "$AUDIT" | tee "$OUT"
else
  read -r -s -p "Password for ${SSH_USER}@${HOST} (input hidden): " PW
  echo
  if [ -z "${PW:-}" ]; then
    echo "error: empty password" >&2
    exit 2
  fi
  export SSHPASS="$PW"
  sshpass -e ssh -p "$SSH_PORT" \
    -o StrictHostKeyChecking=accept-new \
    -o ConnectTimeout=15 \
    -o PreferredAuthentications=password,keyboard-interactive \
    -o PubkeyAuthentication=no \
    "${SSH_USER}@${HOST}" 'bash -s' < "$AUDIT" | tee "$OUT"
  unset SSHPASS PW
fi

echo
echo "[audit] report saved to: $OUT"
echo "[audit] tell Carbon the audit is done and it will analyze this file."
