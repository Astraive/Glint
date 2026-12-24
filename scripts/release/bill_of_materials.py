#!/usr/bin/env python3
"""Write what a Glint build contains: an SBOM and the licence texts (REL-007).

    python scripts/release/bill_of_materials.py --target x86_64-pc-windows-msvc \\
        --package glint-cli --package glint-daemon-app --npm @glint/desktop \\
        --sbom glint.cdx.json --notices THIRD-PARTY.txt

The Rust crates are those that `cargo metadata` links into the packages on the
target: normal dependencies, not build scripts' or tests'. Rust's standard library
is in every program too; its notices, with those of the crates inside it, come from
the toolchain. The npm packages are the production dependencies of a workspace
package, which needs `pnpm install` first. The SBOM is CycloneDX 1.6 JSON, the same
bytes for the same lockfiles and toolchain.
Python 3.12 standard library only.
"""
from __future__ import annotations

import argparse
from html.parser import HTMLParser
import json
from pathlib import Path
import re
import shutil
import subprocess
import tomllib
from urllib.parse import quote
import uuid

ROOT = Path(__file__).resolve().parents[2]
LICENCE_FILE = re.compile(r"^(licen[cs]e|copying|notice|copyright|unlicense)", re.IGNORECASE)


def run(*command: str) -> str:
    program = shutil.which(command[0])
    if program is None:
        raise SystemExit(f"{command[0]} is not installed")
    return subprocess.run(
        [program, *command[1:]], cwd=ROOT, check=True, stdout=subprocess.PIPE, encoding="utf-8"
    ).stdout


def licence_texts(directory: Path) -> list[tuple[str, str]]:
    return [
        (path.name, path.read_text(encoding="utf-8", errors="replace").strip())
        for path in sorted(directory.iterdir())
        if path.is_file() and LICENCE_FILE.match(path.name)
    ]


def component(kind: str, name: str, version: str, licence: str, directory: Path) -> dict:
    # `MIT/Apache-2.0` is how old crates write `OR`.
    return {
        "ref": f"pkg:{kind}/{quote(name, safe='/')}@{version}",
        "name": name,
        "version": version,
        "licence": licence.replace("/", " OR "),
        "texts": licence_texts(directory),
        "sha256": None,
        "needs": [],
    }


