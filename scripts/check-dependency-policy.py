#!/usr/bin/env python3
"""Check the pins and update sources of docs/dependency-policy.md (REL-009).

Self-contained, Python 3.12 standard library only, read-only and offline:

- every action used by a workflow is pinned to a full commit SHA with its
  version in a comment;
- Dependabot watches every ecosystem that has a committed lockfile or pin;
- the UI SDK beta packages are pinned to one exact version.

Usage: python scripts/check-dependency-policy.py [--self-test]
"""
from __future__ import annotations

import json
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]

# (ecosystem, directory) pairs Dependabot must watch.
WATCHED = {("github-actions", "/"), ("cargo", "/"), ("cargo", "/fuzz"), ("npm", "/"), ("pip", "/.github")}
USES = re.compile(r"^\s*(?:-\s+)?uses:\s*(\S+)[ \t]*(.*)$", re.MULTILINE)
# The same key in any other YAML form, which USES would miss.
ANY_USES = re.compile(r"""(?:^|[\s{,])(["']?)uses\1\s*:(?=\s|$)""")
PINNED = re.compile(r"^[\w.-]+/[\w./-]+@[0-9a-f]{40}$")
VERSION_COMMENT = re.compile(r"^# v\d+(\.\d+)*$")
EXACT = re.compile(r"^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$")


def check_actions(name: str, workflow: str) -> list[str]:
    problems = []
    for line in workflow.splitlines():
        if ANY_USES.search(re.sub(r"(^|\s)#.*", "", line)) and not USES.match(line):
            problems.append(f"{name}: write `{line.strip()}` as a plain `uses: owner/action@sha # vX.Y.Z` line")
    for action, comment in USES.findall(workflow):
        if action.startswith("./"):
            continue
        if not PINNED.match(action):
            problems.append(f"{name}: {action} is not pinned to a full commit SHA")
        elif not VERSION_COMMENT.match(comment.strip()):
            problems.append(f"{name}: {action} needs its version as a `# vX.Y.Z` comment")
    return problems


def check_dependabot(config: str) -> list[str]:
    found = set()
    for block in re.split(r"^\s*- package-ecosystem:", config, flags=re.MULTILINE)[1:]:
        ecosystem = block.split("\n", 1)[0].strip()
        directories = re.search(r"^\s+director(?:y|ies):(.*(?:\n\s+- .*)*)", block, re.MULTILINE)
        found |= {(ecosystem, d) for d in re.findall(r"/[\w./-]*", directories[1] if directories else "")}
    return [f"dependabot.yml: {ecosystem} in {directory} is not watched"
            for ecosystem, directory in sorted(WATCHED - found)]


def check_ui_sdk(packages: dict[str, dict]) -> list[str]:
    problems, versions = [], set()
    for name, package in sorted(packages.items()):
        for section in ("dependencies", "devDependencies", "optionalDependencies", "peerDependencies"):
            for dependency, version in package.get(section, {}).items():
                if dependency.startswith("@ui-sdk/"):
                    versions.add(version)
                    if not EXACT.match(version):
                        problems.append(f"{name}: {dependency} must be an exact version, not {version}")
    if len(versions) > 1:
        problems.append(f"@ui-sdk/* packages must move together, found {', '.join(sorted(versions))}")
    return problems


def main(argv: list[str]) -> int:
    if "--self-test" in argv:
        import unittest
        sys.path.insert(0, str(ROOT / "scripts" / "tests"))
        suite = unittest.defaultTestLoader.loadTestsFromName("test_dependency_policy")
        return 0 if unittest.TextTestRunner(verbosity=2).run(suite).wasSuccessful() else 1
    problems = []
    workflows = sorted((ROOT / ".github" / "workflows").glob("*.y*ml"))
    for workflow in workflows:
        problems += check_actions(workflow.name, workflow.read_text(encoding="utf-8"))
    problems += check_dependabot((ROOT / ".github" / "dependabot.yml").read_text(encoding="utf-8"))
    problems += check_ui_sdk({
        path.relative_to(ROOT).as_posix(): json.loads(path.read_text(encoding="utf-8"))
        for pattern in ("package.json", "apps/*/package.json", "packages/*/package.json")
        for path in ROOT.glob(pattern)})
    for problem in problems:
        print(f"FAIL: {problem}")
    if problems:
        print(f"{len(problems)} dependency policy violation(s). See docs/dependency-policy.md.")
        return 1
    print(f"PASS: {len(workflows)} workflows pin their actions; update sources and UI SDK pins are in place.")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
