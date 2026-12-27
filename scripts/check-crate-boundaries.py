#!/usr/bin/env python3
"""Enforce the crate dependency boundaries of docs/architecture/module-boundaries.md.

Self-contained, Python 3.12 standard library only. Reads `cargo metadata
--no-deps` (offline, `--locked`) and checks every workspace member's declared
dependencies (normal, dev, build and target-gated alike):

  R1  spike-never-imported   Product crates (crates/*, apps/*) must not depend
                             on a spikes/* crate, directly or through other
                             workspace crates.
  R2  core-no-adapter        Platform-independent crates (every crates/* member
                             except the adapters glint-windows, glint-linux and
                             glint-macos) must not depend on an adapter,
                             directly or through other workspace crates.
  R3  core-no-os-binding     Platform-independent crates must not depend
                             directly on an OS-binding crate (windows*, winapi*,
                             objc2*, cocoa, gtk*, webkit2gtk*, wayland-*, ...).
  R4  app-no-os-binding      apps/* stay thin: no direct OS-binding crate.
                             They reach the OS through adapter crates.
  R5  os-cfg-in-adapter      Source under crates/* and apps/* must not branch on
                             the operating system (`cfg` with target_os,
                             target_family, target_vendor, windows or unix)
                             outside the adapters and the files in ALLOW_OS_CFG.

Rules are pattern-based on workspace paths, so new crates are covered without
editing this file. OS-binding rules are direct-only: a cross-platform
dependency such as `dirs` or `rusqlite` legitimately pulls `windows-sys` under
`cfg(windows)`, and flagging that would force a permanent allow-list. Workspace
edges are followed transitively, because an adapter or spike reached through an
intermediate crate is still a leak.

R5 reads the non-test source of each member (src/ and build.rs); tests may
select what they run by OS.

Usage: python scripts/check-crate-boundaries.py [--self-test]
"""
from __future__ import annotations

import json
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]

ADAPTERS = {"glint-windows", "glint-linux", "glint-macos"}

# Crates whose purpose is to bind to one operating system's API.
OS_BINDING = re.compile(
    r"^(windows([-_].+)?|winapi([-_].+)?|winreg|webview2-com([-_].+)?|"
    r"objc2?([-_].+)?|cocoa([-_].+)?|core-foundation([-_].+)?|core-graphics([-_].+)?|"
    r"gtk[0-9]*([-_].+)?|gdk[0-9]*([-_].+)?|webkit2gtk([-_].+)?|wayland-.+|smithay-.+|"
    r"x11([-_].+)?|xcb|xcb-.+|x11rb([-_].+)?|zbus|dbus([-_].+)?|"
    r"wry|tao)$"
)

# Explicit, reviewed exceptions: (workspace crate, dependency) -> reason.
# Covers both R3/R4 (OS-binding crate) and R2 (adapter). Add an entry only when
# a ticket justifies it, and name that ticket in the reason. Example
# (not active):
#   ("glint-storage", "windows-sys"): "STO-123: needs LockFileEx; no portable crate",
ALLOW: dict[tuple[str, str], str] = {
    ("glint-ipc", "windows-sys"): (
        "COR-009, SEC-002 (ADR 0010): named pipe I/O with a deadline and the user at the "
        "other end of a pipe, which interprocess does not offer; confined to src/windows.rs"
    ),
}

