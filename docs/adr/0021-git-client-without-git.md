# ADR 0021: A small Git client of Glint's own for theme sources

- **Status:** Proposed
- **Date:** 2026-12-23
- **Ticket:** SRC-003, SRC-004, SRC-006, SRC-007 (external backlog)
- **Supersedes:** none. It adds to [ADR 0019](0019-registry-index-and-prebuilt-artifact.md): a registry entry that names a directory instead of a `.glint` is read with this client
- **Superseded by:** none
- **Plan label affected:** RECOMMENDED (consumers need no Git program)
- **Plan sections affected:** [Sources and download strategies](../plan/05-distribution/sources-and-download-strategies.md) (read-only)

## Context

A theme can be installed from a Git repository (`ThemeSource::Git`). The plan
wants that without a Git program on the user's computer, with the commit pinned,
and with only the theme's directory downloaded where the server allows it. A
repository is hostile input: a normal Git client has hooks, filters, submodules,
configuration and a working tree, and each has been a way to run code.

Glint needs very little of Git: ask for one commit, its directories and the files
of one of them, and check their object IDs. It never writes history, compares,
merges, checks out or pushes.

Counted on 2026-12-23 by resolving each choice against Glint's `Cargo.lock`:

| Choice | Crates that join the lockfile |
|---|---:|
| `gix` with its blocking HTTP client | 91 |
| `gix-protocol`, `gix-transport`, `gix-pack` and `gix-object` alone | 68 |
| Own client | 7 (`sha1-checked`, `sha1` and what they need) |

## Decision

1. Glint has its own read-only client in `glint-sources` (module `git`): Git
   protocol version 2 over `https`, the objects of a pack, and nothing else. It
   uses Glint's one HTTPS client (ADR 0018), so addresses, redirects, proxies,
   certificates and limits follow the same rules as every other request.
2. It asks for the commit with `deepen 1` and `filter blob:none`, then for exactly
   the files of the theme. A server without these features sends more; the size
   limits stay.
3. Object IDs are computed with `sha1-checked`, which refuses content that shows
   the marks of a known SHA-1 collision attack, as Git does. The installed
   package is identified by its SHA-256 as always.
4. There is no working tree and no configuration, and nothing in the module
   starts a program. Submodules, symbolic links and Git LFS pointers in a theme
   are errors.
5. Sign-ins come from the system's credential manager only, after the server
   asked, and are never stored by Glint. The adapters read them: the Credential
   Manager through `CredReadW`, the keychain and the Secret Service through the
   systems' own `security` and `secret-tool`.

## Consequences

- About 1,000 lines of Glint's own code read untrusted input. They are safe Rust,
  check every size before taking memory, and are tested against the real `git
  upload-pack` and against damaged and hostile answers.
- Servers must speak protocol version 2 (Git 2.18 of 2018 and later; GitHub, GitLab,
  Gitea and Forgejo do). Older ones, `ssh`, and repositories with SHA-256
  object IDs are refused with a clear error.
- If Glint ever has to write to repositories, this client is the wrong base.

## Alternatives considered

- **`gix`:** a mature pure-Rust implementation. It brings ten times the crates for
  features Glint must then switch off, its own HTTP stack beside Glint's or an
  adapter to it, and no ready-made partial fetch of one directory.
- **`libgit2`:** C code that reads hostile input, with its own TLS or a second one.
- **The Git program:** the plan rules it out for consumers, and a safe invocation
  depends on the user's version and configuration.
- **Archives of the hosts (`/archive/<ref>.tar.gz`):** no common address, whole
  repositories only, and no object IDs to check against.

## Migration notes

None: no public contract changes. The `#ref:directory` syntax was already part of
the proposed source grammar. IPC gains an optional `commit` of a package and the
`git` origin of an import within version 1.
