# Registries

A **registry** lists themes that can be installed. It is a Git repository with a
`registry.json`, the discovery index, whose
[draft v1 schema](https://github.com/Astraive/glint-library/blob/128d0a5/schemas/registry-v1.schema.json)
`glint-library` owns. Status: *proposed*, like the CLI commands that use it.

Code: [`crates/glint-registry`](../../crates/glint-registry/src/lib.rs); the
index parser is in [`glint-schema`](../../crates/glint-schema/src/registry.rs),
the HTTPS client in [`glint-sources`](../../crates/glint-sources/src/http.rs)
([ADR 0018](../adr/0018-ureq-and-rustls-for-https.md)).

Glint never needs a registry. The default theme is part of Glint, and installed
themes are files on this computer.

## Which registries

`config.toml` has them as `[registries.<name>]`
([application config](application-config.md)). The bundled default is
`official`, <https://github.com/Astraive/glint-library.git> at `main`. It is a
default like any other key: a user can point it elsewhere or choose another
default, and no other code has its address. The library has no `registry.json`
yet, so until it does Glint reports `GLINT_REGISTRY_NO_INDEX` for it.

`glint registry add NAME URL` appends an entry to the user's `config.toml` once
the index at `URL` was read. The rest of the file stays as it is. `URL` is a Git
source: `https://host/repository.git`, with `#ref` for a branch, tag or commit
and `#ref:directory` when `registry.json` is not at the root.

## Registry or theme

| In the directory | It is |
|---|---|
| a valid `registry.json`, whatever else | a registry |
| a `registry.json` that is invalid | an error, never a theme |
| no `registry.json`, a valid `glint.json` | one theme (`GLINT_REGISTRY_THEME_SOURCE` when added as a registry) |
| neither | `GLINT_REGISTRY_NO_INDEX` |

The rules are tested against a server on the same computer
([`classify.rs`](../../crates/glint-registry/tests/classify.rs)). The ignored test
there reads two public repositories over the network, neither of them the
official registry. It passed on Ubuntu and Windows runners in the
[same run](https://github.com/Astraive/Glint/actions/runs/51279415917) on 2026-12-23:
`octocat/Hello-World` at `7fd1a60` is neither, and `Astraive/Glint` at `1b6cb4e`,
directory `themes/default`, is the theme `official.default` 0.1.0. That run is red
as a whole: after both steps used here, an unrelated test of the CLI's exit codes
failed, which a later commit fixed.

## What is downloaded

Single files, from where the host publishes them: `raw.githubusercontent.com`
for GitHub, `/-/raw/` for GitLab.com. No clone. Other hosts have no common
address for a file, so a registry there is `GLINT_REGISTRY_HOST_UNSUPPORTED`.

| File | When | At most |
|---|---|---|
| `registry.json` | see below | 16 MiB, 60 s |
| a preview (PNG, JPEG or WebP) | when that one is asked for (`glint theme browse --preview`), and again once its copy is older than `registry.cache_ttl` | 8 MiB, 60 s |
| a theme's `.glint` | `glint theme install`, and `glint theme update` when the index has a newer version | the package limit, 15 min |

A request carries the address, `User-Agent: glint/<version>` and the `ETag` of
the cached index. It never says which themes are installed.

## Cache and states

The index is cached in `<cache>/registries/<name>/index.json` with its address,
`ETag` and the time the server last sent or confirmed it. It counts as current
for `registry.cache_ttl` (24 hours). An index from another address, a damaged
one, or one dated in the future is not current.

| `state` | Meaning |
|---|---|
| `updated` | Downloaded now |
| `unchanged` | The server confirmed the cached one (HTTP 304) |
| `cached` | Current, or `registry.auto_sync` is off: nobody was asked |
| `stale` | Refreshing failed, for example offline: the cached one is listed, with the reason and its age |

Without a cached index the reason is the error: `GLINT_REGISTRY_OFFLINE`,
`GLINT_REGISTRY_TIMEOUT`, `GLINT_REGISTRY_NO_INDEX` and so on. A refresh that
fails, an invalid index included, never replaces a cached one. `glint registry
sync` always asks, and fails when a registry could not be refreshed.

The manager's Discover page (MGR-005) uses the same client in its own process:
the list on this computer first, then `list`, and `refresh` for "Check again".
It shows the ID's first part as the author's own claim, since an index names no
author. With [`network.offline`](git-sources.md#offline-and-private) it asks
nobody. A preview is fetched per theme on a press. "Get" downloads the archive
into a private temporary folder, checks its digest, and hands it to the same
review and import as a dropped file, with the registry as its origin. The core
has no network code.

"Use an address" (MGR-006) takes what `glint theme install` and `glint registry
add` take. The manager first reads `registry.json` or `glint.json` there and shows
the whole address, the server and what the owner calls it; only a second press
downloads the theme or writes the registry to `config.toml`. The CLI and the
manager download with the same code, `Fetcher` in
[`fetch.rs`](../../crates/glint-registry/src/fetch.rs), which also asks the source
of an installed theme for a newer version.

### What the page believes

Nothing (MGR-013). Names, titles and addresses are shown as text on one line, cut
at 80 characters, without marks that turn or hide text
([`claimed.ts`](../../apps/desktop/src/claimed.ts)); an address of a package is
never cut and never a link. A picture is decoded in the manager's own process with
limits (PNG, JPEG or WebP, at most 4096 x 4096 pixels, no animation) and drawn
again as a new PNG ([`picture.rs`](../../apps/desktop/src-tauri/src/picture.rs));
the page asks no server, and shows the reason where there is no picture. "Glint's
registry" stands only beside the registry whose configured address is the bundled
one. Everything else is an "External source", whatever it calls itself.

## What an index can do

It is a list, not a proof. `glint theme install` downloads the archive an entry
names, compares its SHA-256 with `integrity` before unpacking, and reads it with
the strict package reader. A package whose own ID or version is not the listed
one is refused (`GLINT_REGISTRY_NOT_AS_LISTED`). Its origin is the registry's
address ([ADR 0006](../adr/0006-package-identity-and-origin-collisions.md)), so
the same ID from another registry is a conflict, not an update.

An entry whose `path` is a directory instead of a `.glint` is read with Glint's
[Git client](git-sources.md) and packed. `integrity` is then the SHA-256 of that
archive, which is the same on every system.

The parser refuses three things the schema allows: the same version of a package
twice, a JSON key twice, and control characters in names. Both are held to the
cases in [`tests/package-fixtures/registry/`](../../tests/package-fixtures/README.md).

## Search

Searching reads the index in memory. Every word of the query must be in the name
or the ID; exact names come first. Previews are never loaded for a list.

`cargo bench -p glint-registry --bench search` measures it on a synthetic index.
[One run](https://github.com/Astraive/Glint/actions/runs/51279415917) on GitHub-hosted runners (4 logical CPUs, x86_64, Rust 1.95.0, `bench`
profile) on 2026-12-23, median and slowest of 101 calls in milliseconds. It is a
baseline to compare with, not a promise, and says nothing about other hardware.

| Entries | `registry.json` | Step | Ubuntu 26.04 (image 20261214.36.1) | Windows Server 2025 (image 20261213.340.1) |
|---:|---:|---|---:|---:|
| 1,000 | 311,698 B | read and check the index | 2.712 (3.134) | 3.773 (4.237) |
| 1,000 | | list the newest | 0.161 (0.223) | 0.143 (0.383) |
| 1,000 | | search "midnight 7" | 0.191 (0.243) | 0.196 (0.215) |
| 10,000 | 3,156,511 B | read and check the index | 26.978 (29.178) | 45.102 (49.587) |
| 10,000 | | list the newest | 2.501 (3.596) | 2.523 (4.442) |
| 10,000 | | search "midnight 7" | 3.040 (3.120) | 3.075 (3.221) |

Other queries took the same time. Downloading is not included.