def crates(packages: list[str], target: str, features: list[str]) -> list[dict]:
    command = ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target]
    if features:
        command += ["--features", ",".join(features)]
    metadata = json.loads(run(*command))
    by_id = {package["id"]: package for package in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    lock = tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf-8"))
    checksums = {(p["name"], p["version"]): p.get("checksum") for p in lock["package"]}

    todo = [i for i in metadata["workspace_members"] if by_id[i]["name"] in packages]
    missing = set(packages) - {by_id[i]["name"] for i in todo}
    if missing:
        raise SystemExit(f"not in the workspace: {', '.join(sorted(missing))}")
    found: dict[str, dict] = {}
    while todo:
        package_id = todo.pop()
        if package_id in found:
            continue
        package = by_id[package_id]
        entry = component("cargo", package["name"], package["version"],
                          package["license"] or "", Path(package["manifest_path"]).parent)
        entry["own"] = package["source"] is None
        entry["root"] = package["name"] in packages
        entry["sha256"] = checksums.get((package["name"], package["version"]))
        linked = [dep["pkg"] for dep in nodes[package_id]["deps"]
                  if any(kind["kind"] is None for kind in dep["dep_kinds"])]
        entry["needs"] = [f"pkg:cargo/{by_id[i]['name']}@{by_id[i]['version']}" for i in linked]
        found[package_id] = entry
        todo += linked
    return list(found.values())


class PlainText(HTMLParser):
    """The text of a page."""

    def __init__(self, page: str) -> None:
        super().__init__()
        self.text = ""
        self.hidden = False
        self.feed(page)
        self.text = re.sub(r"\n[ \t]*\n\s*\n", "\n\n", self.text).strip()

    def handle_starttag(self, tag: str, attrs: list) -> None:
        self.hidden = tag == "title"

    def handle_endtag(self, tag: str) -> None:
        self.hidden = False

    def handle_data(self, data: str) -> None:
        self.text += "" if self.hidden else data


def standard_library() -> dict:
    share = Path(run("rustc", "--print", "sysroot").strip()) / "share"
    documents = share / "doc/rust"
    notices = documents / "COPYRIGHT-library.html"
    if notices.is_file():
        text = PlainText(notices.read_text(encoding="utf-8")).text
        # The page names the licences of the library's own files; the texts are beside it.
        named = [path for path in sorted((documents / "licenses").glob("*.txt")) if path.stem in text]
        texts = [(notices.name, text)]
    else:
        # Arch keeps the licences of its rust package elsewhere, and not that page.
        named = [path for path in sorted((share / "licenses/rust").rglob("*")) if path.is_file()]
        texts = []
    texts += [(path.name, path.read_text(encoding="utf-8", errors="replace").strip()) for path in named]
    if not all(any(title in text for _, text in texts) for title in ("Apache License", "Permission is hereby granted")):
        there = [str(path) for folder in (documents, share / "licenses/rust") for path in folder.rglob("*")]
        raise SystemExit(f"no licence texts of Rust's standard library; there is only: {there}")
    version = re.search(r"^release: (.+)$", run("rustc", "-vV"), re.MULTILINE)[1]
    entry = component("generic", "rust-std", version, "MIT OR Apache-2.0", share)
    return entry | {"texts": texts, "own": False, "root": True}


def npm_packages(workspace_package: str) -> list[dict]:
    listed = json.loads(run("pnpm", "--filter", workspace_package, "licenses", "list", "--prod", "--json"))
    return [
        component("npm", package["name"], version, licence, Path(directory)) | {"own": False, "root": True}
        for licence, packages in listed.items()
        for package in packages
        for version, directory in zip(package["versions"], package["paths"], strict=True)
    ]


def sbom(components: list[dict], target: str) -> dict:
    version = json.loads((ROOT / "apps/desktop/src-tauri/tauri.conf.json").read_text("utf-8"))["version"]
    glint = {"type": "application", "bom-ref": f"glint@{version}", "name": "Glint", "version": version,
             "licenses": [{"expression": "MIT"}],
             "properties": [{"name": "glint:target", "value": target}]}
    entries = []
    for item in components:
        entry = {"type": "library", "bom-ref": item["ref"], "name": item["name"],
                 "version": item["version"]}
        if not item["own"]:  # Glint's own crates are in no registry.
            entry["purl"] = item["ref"]
        if item["licence"]:
            entry["licenses"] = [{"expression": item["licence"]}]
        if item["sha256"]:
            entry["hashes"] = [{"alg": "SHA-256", "content": item["sha256"]}]
        entries.append(entry)
    needs = [{"ref": glint["bom-ref"], "dependsOn": [i["ref"] for i in components if i["root"]]}]
    needs += [{"ref": i["ref"], "dependsOn": sorted(set(i["needs"]))} for i in components]
    document = {
        "$schema": "http://cyclonedx.org/schema/bom-1.6.schema.json",
        "bomFormat": "CycloneDX", "specVersion": "1.6", "version": 1,
        "metadata": {"component": glint}, "components": entries, "dependencies": needs,
    }
    content = json.dumps(document, sort_keys=True)
    document["serialNumber"] = f"urn:uuid:{uuid.uuid5(uuid.NAMESPACE_URL, content)}"
    return document


def notices(components: list[dict]) -> str:
    others = [item for item in components if not item["own"]]
    by_text: dict[str, list[str]] = {}
    without = []
    for item in others:
        label = f"{item['name']} {item['version']} ({item['licence'] or 'no licence declared'})"
        if not item["texts"]:
            without.append(label)
        for _, text in item["texts"]:
            by_text.setdefault(text, []).append(label)
    parts = [f"Glint contains {len(others)} packages of other people. Their licences follow."]
    if without:
        parts.append("These come without a licence file; the declared licence applies:\n"
                     + "\n".join(f"- {label}" for label in without))
    parts += ["\n".join(f"- {label}" for label in labels) + "\n\n" + text
              for text, labels in by_text.items()]
    return ("\n\n" + "=" * 78 + "\n\n").join(parts) + "\n"


def main() -> None:
    parser = argparse.ArgumentParser(description="Write the SBOM and the licence texts of a build.")
    parser.add_argument("--target", required=True, help="Rust target triple")
    parser.add_argument("--package", action="append", default=[], help="Cargo package that is shipped")
    parser.add_argument("--features", action="append", default=[], help="Cargo features of the build")
    parser.add_argument("--npm", action="append", default=[], help="pnpm workspace package that is shipped")
    parser.add_argument("--sbom", type=Path, required=True)
    parser.add_argument("--notices", type=Path, required=True)
    args = parser.parse_args()
    found = {item["ref"]: item for item in crates(args.package, args.target, args.features)}
    library = standard_library()
    found[library["ref"]] = library
    for workspace_package in args.npm:
        for item in npm_packages(workspace_package):
            found.setdefault(item["ref"], item)
    components = [found[ref] for ref in sorted(found)]
    undeclared = [i["ref"] for i in components if not i["licence"] and not i["own"]]
    if undeclared:
        raise SystemExit(f"no licence declared: {', '.join(undeclared)}")
    args.sbom.write_text(json.dumps(sbom(components, args.target), indent=2) + "\n", encoding="utf-8")
    args.notices.write_text(notices(components), encoding="utf-8")
    print(f"{args.sbom}: {len(components)} components; {args.notices}: "
          f"{sum(bool(i['texts']) for i in components if not i['own'])} with a licence text")


if __name__ == "__main__":
    main()
