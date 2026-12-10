"""Local SPK-011 driver. Only creates/reads its own generated fixture origins."""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import platform
import shutil
import statistics
import struct
import subprocess
import sys
import tarfile
import tempfile
import time
import zipfile
import zlib

PLATFORMS = ["windows", "linux", "macos"]
FILES = ("glint.json", "panel.html", "preview.png")
INDEX = "registry.json"


def encoded(obj):
    return json.dumps(obj, separators=(",", ":"), sort_keys=True).encode()


def ident(i):
    return f"fixture.theme-{i:05d}"


def location(i):
    return f"themes/{ident(i)}"


def fixture(i, version):
    # Real 512x256 grayscale PNG, high-entropy synthetic pixels, no third-party assets.
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    pixels = hashlib.shake_256(ident(i).encode()).digest(512 * 256)
    scanlines = b"".join(b"\0" + pixels[n:n+512] for n in range(0, len(pixels), 512))
    png = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">2I5B", 512, 256, 8, 0, 0, 0, 0))
           + chunk(b"IDAT", zlib.compress(scanlines, 0)) + chunk(b"IEND", b""))
    manifest = {"schemaVersion": 1, "kind": "theme", "id": ident(i), "name": ident(i),
                "version": f"{version}.0.0", "author": {"name": "Synthetic fixture"},
                "license": "MIT", "compatibility": {"glint": ">=0.1.0", "platforms": PLATFORMS},
                "renderer": {"kind": "glint-web", "entrypointVersion": 1},
                "optionalCapabilities": ["surface.panel"], "assets": {"preview": "preview.png"},
                "surfaces": {"panel": {"entry": "panel.html"}}}
    return {"glint.json": encoded(manifest), "preview.png": png,
            "panel.html": f"<!doctype html><title>Fixture {i} v{version}</title>".encode()}


def package(files):
    # Same byte representation for prebuilt artifact, archive and sparse-tree validation.
    if sorted(files) != sorted(FILES):
        raise ValueError("incomplete generated theme")
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w") as z:
        for name in sorted(files):
            info = zipfile.ZipInfo(name, (2000, 1, 1, 0, 0, 0))
            info.create_system = 3
            info.external_attr = 0o100644 << 16
            z.writestr(info, files[name], compress_type=zipfile.ZIP_STORED)
    return out.getvalue()


def entry(i, version, blob):
    return {"id": ident(i), "name": ident(i), "version": f"{version}.0.0", "kind": "theme",
            "path": location(i), "preview": location(i) + "/preview.png", "platforms": PLATFORMS,
            "integrity": "sha256:" + hashlib.sha256(blob).hexdigest()}


def catalog(rows):
    return encoded({"schemaVersion": 1, "registryId": "synthetic", "name": "Synthetic", "packages": rows})


def lookup(data, count, target, version):
    rows = json.loads(data)["packages"]
    matches = [row for row in rows if row["id"] == ident(target)]
    if len(rows) != count or len(matches) != 1 or matches[0]["version"] != f"{version}.0.0":
        raise ValueError("wrong catalog, release or search result")
    return matches[0]


def git(env, *args, cwd=None):
    return subprocess.run(["git", *args], cwd=cwd, env=env, stdout=subprocess.PIPE, check=True).stdout


