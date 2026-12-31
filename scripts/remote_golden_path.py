#!/usr/bin/env python3
"""Run the Carbon golden path on ANY remote Ubuntu VPS over SSH.

This is the provider-agnostic counterpart to the Hetzner nightly workflow.
A real operator typically buys a cheap KVM VPS (any provider), gets an IP +
root password/key, and wants to know "does Carbon actually work on my box?".
This script uploads a Linux Carbon binary and the golden-path validators,
then runs `scripts/vps_golden_path.py` on the server in public mode:

    launch_app -> clone/build -> Postgres -> Nginx -> real Let's Encrypt
    HTTP-01 TLS -> backup -> mutate -> restore -> undo_change rollback.

It works from Linux, macOS and WSL. Password auth needs `sshpass`
(`apt-get install sshpass`); key auth and ssh-agent work without it.

SAFETY: the golden path installs missing runtime packages (docker.io, nginx),
writes its own uniquely-named Nginx site, creates containers/volumes, and
removes only the resources it created. It is designed to coexist with other
sites on the box, but it still makes system changes - read the preflight
report and pass --yes to skip the confirmation. Do NOT point this at a box
you cannot afford to have Docker/Nginx reloaded on.

Examples
--------
    # SSH key / agent:
    python3 scripts/remote_golden_path.py --host 203.0.113.10 --yes

    # Password (prefer the env var so it is not in shell history):
    export CARBON_VPS_PASSWORD='...'
    python3 scripts/remote_golden_path.py --host 203.0.113.10 --user root --yes

    # Explicit binary + domain:
    python3 scripts/remote_golden_path.py --host 203.0.113.10 \\
        --binary carbon-server/target/release/carbon \\
        --domain app.example.com --yes

Exit code mirrors the remote golden path (0 = full success).
"""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
REMOTE_DIR_DEFAULT = "/opt/carbon-golden"
REMOTE_SCRIPT = "vps_golden_path.py"
REMOTE_LIB = "golden_path.py"


def fail(msg: str) -> "None":
    print(f"error: {msg}", file=sys.stderr)
    sys.exit(2)


class Ssh:
    def __init__(
        self,
        host: str,
        user: str,
        port: int,
        key: str | None,
        password: str | None,
    ) -> None:
        self.host = host
        self.user = user
        self.port = port
        self.key = key
        self.password = password
        self.sshpass = shutil.which("sshpass")

    def _target(self) -> str:
        return f"{self.user}@{self.host}"

    def _base(self) -> list[str]:
        ssh = ["ssh"]
        if self.password:
            if not self.sshpass:
                fail(
                    "password auth needs sshpass locally "
                    "(apt-get install sshpass / brew install sshpass), "
                    "or use --ssh-key"
                )
            ssh = ["sshpass", "-e", "ssh"]
        ssh += [
            "-p",
            str(self.port),
            "-o",
            "StrictHostKeyChecking=accept-new",
            "-o",
            "ConnectTimeout=10",
        ]
        if self.key:
            ssh += ["-i", self.key]
        return ssh

    def _env(self) -> dict[str, str]:
        env = dict(os.environ)
        if self.password:
            env["SSHPASS"] = self.password
        return env

    def run(self, remote_cmd: str, check: bool = True) -> subprocess.CompletedProcess:
        args = self._base() + [self._target(), remote_cmd]
        res = subprocess.run(
            args,
            env=self._env(),
            capture_output=True,
            text=True,
            timeout=300,
        )
        if check and res.returncode != 0:
            fail(
                f"remote command failed ({res.returncode}): {remote_cmd}\n"
                f"stdout: {res.stdout[-1200:]}\nstderr: {res.stderr[-1200:]}"
            )
        return res

    def stream(self, remote_cmd: str) -> int:
        """Run a long remote command with output inherited (live streaming)."""
        args = self._base() + [self._target(), remote_cmd]
        return subprocess.run(args, env=self._env()).returncode

    def put(self, local: Path, remote: str) -> None:
        if not local.is_file():
            fail(f"upload source not found: {local}")
        scp = ["scp"]
        if self.password:
            if not self.sshpass:
                fail("password auth needs sshpass locally, or use --ssh-key")
            scp = ["sshpass", "-e", "scp"]
        scp += [
            "-P",
            str(self.port),
            "-o",
            "StrictHostKeyChecking=accept-new",
        ]
        if self.key:
            scp += ["-i", self.key]
        scp += [str(local), f"{self._target()}:{remote}"]
        res = subprocess.run(scp, env=self._env())
        if res.returncode != 0:
            fail(f"scp failed for {local} -> {remote}")


def default_binary() -> Path:
    candidates = [
        REPO_ROOT / "carbon-server" / "target-linux" / "debug" / "carbon",
        REPO_ROOT / "carbon-server" / "target" / "release" / "carbon",
        REPO_ROOT / "carbon-server" / "target" / "debug" / "carbon",
    ]
    for c in candidates:
        if c.is_file():
            return c
    return candidates[0]


def preflight(ssh: Ssh) -> None:
    print("[remote] checking connectivity and host state...")
    info = ssh.run(
        "set -e; . /etc/os-release 2>/dev/null || true; "
        'echo "os=${PRETTY_NAME:-unknown}"; '
        'echo "kernel=$(uname -r)"; '
        'echo "arch=$(uname -m)"; '
        'echo "user=$(id -un)"; '
        'echo "disk:"; df -h / | tail -1; '
        "echo '--- listeners :80/:443 ---'; "
        "(ss -ltnp 2>/dev/null | grep -E ':(80|443)[[:space:]]' || echo none); "
        "echo '--- docker containers ---'; "
        "(docker ps --format '{{.Names}} ({{.Image}})' 2>/dev/null || echo 'docker not installed'); "
        "echo '--- nginx sites ---'; "
        "(ls /etc/nginx/sites-enabled 2>/dev/null || echo 'no nginx sites dir')"
    )
    print(info.stdout.strip())
    if "user=root" not in info.stdout:
        print(
            "\n[remote] warning: the golden path expects root (it installs packages "
            "and controls Docker/Nginx). Re-run with --user root or a sudo-capable user.",
            file=sys.stderr,
        )


