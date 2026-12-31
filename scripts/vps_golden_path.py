#!/usr/bin/env python3
"""Real-host golden-path validation for Carbon (run as root on Ubuntu 22.04/24.04).

This is the Phase-1 nightly runner. It exercises everything the product promise
depends on, on a disposable VPS, with no mocks:

  1. install runtime dependencies (docker, nginx, git, curl, openssl)
  2. boot the compiled binary, init admin, login, mint a `launchpad` token
  3. serve a small fixture repo over HTTPS and ask the agent (MCP) to run
     `launch_app`: clone -> build -> run container -> provision Postgres on the
     shared app network -> publish Nginx site -> issue a real Let's Encrypt
     certificate (HTTP-01) -> schedule daily DB backups -> record undo
  4. verify the app answers over HTTPS and the DB is reachable by name from
     the shared Docker network
  5. seed data -> create a real DB backup via MCP -> mutate -> restore from the
     backup via MCP -> verify the original data is back
  6. roll the whole launch back with `undo_change` and verify the app
     container, DB container, volume, site and backup policy are gone

Usage (fresh Ubuntu host, as root):
    python3 scripts/vps_golden_path.py --binary /opt/carbon/carbon \
        [--domain app.example.com] [--keep-log]

If --domain is omitted, `<public-ip-dashed>.sslip.io` is used (public wildcard
DNS pointing at this host) so TLS can be validated without external DNS setup.
"""

import argparse
import functools
import http.server
import json
import os
import shutil
import socket
import ssl
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import golden_path as gp  # noqa: E402
from golden_path import CheckError, McpClient, check, tool_payload  # noqa: E402

PASSWORD = "golden-path-password-123"
APP = "golden"
RUNTIME_PACKAGES = ["docker.io", "nginx", "git", "curl", "openssl", "ca-certificates"]


def run_cmd(args, **kw):
    return subprocess.run(args, capture_output=True, text=True, **kw)


def sh(args, timeout=120, env=None, check_rc=True):
    res = subprocess.run(
        args, capture_output=True, text=True, timeout=timeout, env=env
    )
    if check_rc and res.returncode != 0:
        raise CheckError(
            f"command failed ({res.returncode}): {' '.join(args)}\n"
            f"stdout: {res.stdout[-800:]}\nstderr: {res.stderr[-800:]}"
        )
    return res


def ensure_prerequisites() -> None:
    missing = [
        pkg
        for pkg, tool in [
            ("docker.io", "docker"),
            ("nginx", "nginx"),
            ("git", "git"),
            ("curl", "curl"),
            ("openssl", "openssl"),
        ]
        if shutil.which(tool) is None
    ]
    if missing:
        print(f"[prep] installing runtime packages: {' '.join(RUNTIME_PACKAGES)}")
        sh(["apt-get", "update", "-qq"], timeout=300)
        env = dict(os.environ, DEBIAN_FRONTEND="noninteractive")
        sh(
            ["apt-get", "install", "-y", "-qq"] + RUNTIME_PACKAGES,
            timeout=900,
            env=env,
        )
    for svc in ("docker", "nginx"):
        if shutil.which("systemctl"):
            run_cmd(["systemctl", "enable", "--now", svc])
    info = sh(["docker", "info", "--format", "{{.ServerVersion}}"], timeout=60)
    print(f"[prep] docker {info.stdout.strip()}")


def public_ipv4() -> str:
    for url in ("https://api.ipify.org", "https://ifconfig.me/ip"):
        try:
            with urllib.request.urlopen(url, timeout=15) as r:
                ip = r.read().decode().strip()
            if ip.count(".") == 3:
                return ip
        except Exception:
            continue
    try:
        out = sh(["hostname", "-I"], timeout=10).stdout.split()
        for cand in out:
            if cand.count(".") == 3 and not cand.startswith("127."):
                return cand
    except Exception:
        pass
    raise CheckError("could not determine public IPv4; pass --domain explicitly")


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


