#!/usr/bin/env python3
"""End-to-end smoke of the real Carbon binary (stdlib only, no Docker required).

Boots the compiled `carbon` binary against a throwaway config/data directory,
initializes an admin account, logs in over HTTP, verifies the MCP control plane
metadata, mints a scoped token, speaks MCP (initialize -> tools/list ->
tools/call whoami), revokes the token and checks it is rejected.

Usage:
    python3 scripts/golden_path.py [--binary PATH] [--port 18099]

Binary resolution order: --binary, $CARBON_BIN, carbon-server/target/debug/carbon(.exe),
carbon-server/target/release/carbon(.exe).
"""
import argparse
import http.cookiejar
import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PASSWORD = "golden-path-password-123"


class CheckError(RuntimeError):
    pass


def check(cond: bool, msg: str) -> None:
    if not cond:
        raise CheckError(msg)
    print(f"  ok  {msg}")


def find_binary(explicit: str | None) -> Path:
    candidates: list[Path] = []
    if explicit:
        candidates.append(Path(explicit))
    if os.environ.get("CARBON_BIN"):
        candidates.append(Path(os.environ["CARBON_BIN"]))
    exe = ".exe" if os.name == "nt" else ""
    for profile in ("debug", "release"):
        candidates.append(ROOT / "carbon-server" / "target" / profile / f"carbon{exe}")
    for c in candidates:
        if c.is_file():
            return c
    raise CheckError(
        "carbon binary not found; build it first: "
        "(cd carbon-server && cargo build --locked) or pass --binary"
    )


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def http_json(opener, method: str, url: str, body=None, headers=None, expect=None):
    data = None
    hdrs = dict(headers or {})
    if body is not None:
        data = json.dumps(body).encode()
        hdrs["Content-Type"] = "application/json"
    req = urllib.request.Request(url, data=data, headers=hdrs, method=method)
    try:
        resp = opener.open(req, timeout=15)
        status = resp.status
        raw = resp.read()
    except urllib.error.HTTPError as e:
        status = e.code
        raw = e.read()
    if expect is not None and status != expect:
        raise CheckError(f"{method} {url}: expected {expect}, got {status}: {raw[:300]!r}")
    try:
        payload = json.loads(raw) if raw else None
    except json.JSONDecodeError:
        payload = raw.decode(errors="replace")
    return status, payload, raw


def parse_mcp_response(resp) -> dict:
    ctype = resp.headers.get("content-type", "")
    raw = resp.read().decode(errors="replace")
    if "text/event-stream" in ctype:
        # Collect `data:` lines from SSE frames; the JSON-RPC message is the payload.
        for frame in raw.replace("\r\n", "\n").split("\n\n"):
            data_lines = [ln[5:].strip() for ln in frame.split("\n") if ln.startswith("data:")]
            if not data_lines:
                continue
            candidate = "\n".join(data_lines)
            try:
                msg = json.loads(candidate)
            except json.JSONDecodeError:
                continue
            if isinstance(msg, dict) and ("result" in msg or "error" in msg):
                return msg
        raise CheckError(f"no JSON-RPC message found in SSE response: {raw[:300]!r}")
    msg = json.loads(raw)
    if isinstance(msg, list):
        msg = msg[0]
    return msg


def mcp_post(
    opener,
    base: str,
    token: str,
    payload: dict,
    session_id: str | None = None,
    expect=200,
    timeout: int = 20,
):
    hdrs = {
        "Authorization": f"Bearer {token}",
        "Content-Type": "application/json",
        "Accept": "application/json, text/event-stream",
    }
    if session_id:
        hdrs["Mcp-Session-Id"] = session_id
    req = urllib.request.Request(
        f"{base}/mcp", data=json.dumps(payload).encode(), headers=hdrs, method="POST"
    )
    try:
        resp = opener.open(req, timeout=timeout)
    except urllib.error.HTTPError as e:
        if expect and e.code == expect:
            return e.code, None, None
        raise CheckError(
            f"MCP {payload.get('method')}: expected {expect}, got {e.code}: "
            f"{e.read()[:300]!r}"
        )
    status = resp.status
    if expect is not None and status != expect:
        raise CheckError(f"MCP {payload.get('method')}: expected {expect}, got {status}")
    sid = resp.headers.get("mcp-session-id") or session_id
    if payload.get("id") is None:
        resp.read()
        return status, None, sid
    return status, parse_mcp_response(resp), sid


