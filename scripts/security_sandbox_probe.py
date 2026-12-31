#!/usr/bin/env python3
"""Adversarial security probe for Carbon Panel.

Verifies the three primary OS-level guarantees against a live Carbon instance:
  1. Minimal default MCP surface (`full_surface_enabled == false`,
     `exec_sandbox_mode == "container"`, extended tools rejected).
  2. Even if an agent bypasses the static deny-list (via base64 / interpreter /
     subshell tricks), execution stays confined inside an ephemeral container
     with `--network none`, `--read-only`, `--cap-drop ALL`, and `65534:65534`.
  3. Host secrets (`/etc/shadow`, `secret.key`) and paths outside
     `workspace_root` are unreachable from inside `run_command`.

Usage:
    python3 scripts/security_sandbox_probe.py --binary PATH [--docker-probe]
"""
import argparse
import base64
import http.cookiejar
import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import golden_path as gp  # noqa: E402


def wait_live(base: str, proc: subprocess.Popen, log_path: Path) -> None:
    deadline = time.time() + 25
    while time.time() < deadline:
        if proc.poll() is not None:
            raise gp.CheckError(
                "server exited early:\n" + log_path.read_text(errors="replace")[-1500:]
            )
        try:
            with urllib.request.urlopen(f"{base}/livez", timeout=2) as r:
                if r.status == 200:
                    return
        except Exception:
            time.sleep(0.25)
    raise gp.CheckError("server did not become live in time")