# R5 exceptions: source file -> (predicates it may use, reason). These files
# need a small OS branch around a portable std or crate call and must not depend
# on an adapter (R2). Everything else goes into glint-windows/linux/macos.
FAMILY = frozenset({"unix", "windows"})
ALLOW_OS_CFG: dict[str, tuple[frozenset[str], str]] = {
    "crates/glint-installer/src/fsutil.rs":
        (FAMILY, "COR-011: flush a directory after renames; only Unix has a call for it"),
    "crates/glint-ipc/src/endpoint.rs":
        (FAMILY | {"target_os"}, "COR-003: owner-only endpoint; macOS cannot set a socket mode at bind"),
    "crates/glint-ipc/src/lib.rs":
        (FAMILY, "SEC-002: declares windows.rs, the crate's one module with Win32 calls (ADR 0010)"),
    "crates/glint-ipc/src/stream.rs":
        (FAMILY | {"target_os"}, "COR-009, SEC-002: deadlines and peer users of pipes and sockets (ADR 0010)"),
    "crates/glint-package/src/reader.rs":
        (FAMILY, "PKG-001: staging root mode check, share mode of the private copy"),
    "crates/glint-package/src/seal.rs":
        (FAMILY, "PKG-001: file modes or an icacls entry make an extracted tree immutable"),
    "crates/glint-package/src/staging.rs":
        (FAMILY, "PKG-001: private file modes; PKG-007: identity of the open staging directory"),
    "crates/glint-storage/src/paths.rs":
        (FAMILY | {"target_os"}, "INS-001, INS-010: the base directory layout and SQLite's path limit of the host"),
    "crates/glint-system/src/lib.rs":
        (FAMILY, "COR-010: declares session_end.rs, the signals that glint-linux and glint-macos share"),
    "crates/glint-diagnostics/src/report.rs":
        (FAMILY | {"target_os"}, "CLI-003: names the desktop session in diagnostics"),
    "crates/glint-diagnostics/src/redact.rs":
        (FAMILY, "CLI-003: recognises drive-letter paths"),
    "apps/desktop/src-tauri/build.rs":
        (FAMILY, "MGR-001: tauri is a Windows-only dependency (ADR 0011)"),
    "apps/desktop/src-tauri/src/lib.rs":
        (FAMILY, "MGR-001: tauri is a Windows-only dependency (ADR 0011)"),
    "apps/desktop/src-tauri/src/main.rs":
        (FAMILY, "MGR-001: tauri is a Windows-only dependency (ADR 0011)"),
}
CFG = re.compile(r"\bcfg(?:_attr)?\s*\(|\bcfg(?:_select)?\s*!\s*[(\[{]")
# String and character literals are matched so that `//` inside one is no comment.
LITERAL_OR_COMMENT = re.compile(
    r"""\br(#*)".*?"\1|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])'|//[^\n]*""", re.DOTALL)
OS_PREDICATE = re.compile(r"(?<!\")\b(target_os|target_family|target_vendor|windows|unix)\b")


def os_cfgs(source: str) -> list[tuple[int, str]]:
    """Return (line, predicate) for every OS predicate inside a `cfg`."""
    # Blank line comments, which often quote a cfg; positions stay the same.
    code = LITERAL_OR_COMMENT.sub(lambda m: " " * len(m[0]) if m[0].startswith("//") else m[0], source)
    found = []
    for start in CFG.finditer(code):
        depth, end = 1, start.end()
        while depth and end < len(code):
            depth += (code[end] in "([{") - (code[end] in ")]}")
            end += 1
        for match in OS_PREDICATE.finditer(code, start.end(), end):
            found.append((code.count("\n", 0, match.start()) + 1, match[1]))
    return found


def check_sources(metadata: dict, root: Path = ROOT,
                  allow: dict[str, tuple[frozenset[str], str]] = ALLOW_OS_CFG) -> list[str]:
    problems = []
    unused = set(allow)
    for p in metadata["packages"]:
        if classify(p["manifest_path"], root) not in ("crate", "app") or p["name"] in ADAPTERS:
            continue
        member = Path(p["manifest_path"]).parent
        for path in [member / "build.rs", *sorted((member / "src").rglob("*.rs"))]:
            if not path.is_file():
                continue
            file = path.resolve().relative_to(root.resolve()).as_posix()
            allowed = allow.get(file, (frozenset(), ""))[0]
            for line, predicate in os_cfgs(path.read_text(encoding="utf-8")):
                unused.discard(file)
                if predicate not in allowed:
                    problems.append(
                        f"R5 os-cfg-in-adapter: {p['name']} branches on `{predicate}` at {file}:{line}; "
                        f"move the code into glint-windows/linux/macos or add a justified ALLOW_OS_CFG entry")
    problems += [f"R5 os-cfg-in-adapter: {file} no longer branches on the OS; remove its ALLOW_OS_CFG entry"
                 for file in unused]
    return sorted(problems)


