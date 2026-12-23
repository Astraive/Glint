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

## What is downloaded

Single files, from where the host publishes them: `raw.githubusercontent.com`
for GitHub, `/-/raw/` for GitLab.com. No clone, and no Git client. Other hosts
have no common address for a file, so they are
`GLINT_REGISTRY_HOST_UNSUPPORTED` until Glint has a Git client (SRC-003).

| File | When | At most |
|---|---|---|
| `registry.json` | see below | 16 MiB, 60 s |
| a preview (PNG, JPEG or WebP) | when that one is asked for (`glint theme browse --preview`) | 8 MiB, 60 s |
| a theme's `.glint` | `glint theme install` | the package limit, 15 min |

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

## What an index can do

It is a list, not a proof. `glint theme install` downloads the archive an entry
names, compares its SHA-256 with `integrity` before unpacking, and reads it with
the strict package reader. A package whose own ID or version is not the listed
one is refused (`GLINT_REGISTRY_NOT_AS_LISTED`). Its origin is the registry's
address ([ADR 0006](../adr/0006-package-identity-and-origin-collisions.md)), so
the same ID from another registry is a conflict, not an update.

An entry whose `path` is a directory instead of a `.glint` cannot be installed
before SRC-003.

The parser refuses three things the schema allows: the same version of a package
twice, a JSON key twice, and control characters in names. Both are held to the
cases in [`tests/package-fixtures/registry/`](../../tests/package-fixtures/README.md).

## Search

Searching reads the index in memory. Every word of the query must be in the name
or the ID; exact names come first. Previews are never loaded for a list.

`cargo bench -p glint-registry --bench search` measures it on a synthetic index.