def confirm(host: str, domain: str | None, yes: bool) -> None:
    if yes or os.environ.get("CARBON_CONFIRM_REMOTE") == "1":
        return
    domain_label = domain or "<public-ip-dashed>.sslip.io (real Let's Encrypt)"
    print("\n" + "=" * 72)
    print("This will run the FULL Carbon golden path on the remote VPS:")
    print(f"  host:   {host}")
    print(f"  domain: {domain_label}")
    print("It installs missing docker/nginx packages, reloads nginx, creates")
    print("containers/volumes, and cleans up only its own resources.")
    print("=" * 72)
    try:
        ans = input("Type the host IP to continue, or press Enter to abort: ").strip()
    except (EOFError, KeyboardInterrupt):
        ans = ""
    if ans != host:
        fail("confirmation did not match host; aborted")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--host", default=os.environ.get("CARBON_VPS_HOST"), help="VPS IP or hostname")
    ap.add_argument("--user", default=os.environ.get("CARBON_VPS_USER", "root"))
    ap.add_argument("--port", type=int, default=int(os.environ.get("CARBON_VPS_PORT", "22")))
    ap.add_argument("--ssh-key", default=os.environ.get("CARBON_SSH_KEY"), help="path to SSH private key")
    ap.add_argument(
        "--password",
        default=os.environ.get("CARBON_VPS_PASSWORD"),
        help="SSH password (prefer CARBON_VPS_PASSWORD env; needs sshpass locally)",
    )
    ap.add_argument("--domain", default=os.environ.get("CERT_DOMAIN", ""), help="optional real domain")
    ap.add_argument("--binary", type=Path, default=default_binary(), help="local Linux carbon binary to upload")
    ap.add_argument("--remote-dir", default=REMOTE_DIR_DEFAULT)
    ap.add_argument("--keep-resources", action="store_true", help="leave golden containers/site for debugging")
    ap.add_argument("--keep-remote", action="store_true", help="do not delete uploaded files afterwards")
    ap.add_argument("--yes", action="store_true", help="skip the destructive-run confirmation")
    args = ap.parse_args()

    if not args.host:
        fail("provide --host (or set CARBON_VPS_HOST)")
    if not args.binary.is_file():
        fail(
            f"Linux binary not found: {args.binary}\n"
            "Build it in WSL/Docker, e.g. from the repo root:\n"
            "  docker run --rm -v \"$PWD\":/src -w /src/carbon-server "
            "-e CARGO_TARGET_DIR=/src/carbon-server/target-linux "
            "rust:1-bookworm cargo build --locked"
        )

    confirm(args.host, args.domain or None, args.yes)
    ssh = Ssh(args.host, args.user, args.port, args.ssh_key, args.password)

    preflight(ssh)

    print(f"[remote] preparing {args.remote_dir} on {args.host}...")
    ssh.run(f"mkdir -p {args.remote_dir}")
    print(f"[remote] uploading {args.binary.name} ({args.binary.stat().st_size // 1_048_576} MiB)...")
    ssh.put(args.binary, f"{args.remote_dir}/carbon")
    ssh.put(REPO_ROOT / "scripts" / REMOTE_SCRIPT, f"{args.remote_dir}/{REMOTE_SCRIPT}")
    ssh.put(REPO_ROOT / "scripts" / REMOTE_LIB, f"{args.remote_dir}/{REMOTE_LIB}")
    ssh.run(f"chmod +x {args.remote_dir}/carbon")

    passthrough = ["--binary", f"{args.remote_dir}/carbon", "--keep-log"]
    if args.domain:
        passthrough += ["--domain", args.domain]
    if args.keep_resources:
        passthrough.append("--keep-resources")
    remote_cmd = (
        f"cd {args.remote_dir} && "
        f"python3 -u {REMOTE_SCRIPT} " + " ".join(passthrough)
    )
    print("[remote] running golden path (output streams from the VPS)...")
    rc = ssh.stream(remote_cmd)

    if rc != 0:
        print("\n[remote] golden path failed; fetching newest server log...", file=sys.stderr)
        log = ssh.run(
            "LOG=$(ls -dt /tmp/carbon-vps-golden-*/server.log 2>/dev/null | head -n1); "
            'if [ -n "$LOG" ]; then echo "--- $LOG ---"; tail -n 200 "$LOG"; '
            f"else echo 'no server.log found; check {args.remote_dir}'; fi",
            check=False,
        )
        print(log.stdout[-6000:], file=sys.stderr)

    if not args.keep_remote:
        ssh.run(f"rm -rf {args.remote_dir}", check=False)
    else:
        print(f"[remote] files left in {args.remote_dir}")

    if rc == 0:
        print("\nREMOTE VPS GOLDEN PATH OK")
    else:
        print(f"\nREMOTE VPS GOLDEN PATH FAILED (remote exit {rc})", file=sys.stderr)
    return rc


if __name__ == "__main__":
    try:
        sys.exit(main())
    except KeyboardInterrupt:
        sys.exit(130)
