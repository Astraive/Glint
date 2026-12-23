#!/usr/bin/env python3
"""The release checklist, with nothing left unsaid (REL-006).

    python scripts/release/checklist.py run --where linux --output results.json
    python scripts/release/checklist.py report --job installer-windows=success \\
        results.json... > checklist.md

`run` carries out the items that a machine can check on this system. `report`
merges the results of several machines into a table and the text for the release
notes, which names everything that was not run. An item without a result is
`not-run`, never a pass. Both fail when an item failed. The release dry run
(.github/workflows/release-dry-run.yml) does all of it.
Python 3.12 standard library only.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[2]
EVERYWHERE = ("linux", "windows", "macos")


def cargo_test(package: str, *tests: str) -> list[str]:
    return ["cargo", "test", "--locked", "-p", package, *(a for test in tests for a in ("--test", test))]


def pnpm(package: str, script: str) -> list[str]:
    return ["pnpm", "--filter", package, "run", script]


# Item, what it covers, where it runs, and its commands.
AUTOMATED: dict[str, tuple[str, tuple[str, ...], list[list[str]]]] = {
    "platform-tests": ("All tests of the workspace", EVERYWHERE,
                       [["cargo", "test", "--workspace", "--locked"]]),
    "security-fixtures": ("Hostile packages, pages and imports", EVERYWHERE, [
        cargo_test("glint-package", "security", "zip_edge_cases", "references", "integrity", "staging_handles"),
        cargo_test("glint-renderer", "bridge_security", "navigation_policy", "asset_origin"),
        cargo_test("glint-cli", "hostile_import"),
    ]),
    "package-compatibility": ("Packages and databases of older formats", EVERYWHERE, [
        cargo_test("glint-schema", "compatibility", "fixtures"),
        cargo_test("glint-package", "roundtrip"),
        cargo_test("glint-storage", "migrations"),
    ]),
    "schema-versions": ("Schemas, generated types and versions agree", ("linux",), [
        pnpm("@glint/theme-schema", "check"),
        cargo_test("glint-surfaces", "typegen"),
    ]),
    "offline-boot": ("Glint starts and keeps its theme without a server", EVERYWHERE,
                     [cargo_test("glint-tests", "e2e")]),
    "rollback-smoke": ("A failed or interrupted change is undone", EVERYWHERE,
                       [cargo_test("glint-installer", "rollback", "transaction")]),
    "changelog": ("The changelog describes this version", ("linux",),
                  [[sys.executable, "scripts/release/checklist.py", "changelog"]]),
    "permission-audit": ("Permission names, allow-lists and threat model", ("linux",), [
        [sys.executable, "scripts/security-audit.py"],
        cargo_test("glint-renderer", "bridge_protocol"),
        cargo_test("glint-cli", "permissions"),
    ]),
    "accessibility": ("Automated accessibility checks", ("linux",), [
        pnpm("@glint/theme-default", "test"),
        pnpm("@glint/desktop", "test"),
        cargo_test("glint-cli", "a11y_lint"),
    ]),
    "licence-review": ("Licences of everything that is shipped", ("linux",),
                       [["pnpm", "licenses:check"], ["pnpm", "licenses:inventory:check"]]),
}

# On Linux the start is also tried where there is no network at all.
NO_NETWORK = ["sudo", "-n", "unshare", "--net", "env", "GLINT_HOME=/tmp/glint-without-network",
              "target/debug/glint-daemon", "--once"]

# What other jobs of the dry run find out.
JOBS = {
    "installer-windows": "Windows installer: install, use, update, remove",
    "package-linux": "Arch package: build, install, use, remove",
    "app-macos": "macOS app: bundle, start, remove",
}

# What only a person with the hardware or the certificate can do.
BY_HAND = {
    "windows-11": ("Hands-on Windows 11 matrix (WIN-009)", "needs the owner's computer"),
    "linux-desktops": ("Hands-on Linux desktops (LNX-006)", "no hardware"),
    "macos-hardware": ("Hands-on macOS (MAC-006)", "no hardware"),
    "screen-reader": ("The manager with a screen reader (A11Y-001)", "needs a person"),
    "signatures": ("Signatures of the builds (REL-007, REL-005)", "no certificate; the builds are not signed"),
}


def run_item(name: str, where: str) -> dict:
    _, _, commands = AUTOMATED[name]
    if (name, where) == ("offline-boot", "linux"):
        commands = [*commands, NO_NETWORK]
    started = time.monotonic()
    for command in commands:
        program = shutil.which(command[0])
        line = " ".join([Path(command[0]).name, *command[1:]])
        if program is None:
            return {"item": name, "where": where, "status": "not-run", "detail": f"{command[0]} is not installed"}
        print(f"::group::{name}: {line}", flush=True)
        code = subprocess.run([program, *command[1:]], cwd=ROOT, check=False).returncode
        print("::endgroup::", flush=True)
        if code:
            return {"item": name, "where": where, "status": "fail", "detail": f"`{line}` ended with {code}"}
    return {"item": name, "where": where, "status": "pass", "detail": f"{time.monotonic() - started:.0f} s"}


def report(results: list[dict]) -> str:
    by_key = {(r["item"], r["where"]): r for r in results}
    lines = []
    for name, (title, places, _) in AUTOMATED.items():
        for where in places:
            result = by_key.get((name, where), {"status": "not-run", "detail": "no result"})
            lines.append((title, where, result["status"], result["detail"]))
    for name, title in JOBS.items():
        result = by_key.get((name, "job"), {"status": "not-run", "detail": "no result"})
        lines.append((title, name.split("-")[1], result["status"], result["detail"]))
    lines += [(title, "by hand", "not-run", why) for title, why in BY_HAND.values()]
    counts = {status: sum(line[2] == status for line in lines) for status in ("pass", "fail", "not-run")}

    text = ["# Release checklist", "",
            f"{counts['pass']} pass, {counts['fail']} fail, {counts['not-run']} not run. "
            "A pass on a hosted machine is no hands-on check of a desktop.", "",
            "| Item | Where | Result | Detail |", "|---|---|---|---|"]
    text += [f"| {title} | {where} | {status} | {detail} |" for title, where, status, detail in lines]
    text += ["", "## For the release notes", "", "### Not run", ""]
    text += [f"- {title} ({where}): {detail}." for title, where, status, detail in lines if status == "not-run"]
    failed = [f"- {title} ({where}): {detail}." for title, where, status, detail in lines if status == "fail"]
    if failed:
        text += ["", "### Failed", "", *failed]
    return "\n".join(text) + "\n"


def changelog() -> int:
    """The newest section has entries."""
    text = (ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
    sections = re.split(r"^## ", text, flags=re.MULTILINE)[1:]
    entries = [line for line in sections[0].splitlines() if line.startswith("- ")] if sections else []
    print(f"{len(entries)} entries under {sections[0].splitlines()[0] if sections else 'nothing'}")
    return 0 if entries else 1


def main() -> int:
    parser = argparse.ArgumentParser(description="Carry out or summarise the release checklist.")
    commands = parser.add_subparsers(dest="command", required=True)
    run = commands.add_parser("run", help="carry out the items for this system")
    run.add_argument("--where", choices=EVERYWHERE, required=True)
    run.add_argument("--output", type=Path, required=True)
    merge = commands.add_parser("report", help="write the report from results")
    merge.add_argument("--job", action="append", default=[], metavar="NAME=RESULT",
                       help="the result of another job, as GitHub Actions names it")
    merge.add_argument("results", type=Path, nargs="*")
    commands.add_parser("changelog", help="check the newest section of the changelog")
    args = parser.parse_args()

    if args.command == "changelog":
        return changelog()
    if args.command == "run":
        results = [run_item(name, args.where) for name, (_, places, _) in AUTOMATED.items() if args.where in places]
        args.output.write_text(json.dumps(results), encoding="utf-8")
        for result in results:
            print(f"{result['status']:8} {result['item']}: {result['detail']}")
        return int(any(result["status"] == "fail" for result in results))
    results = []
    for path in args.results:
        text = path.read_text(encoding="utf-8").strip()
        # A machine that broke down before it could write leaves nothing.
        results += json.loads(text) if text else []
    for job in args.job:
        name, _, result = job.partition("=")
        if name not in JOBS:
            parser.error(f"unknown job {name}")
        status = {"success": "pass", "failure": "fail"}.get(result, "not-run")
        results.append({"item": name, "where": "job", "status": status, "detail": f"job {result or 'missing'}"})
    print(report(results), end="")
    return int(any(result["status"] == "fail" for result in results))


if __name__ == "__main__":
    raise SystemExit(main())
