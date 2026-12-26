# Opt-In Local Git Hooks

This directory contains lightweight, read-only local Git hooks for `Astraive/Glint`:

- `pre-commit` — runs `python scripts/check-repository.py` and `pwsh -NoProfile -File scripts/check-powershell.ps1`.
- `prepare-commit-msg` checks the primary author against the approved name and email pairs in [the convention checker](../scripts/check-conventions.py).
- `commit-msg` — runs `python scripts/check-conventions.py --message-file <path>` to enforce Conventional Commits with a stable ticket ID (`type(scope): subject [TICKET-ID]`) on the subject line.
- `pre-push` checks the authors of commits reachable from each branch being pushed. The Repository checks workflow applies the same policy to pull requests and pushes to `main`.

Use an approved human identity as the primary author. Credit AI tools with
`Co-authored-by: Name <email>` trailers. Glint allows its existing Dependabot
identity for dependency updates. Maintainers still add `[REL-009]` to the
Dependabot PR title before merging.

## Guarantees

- **Opt-in only:** hooks are never installed silently.
- **Repository-local only:** `.githooks/install.ps1` updates only `git config --local core.hooksPath .githooks`.
- **No identity tampering:** never modifies global Git configuration, `user.name`, `user.email`, or GPG/SSH signing settings.
- **No silent rewriting or autofix:** hooks reject invalid content with actionable messages instead of silently editing commit messages, staging files, or rewriting history.
- **Existing hook ownership:** the installer refuses to overwrite a different custom local `core.hooksPath`.

## Prerequisites

- **Git** (with Git Bash / `sh` on Windows)
- **Python 3.12+** (`python` or `python3` on `PATH`; hooks verify the interpreter works and skip unusable Windows Store aliases)
- **PowerShell 7** (`pwsh` on `PATH`)

## Installation

Run from the repository root:

```powershell
pwsh -NoProfile -File .githooks/install.ps1
```

Or configure manually without PowerShell:

```sh
git config --local core.hooksPath .githooks
```

## Inspect or Uninstall

Check current local hook configuration:

```powershell
pwsh -NoProfile -File .githooks/install.ps1 -Status
```

Remove `.githooks` from local configuration:

```powershell
pwsh -NoProfile -File .githooks/install.ps1 -Uninstall
```

For full commit, PR, and repository verification rules, see [CONTRIBUTING.md](../CONTRIBUTING.md), [docs/development.md](../docs/development.md), and [docs/issue-conventions.md](../docs/issue-conventions.md).