# --- Local ACME test CA (Pebble) -------------------------------------------
# Lets us exercise the *real* ACME v2 + HTTP-01 + nginx TLS path entirely on a
# dev/WSL box. Pebble is Let's Encrypt's own RFC-compliant test server. The
# challenge server answers DNS for every name with 127.0.0.1, and Pebble runs
# with host networking so its HTTP-01 validator reaches the host's nginx.
PEBBLE_IMAGE = "ghcr.io/letsencrypt/pebble:2.7.0"
CHALLTESTSRV_IMAGE = "ghcr.io/letsencrypt/pebble-challtestsrv:2.7.0"
PEBBLE_CONTAINER = "carbon-golden-pebble"
CHALL_CONTAINER = "carbon-golden-challtestsrv"
PEBBLE_ACME_DIRECTORY = "https://localhost:14000/dir"


def start_pebble(root: Path) -> Path:
    """Start Pebble + challtestsrv on the host network.

    Returns a PEM bundle (system roots + Pebble API CA + runtime leaf root)
    that Carbon's curl and the verification curl both trust.
    """
    if shutil.which("docker") is None or run_cmd(["docker", "info"]).returncode != 0:
        raise CheckError("--pebble requires a running docker daemon")
    run_cmd(["docker", "rm", "-f", PEBBLE_CONTAINER, CHALL_CONTAINER])

    cfg = root / "pebble-config.json"
    cfg.write_text(
        json.dumps(
            {
                "pebble": {
                    "listenAddress": "0.0.0.0:14000",
                    "managementListenAddress": "0.0.0.0:15000",
                    "certificate": "/test/certs/localhost/cert.pem",
                    "privateKey": "/test/certs/localhost/key.pem",
                    # Pebble's VA connects to port 80/443 of the resolved
                    # domain; with host networking that is this host's nginx.
                    "httpPort": 80,
                    "tlsPort": 443,
                    "ocspResponderURL": "",
                    "externalAccountBindingRequired": False,
                    "domainBlocklist": ["blocked-domain.example"],
                    "retryAfter": {"authz": 1, "order": 1},
                }
            },
            indent=2,
        )
    )

    sh(
        [
            "docker", "run", "-d", "--name", CHALL_CONTAINER,
            "--network", "host", CHALLTESTSRV_IMAGE,
            "-defaultIPv4", "127.0.0.1",
        ],
        timeout=180,
    )
    sh(
        [
            "docker", "run", "-d", "--name", PEBBLE_CONTAINER,
            "--network", "host",
            "-e", "PEBBLE_VA_NOSLEEP=1",
            "-e", "PEBBLE_WFE_NONCEREJECT=0",
            "-v", f"{cfg}:/test/config/pebble-config.json:ro",
            PEBBLE_IMAGE,
            "-config", "/test/config/pebble-config.json",
            "-dnsserver", "127.0.0.1:8053",
        ],
        timeout=180,
    )

    api_ca = root / "pebble-api-ca.pem"
    sh(
        ["docker", "cp", f"{PEBBLE_CONTAINER}:/test/certs/pebble.minica.pem", str(api_ca)],
        timeout=60,
    )

    deadline = time.time() + 40
    ready = False
    while time.time() < deadline:
        r = run_cmd(
            ["curl", "-fsS", "--max-time", "3", "--cacert", str(api_ca),
             PEBBLE_ACME_DIRECTORY]
        )
        if r.returncode == 0 and "newOrder" in r.stdout:
            ready = True
            break
        time.sleep(0.5)
    if not ready:
        logs = run_cmd(["docker", "logs", PEBBLE_CONTAINER])
        raise CheckError(
            "Pebble ACME directory did not become ready:\n"
            + (logs.stderr or logs.stdout)[-1500:]
        )

    # Pebble generates a fresh root CA at startup; fetch it so the verifier
    # can validate the actual issued leaf chain.
    root_ca = root / "pebble-root.pem"
    deadline = time.time() + 20
    while time.time() < deadline:
        r = run_cmd(
            ["curl", "-fsS", "--max-time", "3", "--cacert", str(api_ca),
             "https://localhost:15000/roots/0"]
        )
        if r.returncode == 0 and "BEGIN CERTIFICATE" in r.stdout:
            root_ca.write_text(r.stdout)
            break
        time.sleep(0.5)
    if not root_ca.exists():
        raise CheckError("could not fetch Pebble runtime root CA")

    system_bundle = Path("/etc/ssl/certs/ca-certificates.crt")
    bundle = root / "carbon-ca-bundle.pem"
    parts = []
    if system_bundle.exists():
        parts.append(system_bundle.read_text())
    parts.extend([api_ca.read_text(), root_ca.read_text()])
    bundle.write_text("\n".join(parts))
    return bundle


