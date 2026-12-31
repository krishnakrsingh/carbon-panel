#!/usr/bin/env bash
# Read-only VPS audit for Carbon Panel.
#
# Makes NO changes: no installs, no restarts, no writes outside the SSH
# session. Safe to run on a box that already hosts live applications.
#
# Usage:
#   ssh root@<host> 'bash -s' < scripts/audit_vps_readonly.sh
set -u

line() { printf '\n===== %s =====\n' "$1"; }

line "identity"
date -u 2>/dev/null || true
hostname 2>/dev/null || true
(. /etc/os-release 2>/dev/null && echo "os: $PRETTY_NAME") || true
uname -srm 2>/dev/null || true
systemd-detect-virt 2>/dev/null | sed 's/^/virt: /' || true
id 2>/dev/null || true
uptime 2>/dev/null || true

line "resources"
echo "cpus: $(nproc 2>/dev/null || echo ?)"
free -h 2>/dev/null || true
df -h -x tmpfs -x devtmpfs 2>/dev/null || df -h 2>/dev/null | head -15

line "network addresses"
ip -brief addr 2>/dev/null || ip addr 2>/dev/null | head -30
echo "-- default route --"
ip route 2>/dev/null | head -5 || true
echo "-- egress public IP --"
(curl -fsS --max-time 8 https://api.ipify.org 2>/dev/null || echo "egress-http-failed")
echo

line "listening TCP ports"
ss -ltnp 2>/dev/null | awk 'NR==1 || $4 ~ /:(22|80|443|3000|3306|5432|5433|6379|8080|8443|27017)$/' || ss -ltnp 2>/dev/null | head -30

line "firewall"
ufw status 2>/dev/null || echo "ufw: not present/inactive"
echo "-- iptables filter rules (first 30) --"
iptables -S 2>/dev/null | head -30 || echo "iptables: unavailable"
echo "-- nft ruleset (first 40) --"
nft list ruleset 2>/dev/null | head -40 || echo "nft: unavailable"

line "nginx"
if command -v nginx >/dev/null 2>&1; then
  nginx -v 2>&1 || true
  systemctl is-active nginx 2>/dev/null | sed 's/^/active: /' || true
  echo "-- config test --"
  nginx -t 2>&1 || true
  echo "-- sites-enabled --"
  ls -la /etc/nginx/sites-enabled 2>/dev/null || echo "none"
  echo "-- conf.d --"
  ls -la /etc/nginx/conf.d 2>/dev/null || echo "none"
  echo "-- server_names --"
  grep -RhsE '^[[:space:]]*server_name' /etc/nginx/sites-enabled /etc/nginx/conf.d 2>/dev/null \
    | sed 's/^[[:space:]]*//' | sort -u | head -40 || true
else
  echo "nginx: not installed"
fi

line "other web servers / proxies"
for b in apache2 httpd caddy traefik haproxy; do
  if command -v "$b" >/dev/null 2>&1; then echo "$b: $(command -v "$b")"; fi
done

line "docker"
if command -v docker >/dev/null 2>&1; then
  docker --version 2>&1 || true
  systemctl is-active docker 2>/dev/null | sed 's/^/active: /' || true
  echo "-- containers (all) --"
  docker ps -a --format 'table {{.Names}}\t{{.Image}}\t{{.Status}}\t{{.Ports}}' 2>&1 | head -40
  echo "-- networks --"
  docker network ls 2>/dev/null || true
  echo "-- volumes --"
  docker volume ls 2>/dev/null | head -30 || true
  echo "-- carbon-named resources --"
  docker ps -a --format '{{.Names}} {{.Image}}' 2>/dev/null | grep -i carbon || echo "none"
else
  echo "docker: not installed"
fi

line "host database services"
for p in 5432 3306 6379 27017; do
  if ss -ltn 2>/dev/null | grep -q ":$p "; then echo "port $p: LISTENING"; fi
done
systemctl list-units --type=service --state=running 2>/dev/null \
  | grep -Ei 'postgres|mysql|maria|redis|mongo' || echo "no database systemd units running"

line "existing Carbon install"
if command -v carbon >/dev/null 2>&1; then
  echo "binary: $(command -v carbon)"
  carbon --version 2>/dev/null || true
else
  echo "carbon binary: not in PATH"
fi
ls -ld /etc/carbon-panel /opt/carbon* /root/carbon* 2>/dev/null || true
systemctl status carbon --no-pager 2>/dev/null | head -12 || echo "carbon.service: not found"

line "local HTTP responses"
echo "-- http://127.0.0.1/ --"
curl -sS -m 8 -I http://127.0.0.1/ 2>&1 | head -12 || true
echo "-- https://127.0.0.1/ (insecure) --"
curl -k -sS -m 8 -I https://127.0.0.1/ 2>&1 | head -12 || true

line "audit complete - nothing was changed"
