# Themes from Git

`glint theme install https://host/repository.git` installs a theme straight from
a Git repository (SRC-003), and a [registry](registries.md) entry may name a
directory of the registry's repository instead of a `.glint`. No Git program is
needed: `glint-sources` has a small read-only client
([ADR 0021](../adr/0021-git-client-without-git.md), *Proposed*).

## What is installed

| Source | Theme |
|---|---|
| `https://host/repository.git` | the root of the default branch |
| `https://host/repository.git#v1.2.0` | the root at a tag, a branch or a whole commit ID (40 digits) |
| `https://host/repository.git#main:themes/midnight` | that directory there |

When a tag and a branch have the same name the tag is meant, as in Git;
`refs/heads/NAME` and `refs/tags/NAME` are exact.

The name is resolved to a commit first, and the commit is what is read and
recorded (`commit` in `glint theme list --json`). When the branch moves later, the
installed theme stays as it is. `glint theme update --check` compares the commits
and says whether there is a newer version and which permissions it adds; it
installs nothing.

The directory is packed exactly like a local theme directory: hidden files, build
tooling and, in a project with a `package.json`, its sources are left out, nothing
is built, and the archive passes the same strict reader. So the same files give
the same digest from Git, a registry, a link or a file
([`source_agnostic.rs`](../../crates/glint-installer/tests/source_agnostic.rs)). A
theme that needs a build must have its `dist/` in the repository.

The identity of the source is the repository and the directory, without the
branch, tag or commit ([ADR 0006](../adr/0006-package-identity-and-origin-collisions.md)).

## What a repository cannot do

| In the theme's directory | Result |
|---|---|
| a submodule | `GLINT_SOURCE_GIT_SUBMODULE` |
| a symbolic link, wherever it leads | `GLINT_SOURCE_GIT_SYMLINK` |
| a file that is only a Git LFS pointer | `GLINT_SOURCE_GIT_LFS_POINTER` |
| a name that is unsafe on some system, or two that differ in case only | the package reader's `GLINT_PACKAGE_*` code, before anything is written |
| hooks, `.gitattributes`, `.gitmodules`, `package.json` scripts | nothing reads them |
| a `registry.json` | `GLINT_SOURCE_GIT_REGISTRY`: it is a registry |
| no `glint.json` | `GLINT_PACKAGE_MISSING_MANIFEST` |

A name that does not exist is `GLINT_SOURCE_GIT_REF_NOT_FOUND`, a directory
`GLINT_SOURCE_GIT_PATH_NOT_FOUND`, and an answer that is not Git, not protocol
version 2 or damaged `GLINT_SOURCE_GIT_PROTOCOL`. Every object is checked against
its ID. Limits: 256 MiB per download, 128 MiB per object, 1 GiB unpacked, 200,000
objects, and those of a [package](package-integrity.md), where directories count
like files. What a server says is repeated without control characters and cut to
200 characters.

## Cache

Objects are kept in `<cache>/git/<SHA-256 of the address>/`, so a second theme of
a repository or a newer commit downloads only the files that are new (SRC-006). A
lock file beside it lets one process at a time use a repository; another one waits,
and the system frees the lock when a process ends. A damaged object is
downloaded again. After each download, also one that was refused, repositories that were not used for 30 days
are removed, and the longest unused ones while all together have more than
512 MiB. Installed themes do not depend on the cache.

## Offline and private

Glint uses the network only for a command that needs it, and a request holds only
what is asked for: the repository, the name, the object IDs and
`User-Agent: glint/<version>`. No request says which themes are installed.

With `network.offline = true` in `config.toml` nothing is asked at all: commands
that need a server fail with `GLINT_REGISTRY_OFFLINE` or `GLINT_SOURCE_OFFLINE`,
exit 10. Installed themes, cached registry indexes, and themes at a commit whose
objects are cached still work. With `packages.allow_external_git = false` themes
come from registries only (`GLINT_CLI_GIT_NOT_ALLOWED`).

A server that wants a sign-in gets what the system's credential manager has for
its host, where Git itself keeps it. Glint only reads it, never stores or prints
it, and it is in no record or export. Without one the error is
`GLINT_SOURCE_AUTH_REQUIRED`, exit 9. An entry for one port of a host is not used
for another.

| System | Entry | Without Git, store it with |
|---|---|---|
| Windows | Credential Manager, `git:https://HOST` | `cmdkey /generic:git:https://HOST /user:NAME /pass` |
| macOS | keychain, internet password of `HOST` | `security add-internet-password -r htps -s HOST -a NAME -w` |
| Linux | Secret Service, `protocol=https server=HOST`; needs libsecret's `secret-tool` | `secret-tool store --label=Git protocol https server HOST user NAME` |

Tested in CI: the Windows and macOS stores with a real entry on hosted runners,
the Linux one with a stand-in for `secret-tool`, because a runner has no desktop
keyring.