def stop_pebble() -> None:
    run_cmd(["docker", "rm", "-f", PEBBLE_CONTAINER, CHALL_CONTAINER])


def make_fixture_repo(root: Path) -> Path:
    """Create a minimal Node app (no npm install needed) and a bare repo."""
    work = root / "fixture-work"
    work.mkdir()
    (work / "server.js").write_text(
        "const http = require('http');\n"
        "const port = process.env.PORT || 3000;\n"
        "http.createServer((req, res) => {\n"
        "  res.writeHead(200, {'content-type': 'text/plain'});\n"
        "  res.end('carbon-golden-ok\\n');\n"
        "}).listen(port, '0.0.0.0');\n"
    )
    (work / "Dockerfile").write_text(
        "FROM node:20-alpine\n"
        "WORKDIR /app\n"
        "COPY server.js .\n"
        "EXPOSE 3000\n"
        "CMD [\"node\", \"server.js\"]\n"
    )
    git_env = dict(
        os.environ,
        GIT_AUTHOR_NAME="Carbon Nightly",
        GIT_AUTHOR_EMAIL="nightly@carbon.invalid",
        GIT_COMMITTER_NAME="Carbon Nightly",
        GIT_COMMITTER_EMAIL="nightly@carbon.invalid",
    )
    sh(["git", "-C", str(work), "init", "-q", "-b", "main"], env=git_env)
    sh(["git", "-C", str(work), "add", "."], env=git_env)
    sh(["git", "-C", str(work), "commit", "-q", "-m", "golden fixture"], env=git_env)
    bare = root / "fixture.git"
    sh(["git", "clone", "-q", "--bare", str(work), str(bare)], env=git_env)
    sh(["git", "--git-dir", str(bare), "update-server-info"], env=git_env)
    return bare


class QuietHandler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, fmt, *args):
        pass


class HttpsGitServer:
    """Dumb-HTTP git repo served over HTTPS with a self-signed cert."""

    def __init__(self, directory: Path, cert: Path, key: Path):
        handler = functools.partial(QuietHandler, directory=str(directory))
        self.httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
        self.port = self.httpd.server_address[1]
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        ctx.load_cert_chain(str(cert), str(key))
        self.httpd.socket = ctx.wrap_socket(self.httpd.socket, server_side=True)
        self.thread = threading.Thread(target=self.httpd.serve_forever, daemon=True)

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *exc):
        self.httpd.shutdown()
        self.httpd.server_close()


