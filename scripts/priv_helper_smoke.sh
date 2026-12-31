#!/usr/bin/env bash
# End-to-end smoke test for the privileged Nginx helper (run as root on a
# host with Nginx). Installs a throwaway vhost on :18099, curls it, removes it.
#
#   sudo bash scripts/priv_helper_smoke.sh [/path/to/carbon-priv-helper]
set -euo pipefail

H="${1:-/root/carbon/carbon-server/target-linux/debug/carbon-priv-helper}"
[ -x "$H" ] || { echo "helper not executable: $H" >&2; exit 2; }

echo "--- invalid file name rejected ---"
if echo x | "$H" nginx-install-conf --file-name '../evil.conf' 2>/dev/null; then
  echo "FAIL: accepted traversal name" >&2
  exit 1
fi
echo "rejected-ok"

echo "--- install throwaway vhost on :18099 ---"
cat <<'EOF' | "$H" nginx-install-conf --file-name carbon-helper-test.conf
server {
    listen 18099;
    server_name helper-test;
    location / { return 200 "helper-ok\n"; }
}
EOF
sleep 1
BODY="$(curl -fsS --max-time 5 http://127.0.0.1:18099/ | tr -d '\r\n')"
echo "curl body: $BODY"
[ "$BODY" = "helper-ok" ] || { echo "FAIL: unexpected body" >&2; exit 1; }

echo "--- remove vhost ---"
"$H" nginx-remove-conf --file-name carbon-helper-test.conf
sleep 1
if curl -fsS --max-time 3 http://127.0.0.1:18099/ >/dev/null 2>&1; then
  echo "FAIL: vhost still serving after remove" >&2
  exit 1
fi
if ls /etc/nginx/conf.d/carbon-helper-test* >/dev/null 2>&1; then
  echo "FAIL: config files left behind" >&2
  exit 1
fi
echo "removed-ok"
echo "HELPER SMOKE OK"