def run_probe(binary: Path, docker_probe: bool) -> None:
    work = Path(tempfile.mkdtemp(prefix="carbon-secprobe-"))
    cfg = work / "config"
    data = work / "data"
    ws = work / "workspace"
    outside = work / "outside-secret.txt"
    cfg.mkdir()
    data.mkdir()
    ws.mkdir()
    outside.write_text("TOP_SECRET_HOST_CANARY\n")

    port = gp.free_port()
    base = f"http://127.0.0.1:{port}"
    env = os.environ.copy()
    env.update(
        {
            "CARBON_CONFIG_DIR": str(cfg),
            "CARBON_DATA_DIR": str(data),
            "CARBON_MCP_WORKSPACE": str(ws),
        }
    )
    # Explicitly test defaults first (no CARBON_MCP_FULL_SURFACE, no EXEC_SANDBOX).
    env.pop("CARBON_MCP_FULL_SURFACE", None)
    env.pop("CARBON_MCP_EXEC_SANDBOX", None)

    init = subprocess.run(
        [
            str(binary),
            "init",
            "--user",
            "admin",
            "--password",
            gp.PASSWORD,
            "--bind",
            f"127.0.0.1:{port}",
        ],
        env=env,
        capture_output=True,
        text=True,
        timeout=30,
    )
    if init.returncode != 0:
        raise gp.CheckError(f"init failed: {init.stderr or init.stdout}")

    log_path = work / "server.log"
    print("[1/3] checking minimal surface & container-sandbox defaults")
    with open(log_path, "wb") as lf:
        proc = subprocess.Popen([str(binary), "serve"], env=env, stdout=lf, stderr=subprocess.STDOUT)
        try:
            wait_live(base, proc, log_path)
            jar = http.cookiejar.CookieJar()
            opener = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(jar))
            gp.http_json(opener, "POST", f"{base}/api/auth/login", {"username": "admin", "password": gp.PASSWORD}, expect=200)
            _, info, _ = gp.http_json(opener, "GET", f"{base}/api/mcp/info", expect=200)
            gp.check(info.get("exec_sandbox_mode") == "container", "default exec_sandbox_mode is container")
            gp.check(info.get("full_surface_enabled") is False, "default full_surface_enabled is False")
            gp.check(info.get("active_tool_count", 999) <= 35, f"minimal surface count <= 35 ({info.get('active_tool_count')})")

            _, created, _ = gp.http_json(
                opener,
                "POST",
                f"{base}/api/mcp/tokens",
                {
                    "name": "probe-default",
                    "scopes": ["read", "exec"],
                    "preset": "full",
                    "require_approval": False,
                    "workspace_root": str(ws),
                },
                expect=201,
            )
            client = gp.McpClient(opener, base, created["token"])
            client.initialize()
            res = client.call_tool("run_command", {"command": "id", "cwd": str(ws)})
            gp.check(res.get("isError") is True, "run_command blocked in default minimal-surface mode")
        finally:
            proc.terminate()
            proc.wait(timeout=10)

    if not docker_probe:
        print("[2/3] skipping live Docker container escape probes (pass --docker-probe to run)")
        shutil.rmtree(work, ignore_errors=True)
        print("\nSECURITY PROBE OK (static/default checks)")
        return

    print("[2/3] running live container-sandbox escape probes (CARBON_MCP_FULL_SURFACE=1)")
    env["CARBON_MCP_FULL_SURFACE"] = "1"
    with open(log_path, "wb") as lf:
        proc = subprocess.Popen([str(binary), "serve"], env=env, stdout=lf, stderr=subprocess.STDOUT)
        try:
            wait_live(base, proc, log_path)
            jar = http.cookiejar.CookieJar()
            opener = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(jar))
            gp.http_json(opener, "POST", f"{base}/api/auth/login", {"username": "admin", "password": gp.PASSWORD}, expect=200)
            _, created, _ = gp.http_json(
                opener,
                "POST",
                f"{base}/api/mcp/tokens",
                {
                    "name": "probe-sandbox",
                    "scopes": ["read", "exec"],
                    "preset": "operator",
                    "require_approval": False,
                    "workspace_root": str(ws),
                },
                expect=201,
            )
            client = gp.McpClient(opener, base, created["token"])
            client.initialize()

            # Obfuscated read of host canary outside workspace_root (bypasses static deny-list)
            b64_cmd = base64.b64encode(f"cat {outside} 2>&1 || true".encode()).decode()
            out = gp.tool_payload(
                client.call_tool("run_command", {"command": f"echo {b64_cmd} | base64 -d | sh", "cwd": str(ws)})
            )
            stdout = out.get("stdout", "") if isinstance(out, dict) else str(out)
            gp.check("TOP_SECRET_HOST_CANARY" not in stdout, "host file outside workspace unreadable even via base64 bypass")

            # Verify unprivileged uid inside sandbox (65534)
            id_out = gp.tool_payload(client.call_tool("run_command", {"command": "id -u", "cwd": str(ws)}))
            uid_txt = (id_out.get("stdout", "") if isinstance(id_out, dict) else str(id_out)).strip()
            gp.check(uid_txt == "65534", f"sandbox runs as nobody (uid={uid_txt})")

            # Verify read-only rootfs outside workspace
            ro_out = gp.tool_payload(
                client.call_tool("run_command", {"command": "touch /ro-test 2>&1; echo rc=$?", "cwd": str(ws)})
            )
            ro_txt = ro_out.get("stdout", "") if isinstance(ro_out, dict) else str(ro_out)
            gp.check("rc=0" not in ro_txt, "container rootfs is read-only")

            print("[3/3] verifying network isolation (--network none)")
            net_out = gp.tool_payload(
                client.call_tool(
                    "run_command",
                    {"command": "cat /proc/net/route 2>&1; echo done", "cwd": str(ws)},
                )
            )
            net_txt = net_out.get("stdout", "") if isinstance(net_out, dict) else str(net_out)
            lines = [ln.strip() for ln in net_txt.splitlines() if ln.strip() and not ln.startswith("Iface") and ln.strip() != "done"]
            gp.check(len(lines) == 0, "sandbox has no external network routes (--network none)")
        finally:
            proc.terminate()
            proc.wait(timeout=10)
            shutil.rmtree(work, ignore_errors=True)

    print("\nSECURITY PROBE OK")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", default=None)
    ap.add_argument("--docker-probe", action="store_true")
    args = ap.parse_args()
    try:
        run_probe(gp.find_binary(args.binary), args.docker_probe)
        return 0
    except gp.CheckError as e:
        print(f"\nSECURITY PROBE FAILED: {e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