def docker_exec_postgres(container: str, db: str, sql: str) -> str:
    args = [
        "docker",
        "exec",
        container,
        "psql",
        "-U",
        "postgres",
        "-d",
        db,
        "-v",
        "ON_ERROR_STOP=1",
        "-tAc",
        sql,
    ]
    return sh(args, timeout=60).stdout.strip()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", default=os.environ.get("CARBON_BIN", "/opt/carbon-nightly/carbon"))
    ap.add_argument("--domain", default=os.environ.get("CERT_DOMAIN", ""))
    ap.add_argument("--port", type=int, default=0)
    ap.add_argument("--keep-log", action="store_true")
    ap.add_argument(
        "--keep-resources",
        action="store_true",
        help="debugging: on exit skip undo/container cleanup and leave nginx site intact",
    )
    ap.add_argument(
        "--local",
        action="store_true",
        help="local/WSL mode: no public IP assumption, loopback fixture repo, HTTP-only publish",
    )
    ap.add_argument(
        "--pebble",
        action="store_true",
        help="with --local: run a local Pebble ACME CA in Docker and verify real HTTP-01 TLS",
    )
    args = ap.parse_args()

    # Pebble validation is a local-mode activity (loopback fixture + host nginx).
    if args.pebble:
        args.local = True

    if os.name != "posix" or os.geteuid() != 0:
        print("error: run this script as root on an Ubuntu 22.04/24.04 host", file=sys.stderr)
        return 2
    binary = Path(args.binary)
    if not binary.is_file():
        raise CheckError(f"carbon binary not found: {binary}")

    ensure_prerequisites()
    domain = args.domain.strip().lower()
    if args.local:
        if not domain:
            domain = "golden.carbon.test"
        if args.pebble:
            print(f"domain: {domain} (local Pebble ACME: real HTTP-01 TLS via Docker test CA)")
        else:
            print(f"domain: {domain} (local mode: HTTP-only, no ACME)")
    else:
        if not domain:
            ip = public_ipv4()
            domain = ip.replace(".", "-") + ".sslip.io"
        print(f"domain: {domain}")
    cert_ok = False

    root = Path(tempfile.mkdtemp(prefix="carbon-vps-golden-"))
    cfg = root / "config"
    data = root / "data"
    workspace = root / "workspace"
    for d in (cfg, data, workspace):
        d.mkdir()
    port = args.port or free_port()
    base = f"http://127.0.0.1:{port}"
    git_env = dict(os.environ, GIT_SSL_NO_VERIFY="true")
    env = dict(
        git_env,
        CARBON_CONFIG_DIR=str(cfg),
        CARBON_DATA_DIR=str(data),
        CARBON_MCP_WORKSPACE=str(workspace),
    )
    if args.local:
        # Fixture repo is served on https://127.0.0.1:<port> in local mode.
        env["CARBON_ALLOW_LOCAL_REPO_HOSTS"] = "1"

    proc = None
    log_file = None
    undo_id = None
    rolled_back = False
    pipeline_id = None
    token = None
    opener = None
    mcp = None
    httpd = None
    pebble_bundle = None

    try:
        if args.pebble:
            print("[prep] starting local Pebble ACME CA + challenge DNS")
            pebble_bundle = start_pebble(root)
            # Carbon's ACME client shells out to curl; point it at the bundle
            # that trusts both the Pebble API cert and the issued leaf root.
            env["CARBON_ACME_DIRECTORY"] = PEBBLE_ACME_DIRECTORY
            env["CURL_CA_BUNDLE"] = str(pebble_bundle)
            env["SSL_CERT_FILE"] = str(pebble_bundle)

        print("[1/7] fixture repo + HTTPS git server")
        bare = make_fixture_repo(root)
        cert = root / "cert.pem"
        key = root / "key.pem"
        sh(
            [
                "openssl",
                "req",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-keyout",
                str(key),
                "-out",
                str(cert),
                "-days",
                "2",
                "-subj",
                "/CN=127.0.0.1",
                "-addext",
                "subjectAltName=IP:127.0.0.1",
            ],
            timeout=60,
        )
        httpd = HttpsGitServer(root, cert, key)
        httpd.__enter__()
        git_url = f"https://127.0.0.1:{httpd.port}/fixture.git"
        sh(["git", "ls-remote", git_url], env=git_env, timeout=60)
        check(True, f"fixture repo served at {git_url}")

        print("[2/7] init + start Carbon")
        init = sh(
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
            timeout=60,
        )
        log_path = root / "server.log"
        log_file = open(log_path, "wb")
        proc = subprocess.Popen(
            [str(binary), "serve"], env=env, stdout=log_file, stderr=subprocess.STDOUT
        )
        deadline = time.time() + 30
        live = False
        while time.time() < deadline:
            if proc.poll() is not None:
                log_file.flush()
                raise CheckError(
                    "carbon exited early:\n" + log_path.read_text(errors="replace")[-2000:]
                )
            try:
                with urllib.request.urlopen(f"{base}/livez", timeout=2) as r:
                    if r.status == 200:
                        live = True
                        break
            except Exception:
                time.sleep(0.3)
        check(live, "GET /livez returns 200")

        print("[3/7] operator login + launchpad token")
        import http.cookiejar

        jar = http.cookiejar.CookieJar()
        opener = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(jar))
        gp.http_json(
            opener,
            "POST",
            f"{base}/api/auth/login",
            {"username": "admin", "password": PASSWORD},
            expect=200,
        )
        _, created, _ = gp.http_json(
            opener,
            "POST",
            f"{base}/api/mcp/tokens",
            {
                "name": "vps-golden",
                "scopes": ["read", "deploy"],
                "preset": "launchpad",
                "require_approval": False,
                "expires_days": 1,
            },
            expect=201,
        )
        token = created["token"]
        check(token.startswith("cbn_"), "launchpad token minted")

        print("[4/7] MCP launch_app (clone -> build -> DB -> nginx -> real TLS -> backup policy -> undo)")
        mcp = McpClient(opener, base, token)
        mcp.initialize()
        tools = mcp.request("tools/list", {})
        names = {t.get("name") for t in tools.get("tools", [])}
        for needed in (
            "launch_app",
            "create_backup",
            "restore_db_backup",
            "undo_change",
            "list_backup_policies",
            "list_deploy_pipelines",
            "rollback_deploy",
            "check_dns_propagation",
        ):
            check(needed in names, f"launchpad exposes {needed}")

        want_tls = (not args.local) or args.pebble
        launch = tool_payload(
            mcp.call_tool(
                "launch_app",
                {
                    "repo_url": git_url,
                    "branch": "main",
                    "name": APP,
                    "domain": domain,
                    "database": "postgres",
                    "ssl": want_tls,
                    **({"ssl_challenge": "http-01"} if want_tls else {}),
                    "daily_backup": True,
                    "backup_retention": 3,
                    "port": 3000,
                    "mode": "direct",
                    "auto_dns": False,
                    "auto_webhook": False,
                    "dry_run": False,
                },
                timeout=1200,
            )
        )
        if not isinstance(launch, dict):
            raise CheckError(f"unexpected launch_app response: {launch!r}")
        pipeline_id = launch.get("pipeline_id")
        undo_id = launch.get("undo_id")
        for line in launch.get("warnings", []) or []:
            print(f"  warn: {line}")
        check(launch.get("deploy_status") == "success", f"deploy status = {launch.get('deploy_status')}")
        if args.pebble:
            check(
                launch.get("ssl_status") == "active",
                f"Pebble HTTP-01 TLS issued ({launch.get('ssl_status')}): "
                + "; ".join(launch.get("warnings") or []),
            )
            cert_ok = True
        elif args.local:
            check(
                launch.get("ssl_status") == "skipped",
                f"local launch skipped TLS ({launch.get('ssl_status')})",
            )
            cert_ok = False
        else:
            check(launch.get("ssl_status") == "active", f"Let's Encrypt TLS issued ({launch.get('ssl_status')})")
            cert_ok = launch.get("ssl_status") == "active"
        warnings = launch.get("warnings") or []
        if args.local:
            # A dev machine may already have Postgres/Redis on the default port;
            # launch_app falls back to a free loopback port and warns about it.
            warnings = [w for w in warnings if "was busy; binding" not in str(w)]
        check(not warnings, "launch completed without warnings")
        db = launch.get("database") or {}
        check(db.get("container") == f"carbon-db-{APP}", f"database container = {db.get('container')}")
        check(launch.get("backup_policy_id"), "daily backup policy scheduled")
        check(undo_id, "composite undo snapshot recorded")

        # Operator-console REST contract used by the Recovery Center and the
        # global approval modal (session cookie, not the MCP bearer token).
        with opener.open(f"{base}/api/mcp/undo", timeout=15) as resp:
            undo_rest = json.loads(resp.read().decode())
        check(isinstance(undo_rest, list), "GET /api/mcp/undo returns a list")
        launch_undo = next((u for u in undo_rest if u.get("id") == undo_id), None)
        check(launch_undo is not None, "launch undo snapshot visible to operator REST API")
        if launch_undo is not None:
            n_steps = int(launch_undo.get("steps_count") or 0)
            check(n_steps >= 4, f"launch undo records composite steps ({n_steps})")
            steps = launch_undo.get("steps") or []
            check(
                isinstance(steps, list)
                and len(steps) == n_steps
                and all(isinstance(s, dict) and s.get("type") for s in steps),
                "undo list includes full typed step descriptors for the Recovery UI",
            )
        with opener.open(f"{base}/api/mcp/approvals", timeout=15) as resp:
            approvals_rest = json.loads(resp.read().decode())
        check(isinstance(approvals_rest, list), "GET /api/mcp/approvals returns a list")

        print("[5/7] verify app over nginx + DB reachable on shared network")
        # nginx reload is asynchronous; retry briefly so a worker swap cannot
        # race the first request (especially in local HTTP-only mode).
        body = ""
        for _ in range(20):
            try:
                if args.pebble:
                    body = sh(
                        [
                            "curl", "-fsS", "--max-time", "10",
                            "--cacert", str(pebble_bundle),
                            "--resolve", f"{domain}:443:127.0.0.1",
                            f"https://{domain}/",
                        ],
                        timeout=30,
                    ).stdout
                elif args.local:
                    body = sh(
                        ["curl", "-fsS", "--max-time", "10", "-H", f"Host: {domain}", "http://127.0.0.1/"],
                        timeout=30,
                    ).stdout
                else:
                    body = sh(
                        ["curl", "-fsS", "--max-time", "10", f"https://{domain}/"], timeout=30
                    ).stdout
            except CheckError:
                body = ""
            if "carbon-golden-ok" in body:
                break
            time.sleep(0.5)
        if args.pebble:
            check("carbon-golden-ok" in body, "app answers over HTTPS with a Pebble-issued cert")
            # Explicit chain check: nginx must present a leaf that verifies
            # against the Pebble root (not just curl -f succeeding).
            chain = run_cmd(
                [
                    "openssl", "s_client", "-connect", "127.0.0.1:443",
                    "-servername", domain, "-CAfile", str(pebble_bundle),
                    "-verify_return_error",
                ],
                input="",
                timeout=30,
            )
            check(
                "Verify return code: 0 (ok)" in chain.stdout,
                "nginx TLS chain verifies against the ACME CA root",
            )
        elif args.local:
            check("carbon-golden-ok" in body, "app answers over nginx with Host header (local mode)")
        else:
            check("carbon-golden-ok" in body, "app answers over HTTPS with a trusted cert")
        app_ct = f"carbon-{pipeline_id}"
        state = sh(["docker", "inspect", "-f", "{{.State.Running}}", app_ct], timeout=30).stdout.strip()
        check(state == "true", f"app container {app_ct} is running")
        sh(
            [
                "docker",
                "run",
                "--rm",
                "--network",
                "carbon-apps",
                "postgres:16-alpine",
                "pg_isready",
                "-h",
                db["container"],
                "-p",
                "5432",
            ],
            timeout=120,
        )
        check(True, f"{db['container']} resolves and accepts connections from carbon-apps network")

        db_name = db["database"]
        container = db["container"]
        docker_exec_postgres(
            container,
            db_name,
            "CREATE TABLE IF NOT EXISTS golden_check(id int primary key, note text);"
            "INSERT INTO golden_check VALUES (1, 'before-backup') "
            "ON CONFLICT (id) DO UPDATE SET note = 'before-backup';",
        )
        check(
            docker_exec_postgres(container, db_name, "SELECT note FROM golden_check WHERE id=1")
            == "before-backup",
            "seed row written",
        )

        print("[6/7] backup -> mutate -> restore -> verify")
        backup = tool_payload(
            mcp.call_tool(
                "create_backup",
                {"target": launch["backup_target"], "label": f"{APP}-db"},
                timeout=300,
            )
        )
        backup_name = backup.get("name") if isinstance(backup, dict) else None
        check(bool(backup_name and backup_name.endswith(".sql.gz")), f"DB backup created: {backup_name}")
        docker_exec_postgres(
            container, db_name, "UPDATE golden_check SET note = 'mutated' WHERE id = 1"
        )
        check(
            docker_exec_postgres(container, db_name, "SELECT note FROM golden_check WHERE id=1")
            == "mutated",
            "database mutated after backup",
        )
        restored = tool_payload(
            mcp.call_tool(
                "restore_db_backup",
                {"backup_name": backup_name, "container_id": container, "database": db_name},
                timeout=300,
            )
        )
        check(
            isinstance(restored, dict) and restored.get("status") == "restored",
            "restore_db_backup reports restored",
        )
        check(
            docker_exec_postgres(container, db_name, "SELECT note FROM golden_check WHERE id=1")
            == "before-backup",
            "restored data matches pre-backup state",
        )

        print("[7/7] undo_change rollback")
        undo = tool_payload(mcp.call_tool("undo_change", {"id": undo_id}, timeout=300))
        actions = pull_actions(undo)
        print("  actions: " + "; ".join(actions))
        joined = " | ".join(actions)
        check("removed container" in joined, "undo removed app/DB containers")
        check("removed volume" in joined, "undo removed DB volume")
        check("removed nginx site" in joined, "undo removed nginx site")
        check("removed backup policy" in joined, "undo removed backup policy")
        check("deleted deploy pipeline" in joined, "undo deleted deploy pipeline")
        rolled_back = True

        names_now = sh(["docker", "ps", "-a", "--format", "{{.Names}}"], timeout=30).stdout.split()
        check(app_ct not in names_now, f"app container {app_ct} removed")
        check(container not in names_now, f"DB container {container} removed")
        vols = sh(["docker", "volume", "ls", "-q"], timeout=30).stdout.split()
        check(f"carbon_{APP}_postgres_data" not in vols, "DB volume removed")

        policies = tool_payload(mcp.call_tool("list_backup_policies", {}))
        check(not policies, "backup policies list is empty after rollback")
        pipelines = tool_payload(mcp.call_tool("list_deploy_pipelines", {}))
        pip_list = pipelines.get("pipelines", pipelines) if isinstance(pipelines, dict) else pipelines
        check(not pip_list, "deploy pipelines list is empty after rollback")
        still = ""
        for _ in range(10):
            try:
                if args.local:
                    still = sh(
                        ["curl", "-fsS", "--max-time", "5", "-H", f"Host: {domain}", "http://127.0.0.1/"],
                        timeout=15,
                    ).stdout
                else:
                    with urllib.request.urlopen(f"https://{domain}/", timeout=10) as r:
                        still = r.read().decode(errors="replace")
            except Exception:
                still = ""
            if "carbon-golden-ok" not in still:
                break
            time.sleep(0.5)
        check("carbon-golden-ok" not in still, "site no longer serves the app")

        mode_label = " (Pebble TLS)" if args.pebble else (" (local mode)" if args.local else "")
        print("\nVPS GOLDEN PATH OK" + mode_label)
        tls_label = (
            "verified (Pebble HTTP-01)"
            if args.pebble and cert_ok
            else ("verified" if cert_ok else ("skipped (local)" if args.local else "not verified"))
        )
        print(f"  app: {APP} | domain: {domain} | tls: {tls_label}")
        return 0
    finally:
        if proc is not None and proc.poll() is None:
            if not args.keep_resources:
                if mcp is not None and undo_id and not rolled_back:
                    try:
                        mcp.call_tool("undo_change", {"id": undo_id}, timeout=180)
                    except Exception as e:
                        print(f"cleanup: undo failed: {e}", file=sys.stderr)
                # Best-effort force cleanup of anything the launch left behind.
                for cname in [f"carbon-db-{APP}"] + ([f"carbon-{pipeline_id}"] if pipeline_id else []):
                    run_cmd(["docker", "rm", "-f", cname])
                run_cmd(["docker", "volume", "rm", f"carbon_{APP}_postgres_data"])
            proc.terminate()
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()
        if log_file is not None:
            log_file.close()
            if args.keep_log:
                print(f"server log: {root / 'server.log'}")
        if args.pebble and not args.keep_resources:
            stop_pebble()
        if httpd is not None:
            httpd.__exit__(None, None, None)
        if args.keep_log:
            print(f"temp dir: {root}")
        else:
            shutil.rmtree(root, ignore_errors=True)


def pull_actions(undo) -> list[str]:
    if not isinstance(undo, dict):
        raise CheckError(f"unexpected undo_change response: {undo!r}")
    actions = undo.get("actions")
    if not isinstance(actions, list):
        raise CheckError(f"undo_change response missing actions: {undo!r}")
    return [str(a) for a in actions]


if __name__ == "__main__":
    try:
        sys.exit(main())
    except CheckError as e:
        print(f"\nVPS GOLDEN PATH FAILED: {e}", file=sys.stderr)
        sys.exit(1)
