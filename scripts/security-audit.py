#!/usr/bin/env python3
"""The mechanical part of the security audit before a release (SEC-006).

    python scripts/security-audit.py [--issues OWNER/REPOSITORY]

Fails when the threat model names a test that does not exist, when a hazard has
no owner, when a crate other than glint-sources can reach the network, or when
a page of the manager can call a command that the audit does not know. With
--issues it also asks GitHub, through `gh`, for open P0 security issues, and
fails while there is one. It prints every threat whose control is not finished:
those are the residual risks. docs/security/audit-1.0.md says what a person
still has to judge. Python 3.12 standard library only.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import subprocess
import tomllib

ROOT = Path(__file__).resolve().parents[1]
THREATS = ROOT / "docs/security/threat-model.md"
# Crates that open connections, and the one that may.
NETWORK = re.compile(r"^(ureq|reqwest|hyper|curl|isahc|attohttpc|minreq|rustls|native-tls|tokio-tungstenite|tungstenite)$")
NETWORK_CRATE = "glint-sources"
# Everything the manager's page may ask for. Changing it is a security review.
MANAGER_CAPABILITIES = ROOT / "apps/desktop/src-tauri/capabilities/main.json"


def rows(text: str, identifier: str) -> dict[str, list[str]]:
    found = {}
    for line in text.splitlines():
        cells = [cell.strip() for cell in re.split(r"(?<!\\)\|", line)[1:-1]]
        if cells and re.fullmatch(identifier, cells[0]):
            found[cells[0]] = cells
    return found


def test_names() -> set[str]:
    sources = [p for top in ("crates", "apps", "tests", "spikes", "fuzz", "packages", "scripts", "themes")
               for p in (ROOT / top).rglob("*")
               if p.suffix in {".rs", ".ts", ".tsx", ".mjs", ".py"} and "node_modules" not in p.parts
               and "target" not in p.parts]
    names: set[str] = set()
    for path in sources:
        text = path.read_text(encoding="utf-8")
        # Test functions, and the names of fixtures in tables.
        names.update(re.findall(r"\bfn ([a-z0-9_]+)", text))
        names.update(re.findall(r'"([a-z0-9_]+)"', text))
        names.update(re.findall(r"^\s+([a-z0-9_]+),$", text, re.MULTILINE))
    return names


def named_tests(text: str) -> set[str]:
    """Names in the threat model that read like a sentence: a test or fixture."""
    return set(re.findall(r"`([a-z0-9]+(?:_[a-z0-9]+){2,})`", text)) - {"pull_request_target"}


def state(cell: str) -> str:
    """The first word that says how far a control is, or `Open`."""
    match = re.match(r"(?:Partly |Rules |Token |Package export |`theme\.storage` |Index checks |Import scan )?"
                     r"\**(Implemented|Partial|Prototyped|Planned|Gap)", cell, re.IGNORECASE)
    if match is None:
        return "open"
    word = match.group(1).lower()
    unfinished = re.search(r"\b(Partly|Planned|not yet|no product host|nothing calls)\b", cell)
    return "partial" if word == "implemented" and unfinished else word


def network_crates() -> list[str]:
    wrong = []
    for manifest in sorted([*ROOT.glob("crates/*/Cargo.toml"), *ROOT.glob("apps/**/Cargo.toml")]):
        data = tomllib.loads(manifest.read_text(encoding="utf-8"))
        name = data["package"]["name"]
        tables = [data, *data.get("target", {}).values()]
        used = {crate for table in tables for crate in table.get("dependencies", {}) if NETWORK.match(crate)}
        if used and name != NETWORK_CRATE:
            wrong.append(f"{name} depends on {', '.join(sorted(used))}; only {NETWORK_CRATE} may reach the network")
    return wrong


def manager_commands() -> list[str]:
    granted = json.loads(MANAGER_CAPABILITIES.read_text(encoding="utf-8"))["permissions"]
    listed = re.search(r"^pub const COMMANDS.*?= &\[(.*?)\];", (ROOT / "apps/desktop/src-tauri/src/commands.rs")
                       .read_text(encoding="utf-8"), re.DOTALL | re.MULTILINE)
    if listed is None:
        return ["the list of the manager's commands was not found in commands.rs"]
    commands = {"allow-" + name.replace("_", "-") for name in re.findall(r'"([a-z_]+)"', listed.group(1))}
    return [f"the manager's page is granted {name}, which is not one of its commands"
            for name in granted if name not in commands]


def open_p0_issues(repository: str) -> list[str]:
    query = f"repos/{repository}/issues?state=open&labels=priority:P0,type:security&per_page=100"
    answer = subprocess.run(["gh", "api", query], check=True, stdout=subprocess.PIPE, encoding="utf-8").stdout
    return [f"open P0 security issue #{issue['number']}: {issue['title']}" for issue in json.loads(answer)]


def main() -> int:
    parser = argparse.ArgumentParser(description="Audit the threat model, the network and the bridge allow-list.")
    parser.add_argument("--issues", metavar="OWNER/REPOSITORY", help="also fail on open P0 security issues")
    args = parser.parse_args()

    text = THREATS.read_text(encoding="utf-8")
    threats = rows(text, r"B\d+\.\d+")
    hazards = rows(text, r"H\d\d")
    if len(threats) < 70 or len(hazards) < 11:
        print("The tables of the threat model were not found.")
        return 1
    findings = [f"the threat model names `{name}`, which is no test or fixture"
                for name in sorted(named_tests(text) - test_names())]
    findings += [f"{name} has no owner" for name, cells in hazards.items() if "/issues/" not in cells[2]]
    findings += network_crates() + manager_commands()
    if args.issues:
        findings += open_p0_issues(args.issues)

    print("Threats whose control is not finished (residual risks):")
    counts: dict[str, int] = {}
    for name, cells in threats.items():
        status = state(cells[-1])
        counts[status] = counts.get(status, 0) + 1
        if status != "implemented":
            print(f"- {name} {status}: {cells[1]} [{cells[-2]}]")
    print("Threats: " + ", ".join(f"{count} {status}" for status, count in sorted(counts.items())))
    for finding in findings:
        print(f"FINDING: {finding}")
    print(f"{len(findings)} finding(s)")
    return 1 if findings else 0


if __name__ == "__main__":
    raise SystemExit(main())
