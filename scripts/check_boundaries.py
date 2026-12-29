#!/usr/bin/env python3
"""Architectural boundary ratchet checker (stdlib only).

Tracks debt metrics so refactors can only move counts DOWN, never up.
Usage:
  python scripts/check_boundaries.py           # fail if any metric regresses above baseline
  python scripts/check_boundaries.py --update  # record current counts as new baseline
  python scripts/check_boundaries.py --report  # print current metrics without failing
"""
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RS_SRC = ROOT / "carbon-server" / "src"
UI_SRC = ROOT / "carbon-ui" / "src"
BASELINE = ROOT / "docs" / "planning" / "baseline" / "boundaries.json"


def strip_cfg_test(text: str) -> str:
    idx = text.find("#[cfg(test)]")
    return text[:idx] if idx != -1 else text


def measure() -> dict:
    m = {
        "foundation_imports_feature_or_app": 0,
        "rust_files_over_700_loc": 0,
        "feature_static_globals": 0,
        "mod_glob_reexports": 0,
        "main_rs_shims": 0,
        "duplicate_now_secs": 0,
        "command_new_outside_exec_platform": 0,
        "raw_error_json_literals": 0,
        "ui_explicit_any": 0,
        "ui_direct_page_api_calls": 0,
    }

    main_rs = RS_SRC / "main.rs"
    if main_rs.exists():
        m["main_rs_shims"] = len(
            re.findall(r'^pub\(crate\)\s+use\s+', main_rs.read_text(encoding="utf-8"), re.M)
        )

    for path in sorted(RS_SRC.rglob("*.rs")):
        rel = path.relative_to(RS_SRC).as_posix()
        text = path.read_text(encoding="utf-8", errors="replace")
        prod = strip_cfg_test(text)
        lines = text.count("\n") + 1

        if lines > 700:
            m["rust_files_over_700_loc"] += 1

        if rel.startswith(("core/", "platform/", "store/")):
            m["foundation_imports_feature_or_app"] += len(
                re.findall(r'\bcrate::(?:features|app)::', prod)
            )

        if rel.startswith("features/"):
            m["feature_static_globals"] += len(
                re.findall(r'^\s*(?:pub(?:\([^)]+\))?\s+)?static\s+', prod, re.M)
            )

        if path.name == "mod.rs":
            m["mod_glob_reexports"] += len(re.findall(r'^\s*pub\s+use\s+[^;]*::\*;', prod, re.M))

        if rel != "core/time.rs":
            m["duplicate_now_secs"] += len(re.findall(r'\bfn\s+now_secs\s*\(', prod))

        if not (rel == "core/exec.rs" or rel.startswith("platform/")):
            m["command_new_outside_exec_platform"] += len(re.findall(r'\bCommand::new\(', prod))

        if rel != "core/error.rs":
            m["raw_error_json_literals"] += len(re.findall(r'"error"\s*:', prod))

    for path in sorted(UI_SRC.rglob("*.ts")) + sorted(UI_SRC.rglob("*.tsx")):
        rel = path.relative_to(UI_SRC).as_posix()
        if rel.endswith(".test.ts") or rel.endswith(".test.tsx"):
            continue
        text = path.read_text(encoding="utf-8", errors="replace")
        if not rel.startswith("shared/api/"):
            m["ui_explicit_any"] += len(re.findall(r':\s*any\b|\bas\s+any\b|<any>', text))
        if "/pages/" in rel or rel.startswith("pages/"):
            m["ui_direct_page_api_calls"] += len(re.findall(r'\bapi\s*[<(]', text))

    return m


def main() -> int:
    current = measure()
    if "--report" in sys.argv:
        print(json.dumps(current, indent=2))
        return 0
    if "--update" in sys.argv or not BASELINE.exists():
        BASELINE.parent.mkdir(parents=True, exist_ok=True)
        BASELINE.write_text(json.dumps(current, indent=2) + "\n", encoding="utf-8")
        print(f"updated {BASELINE.relative_to(ROOT)}")
        print(json.dumps(current, indent=2))
        return 0

    base = json.loads(BASELINE.read_text(encoding="utf-8"))
    failed = []
    for k, v in current.items():
        limit = base.get(k, 0)
        if v > limit:
            failed.append(f"  REGRESSION {k}: {v} > baseline {limit}")
    # Also hard-fail foundation layering violations regardless of baseline
    if current["foundation_imports_feature_or_app"] > 0:
        msg = (
            f"  HARD FAIL foundation_imports_feature_or_app: "
            f"{current['foundation_imports_feature_or_app']} > 0"
        )
        if msg not in failed:
            failed.append(msg)

    if failed:
        print("BOUNDARY CHECK FAILED:", file=sys.stderr)
        for line in failed:
            print(line, file=sys.stderr)
        return 1
    print("boundary check passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