def tool_text(result: dict) -> str:
    parts = []
    for block in result.get("content", []) or []:
        if isinstance(block, dict) and block.get("type") == "text":
            parts.append(block.get("text", ""))
    return "\n".join(parts)


def tool_payload(result: dict):
    """Extract a CallToolResult's structured payload (dict) or raise on isError."""
    if result.get("isError"):
        raise CheckError(f"tool error: {tool_text(result)}")
    for key in ("structuredContent", "structured_content"):
        val = result.get(key)
        if val is not None:
            return val
    text = tool_text(result).strip()
    if not text:
        return None
    try:
        return json.loads(text)
    except json.JSONDecodeError:
        return text


class McpClient:
    """Minimal MCP Streamable-HTTP client over one initialized session."""

    def __init__(self, opener, base: str, token: str):
        self.opener = opener
        self.base = base
        self.token = token
        self.session_id: str | None = None
        self.next_id = 1

    def initialize(self) -> None:
        msg = {
            "jsonrpc": "2.0",
            "id": self.next_id,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "carbon-golden-path", "version": "1.0"},
            },
        }
        self.next_id += 1
        _, res, sid = mcp_post(self.opener, self.base, self.token, msg)
        if "result" not in res:
            raise CheckError(f"MCP initialize failed: {res}")
        self.session_id = sid
        mcp_post(
            self.opener,
            self.base,
            self.token,
            {"jsonrpc": "2.0", "method": "notifications/initialized"},
            session_id=sid,
            expect=202,
        )

    def request(self, method: str, params: dict | None = None, timeout: int = 60) -> dict:
        msg = {"jsonrpc": "2.0", "id": self.next_id, "method": method}
        if params is not None:
            msg["params"] = params
        self.next_id += 1
        _, res, _ = mcp_post(
            self.opener,
            self.base,
            self.token,
            msg,
            session_id=self.session_id,
            timeout=timeout,
        )
        if "error" in res:
            raise CheckError(f"MCP {method} error: {res['error']}")
        return res["result"]

    def call_tool(self, name: str, arguments: dict, timeout: int = 120) -> dict:
        return self.request(
            "tools/call", {"name": name, "arguments": arguments}, timeout=timeout
        )