def make_origin(root, env, count):
    origin = root / "origin.git"
    git(env, "init", "-q", "--bare", "--initial-branch=v1", str(origin))
    git(env, "-C", str(origin), "config", "uploadpack.allowFilter", "true")
    git(env, "-C", str(origin), "config", "uploadpack.allowAnySHA1InWant", "true")
    rows = []
    target = count - 1
    # One packed fixture origin, no duplicated 1.3 GB working copy at 10k.
    with subprocess.Popen(["git", "-C", str(origin), "fast-import", "--quiet"],
                          env=env, stdin=subprocess.PIPE) as proc:
        sink = proc.stdin

        def data(buf):
            sink.write(f"data {len(buf)}\n".encode() + buf + b"\n")

        def put(path, buf):
            sink.write(f"M 100644 inline {path}\n".encode())
            data(buf)

        for v in (1, 2):
            sink.write(f"commit refs/heads/v{v}\ncommitter Fixture <fixture@example.invalid> 94668480{v} +0000\n".encode())
            data(f"synthetic release {v}".encode())
            if v == 2:
                sink.write(b"from refs/heads/v1\n")
            for i in (range(count) if v == 1 else [target]):
                files = fixture(i, v)
                for name, buf in files.items():
                    put(location(i) + "/" + name, buf)
                blob = package(files)
                row = entry(i, v, blob)
                if v == 1:
                    rows.append(row)
                else:
                    rows[target] = row
                if i == target:
                    (root / f"v{v}.glint").write_bytes(blob)
            index = catalog(rows)
            put(INDEX, index)
            (root / f"v{v}.json").write_bytes(index)
            sink.write(b"\n")
        sink.write(b"done\n")
        sink.close()
        if proc.wait() != 0:
            raise RuntimeError("could not construct generated fixture origin")
    return [git(env, "-C", str(origin), "rev-parse", f"v{v}").decode().strip() for v in (1, 2)]


def archive(env, origin, rev, path, names):
    body = git(env, "-C", str(origin), "archive", "--format=tar.gz", rev, "--", path)
    found = {}
    with tarfile.open(fileobj=io.BytesIO(body), mode="r:gz") as tar:
        for member in tar:
            if member.isdir():
                continue
            if not member.isfile() or member.name not in names or member.name in found:
                raise ValueError("unexpected member in generated archive")
            found[member.name] = tar.extractfile(member).read()
    if set(found) != set(names):
        raise ValueError("incomplete generated archive")
    return found, len(body)


def trial(root, env, count, revs, strategy, client, verifier):
    origin = root / "origin.git"
    target = count - 1
    theme = location(target)
    repo = client / "checkout"
    staging = client / "staging"
    staging.mkdir(mode=0o700)
    trace = client / "packs"
    env = dict(env, GIT_TRACE_PACKFILE=str(trace))
    records = {}

    def run_stage(stage, operation):
        trace.write_bytes(b"")
        start = time.perf_counter_ns()
        value, byte_count = operation()
        elapsed = time.perf_counter_ns() - start
        if strategy == "sparse":
            with trace.open("rb") as stream:
                if stream.read(4) != b"PACK":
                    raise ValueError("missing client-side Git pack payload trace")
                byte_count = stream.seek(0, 2)  # raw received stream, not object-store size
        records[stage] = {"bytes": byte_count, "ms": elapsed / 1_000_000}
        return value

    def sparse(*args):
        return git(env, *args, cwd=repo)

    def discover(v):
        if strategy == "sparse":
            if v == 1:
                git(env, "clone", "-q", "--no-local", "--depth=1", "--filter=blob:none",
                    "--single-branch", "--branch=v1", "--no-tags", "--no-checkout",
                    origin.as_uri(), str(repo))
                sparse("sparse-checkout", "set", "--no-cone", "--skip-checks", "/" + INDEX)
            else:
                sparse("fetch", "-q", "--depth=1", "--filter=blob:none", "origin", "refs/heads/v2")
            sparse("checkout", "-q", "--detach", revs[v-1])
            if sparse("rev-parse", "--is-shallow-repository").strip() != b"true":
                raise ValueError("fixture clone is not shallow")
            data = (repo / INDEX).read_bytes()
            size = 0  # counted at the Git pack boundary in run_stage
        elif strategy == "archive":
            files, size = archive(env, origin, revs[v-1], INDEX, [INDEX])
            data = files[INDEX]
        else:
            data = (root / f"v{v}.json").read_bytes()
            size = len(data)
        return lookup(data, count, target, v), size

    def acquire(v, row):
        if strategy == "sparse":
            if v == 1:
                sparse("sparse-checkout", "set", "--no-cone", "--skip-checks", "/" + INDEX, "/" + theme + "/")
            tree = repo / theme
            blob = package({name: (tree / name).read_bytes() for name in FILES})
            size = 0
        elif strategy == "archive":
            files, size = archive(env, origin, revs[v-1], theme, [theme + "/" + n for n in FILES])
            blob = package({n: files[theme + "/" + n] for n in FILES})
        else:
            blob = (root / f"v{v}.glint").read_bytes()
            size = len(blob)
        dest = client / "candidate.glint"
        dest.write_bytes(blob)
        subprocess.run([verifier, "--verify-fixture", dest, staging, row["integrity"].removeprefix("sha256:"),
                        row["id"], row["version"]], env=env, check=True)
        return None, size

    row = run_stage("list", lambda: discover(1))
    if strategy != "index-only":
        run_stage("install", lambda: acquire(1, row))

        def update():
            row2, index_bytes = discover(2)
            _, package_bytes = acquire(2, row2)
            return None, index_bytes + package_bytes

        run_stage("update", update)
    return records