def classify(manifest_path: str, root: Path) -> str:
    """Return 'app', 'crate', 'spike' or 'other' from the member's directory."""
    try:
        rel = Path(manifest_path).resolve().relative_to(root.resolve())
    except ValueError:
        return "other"
    top = rel.parts[0] if rel.parts else ""
    return {"apps": "app", "crates": "crate", "spikes": "spike"}.get(top, "other")


def check(metadata: dict, root: Path = ROOT) -> list[str]:
    members = set(metadata.get("workspace_members", [])) or None
    pkgs = [p for p in metadata["packages"] if members is None or p["id"] in members]
    kind = {p["name"]: classify(p["manifest_path"], root) for p in pkgs}
    edges: dict[str, list[str]] = {p["name"]: [] for p in pkgs}
    problems: list[str] = []

    for p in pkgs:
        name, k = p["name"], kind[p["name"]]
        if k not in ("crate", "app"):
            continue
        is_core = k == "crate" and name not in ADAPTERS
        for dep in p["dependencies"]:
            dname = dep["name"]
            dpath = dep.get("path") or ""
            if dpath and classify(str(Path(dpath) / "Cargo.toml"), root) == "spike":
                problems.append(f"R1 spike-never-imported: {name} -> {dname} (path {dpath}) imports spike code")
            elif dname in kind:
                edges[name].append(dname)
            if (name, dname) in ALLOW:
                continue
            if OS_BINDING.match(dname):
                if is_core:
                    problems.append(
                        f"R3 core-no-os-binding: {name} -> {dname} is an OS-binding crate; "
                        f"move the code into glint-windows/linux/macos or add a justified ALLOW entry")
                elif k == "app":
                    problems.append(
                        f"R4 app-no-os-binding: {name} -> {dname} is an OS-binding crate; "
                        f"apps stay thin and use adapter crates")

    for p in pkgs:
        name, k = p["name"], kind[p["name"]]
        if k not in ("crate", "app"):
            continue
        seen = {name}
        stack = [(name, [name])]
        while stack:
            cur, path = stack.pop()
            for nxt in edges.get(cur, []):
                if nxt in seen:
                    continue
                seen.add(nxt)
                chain = path + [nxt]
                stack.append((nxt, chain))
                text = " -> ".join(chain)
                if kind[nxt] == "spike":
                    problems.append(f"R1 spike-never-imported: {text} ({nxt} is under spikes/)")
                elif k == "crate" and name not in ADAPTERS and nxt in ADAPTERS \
                        and (cur, nxt) not in ALLOW:
                    problems.append(
                        f"R2 core-no-adapter: {text} (core crate {name} reaches adapter {nxt})")
    return sorted(set(problems))


def load_metadata() -> dict:
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--no-deps"],
        cwd=ROOT, capture_output=True, text=True, encoding="utf-8")
    if out.returncode != 0:
        print(f"FAIL: cargo metadata exited {out.returncode}\n{out.stderr}", file=sys.stderr)
        sys.exit(2)
    return json.loads(out.stdout)


def main(argv: list[str]) -> int:
    if "--self-test" in argv:
        import unittest
        sys.path.insert(0, str(ROOT / "scripts" / "tests"))
        suite = unittest.defaultTestLoader.loadTestsFromName("test_crate_boundaries")
        return 0 if unittest.TextTestRunner(verbosity=2).run(suite).wasSuccessful() else 1
    metadata = load_metadata()
    problems = check(metadata) + check_sources(metadata)
    n = len(metadata["workspace_members"])
    for line in problems:
        print(f"FAIL: {line}")
    if problems:
        print(f"{len(problems)} crate boundary violation(s) across {n} workspace members.")
        return 1
    print(f"PASS: crate boundaries hold across {n} workspace members.")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