def run(binary: Path, port: int) -> None:
    work = Path(tempfile.mkdtemp(prefix="carbon-golden-"))
    cfg = work / "config"
    data = work / "data"
    workspace = work / "workspace"
    cfg.mkdir()
    data.mkdir()
    workspace.mkdir()
    base = f"http://127.0.0.1:{port}"
    env = os.environ.copy()
    env.update(
        {
            "CARBON_CONFIG_DIR": str(cfg),
            "CARBON_DATA_DIR": str(data),
            "CARBON_MCP_WORKSPACE": str(workspace),
        }
    )

    print(f"binary: {binary}")
    print("[1/6] init admin account")
    init = subprocess.run(
        [
            str(binary),
            "init",
            "--user",
            "admin",
            "--password",
            PASSWORD,
            "--bind",
            f"127.0.0.1:{port}",
        ],
        env=env,
        capture_output=True,
        text=True,
        timeout=30,
    )
    if init.returncode != 0:
        raise CheckError(f"carbon init failed: {init.stderr or init.stdout}")

    print("[2/6] start server")
    log_path = work / "server.log"
    log_file = open(log_path, "wb")
    proc = subprocess.Popen(
        [str(binary), "serve"],
        env=env,
        stdout=log_file,
        stderr=subprocess.STDOUT,
    )
    try:
        deadline = time.time() + 25
        live = False
        while time.time() < deadline:
            if proc.poll() is not None:
                log_file.close()
                raise CheckError(
                    "server exited early:\n" + log_path.read_text(errors="replace")[-1500:]
                )
            try:
                with urllib.request.urlopen(f"{base}/livez", timeout=2) as r:
                    if r.status == 200:
                        live = True
                        break
            except Exception:
                time.sleep(0.25)
        check(live, "GET /livez returns 200")

        jar = http.cookiejar.CookieJar()
        opener = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(jar))

        print("[3/6] operator login")
        _, login, _ = http_json(
            opener,
            "POST",
            f"{base}/api/auth/login",
            {"username": "admin", "password": PASSWORD},
            expect=200,
        )
        check(login.get("status") == "ok", "admin login succeeds")
        _, me, _ = http_json(opener, "GET", f"{base}/api/auth/me", expect=200)
        check(me.get("authenticated") is True, "session cookie authenticates /api/auth/me")

        print("[4/6] MCP control-plane metadata + token")
        _, info, _ = http_json(opener, "GET", f"{base}/api/mcp/info", expect=200)
        check(info.get("endpoint") == "/mcp", "MCP endpoint is /mcp")
        check(info.get("total_tool_count", 0) >= 20, f"tools registered: {info.get('total_tool_count')}")
        check(info.get("exec_sandbox_mode") == "container", "default exec_sandbox_mode is container")
        check(info.get("full_surface_enabled") is False, "default full_surface_enabled is False")
        _, created, _ = http_json(
            opener,
            "POST",
            f"{base}/api/mcp/tokens",
            {
                "name": "golden-path",
                "scopes": ["read"],
                "preset": "observer",
                "require_approval": True,
                "expires_days": 1,
            },
            expect=201,
        )
        token = created["token"]
        token_id = created["record"]["id"]
        check(token.startswith("cbn_"), "scoped token minted (shown once)")

        print("[5/6] MCP handshake, tool list, tool call")
        init_msg = {
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "carbon-golden-path", "version": "1.0"},
            },
        }
        _, init_res, sid = mcp_post(opener, base, token, init_msg)
        check("result" in init_res, "MCP initialize succeeds")
        check(bool(sid), "MCP session id issued")
        mcp_post(
            opener,
            base,
            token,
            {"jsonrpc": "2.0", "method": "notifications/initialized"},
            session_id=sid,
            expect=202,
        )
        _, tools_res, _ = mcp_post(
            opener,
            base,
            token,
            {"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}},
            session_id=sid,
        )
        tools = tools_res.get("result", {}).get("tools", [])
        names = {t.get("name") for t in tools}
        check(len(tools) > 0, f"tools/list returns {len(tools)} tools for observer preset")
        check("whoami" in names, "whoami tool exposed")
        _, call_res, _ = mcp_post(
            opener,
            base,
            token,
            {
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {"name": "whoami", "arguments": {}},
            },
            session_id=sid,
        )
        check("result" in call_res and not call_res["result"].get("isError"), "tools/call whoami succeeds")

        print("[6/6] revoke token and verify rejection")
        http_json(opener, "DELETE", f"{base}/api/mcp/tokens/{token_id}", expect=200)
        status, _, _ = mcp_post(
            opener,
            base,
            token,
            init_msg,
            expect=401,
        )
        check(status == 401, "revoked token is rejected by /mcp")

        print("\nGOLDEN PATH OK")
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()
        log_file.close()
        if os.environ.get("CARBON_GOLDEN_KEEP_LOG"):
            print(f"server log: {log_path}")
            print(f"temp dir:   {work}")
        else:
            shutil.rmtree(work, ignore_errors=True)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", default=None)
    ap.add_argument("--port", type=int, default=0)
    args = ap.parse_args()
    try:
        binary = find_binary(args.binary)
        port = args.port or free_port()
        run(binary, port)
        return 0
    except CheckError as e:
        print(f"\nGOLDEN PATH FAILED: {e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