def isolated_env(home):
    # No caller Git config, remotes, credential helpers, hooks, prompts or network protocol.
    env = {k: os.environ[k] for k in ("PATH", "SystemRoot", "WINDIR", "PATHEXT", "TMP", "TEMP", "TMPDIR") if k in os.environ}
    env.update(HOME=str(home), USERPROFILE=str(home), XDG_CONFIG_HOME=str(home),
               GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull, GIT_ALLOW_PROTOCOL="file",
               GIT_TERMINAL_PROMPT="0", GIT_CONFIG_COUNT="3", GIT_CONFIG_KEY_0="core.hooksPath",
               GIT_CONFIG_VALUE_0=os.devnull, GIT_CONFIG_KEY_1="core.autocrlf", GIT_CONFIG_VALUE_1="false",
               GIT_CONFIG_KEY_2="gc.auto", GIT_CONFIG_VALUE_2="0", LC_ALL="C")
    return env


def summary(rows):
    out = {}
    for stage in ("list", "install", "update"):
        if stage not in rows[0]:
            out[stage] = None
            continue
        samples = [row[stage] for row in rows]
        out[stage] = {}
        for field in ("bytes", "ms"):
            vals = [s[field] for s in samples]
            out[stage][field] = [round(f(vals), 3) for f in (min, statistics.median, max)]
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("verifier", type=Path)
    parser.add_argument("--entries", default="1000,10000")
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--scratch-parent", type=Path, help="parent with space for a disposable fixture origin")
    args = parser.parse_args()
    sizes = list(map(int, args.entries.split(",")))
    if not (1 <= args.repeats <= 50 and sizes and all(1 <= n <= 10000 for n in sizes) and len(sizes) == len(set(sizes))):
        parser.error("expected distinct sizes 1..10000 and repeats 1..50")
    result = {"platform": platform.platform(), "python": platform.python_version(), "repeats": args.repeats,
              "zlib": zlib.ZLIB_RUNTIME_VERSION, "order": ["min", "median", "max"], "registries": {}}
    for count in sizes:
        with tempfile.TemporaryDirectory(dir=args.scratch_parent) as tmp:
            root = Path(tmp).resolve()
            env = isolated_env(root)
            result["git"] = git(env, "--version").decode().strip()
            revs = make_origin(root, env, count)
            record = {"revisions": revs, "strategies": {}}
            strategies = ["index-only", "sparse", "archive", "artifact"]
            samples = {s: [] for s in strategies}
            for rep in range(args.repeats):
                # Rotate who goes first; OS page cache is neither flushed nor controlled.
                for i in range(len(strategies)):
                    strategy = strategies[(i + rep) % len(strategies)]
                    with tempfile.TemporaryDirectory(dir=root) as c:
                        samples[strategy].append(trial(root, env, count, revs, strategy, Path(c), args.verifier))
            for strategy, rows in samples.items():
                record["strategies"][strategy] = summary(rows)
            result["registries"][count] = record
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
