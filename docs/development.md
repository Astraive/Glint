# Development workflow and local tooling

> **Current repository state:** Glint contains unreleased development source in a [Rust workspace](../Cargo.toml) and a [pnpm workspace](../pnpm-workspace.yaml), including the CLI, daemon, Windows manager scaffold, and shared components. The [planning archive](plan/README.md) is frozen; use the current workspace documentation rather than treating commands in the archive as runnable. No application or installer release has been published.

## Current repository tooling and prerequisites

For repository checks and local validation of the external backlog (`../.issues/`), use:

- **Python 3.12+** (standard library only; no third-party pip packages are required for repository or backlog checkers).
- **PowerShell 7+** (`pwsh`) for `scripts/publish-issues.ps1`, `scripts/configure-github.ps1`, `scripts/check-powershell.ps1`, and `.githooks/install.ps1`.
- **Git** (configured for LF normalization via [`.gitattributes`](../.gitattributes) and [`.editorconfig`](../.editorconfig)).
- **GitHub CLI (`gh`)**: optional for local development; required only for read-only API inspection or explicitly authorized remote configuration and publication runs.

For workspace development, use the Rust toolchain pinned in [rust-toolchain.toml](../rust-toolchain.toml) and the Node.js version pinned in [.node-version](../.node-version). Hosted workflows use the same Node.js pin; [package.json](../package.json) records the supported Node.js range and the pnpm pin.

Hosted CI compiles and tests the Rust workspace on Windows, Linux, and macOS. Windows 11 is the only current hands-on verification host; hosted checks do not establish native behavior or platform support. See the [OS test matrix and environment pinning](quality/test-matrix.md).

## Local repository and convention checks

These scripts inspect repository files (excluding Git metadata and build/cache directories) and work on a **fresh clone without requiring `../.issues/`**:

| Check | Exact command | Scope |
|---|---|---|
| Repository integrity and link check | `python scripts/check-repository.py` | Validates JSON syntax, balanced Markdown code fences, relative Markdown links and heading fragments inside the repo (including `docs/plan/`), and ensures no forbidden external backlog or ledger files were committed |
| Commit / PR title conventions | `python scripts/check-conventions.py --message-file <path>` | Validates the Conventional Commit subject format `type(scope): subject [TICKET-ID]` |
| PR title check | `python scripts/check-conventions.py --title "type(scope): subject [TICKET-ID]"` | Mutually exclusive alternative to `--message-file` for checking a proposed pull-request title |
| PowerShell validation | `pwsh -NoProfile -File scripts/check-powershell.ps1` | Parses repository `.ps1` files with PowerShell's AST parser without executing them |
| Crate dependency boundaries | `python scripts/check-crate-boundaries.py` (`--self-test` for the fixture tests) | Needs `cargo`; reads `cargo metadata --locked --no-deps` and fails on spike imports, core-to-adapter edges, OS-binding dependencies in core crates and apps, and OS-specific `cfg` outside the adapters ([module boundaries](architecture/module-boundaries.md#dependency-direction)). CI runs it in the Rust workspace job on Ubuntu |
| Dependency policy | `python scripts/check-dependency-policy.py` (`--self-test` for the fixture tests) | Fails on unpinned GitHub Actions, an ecosystem Dependabot does not watch and inexact UI SDK versions ([policy](dependency-policy.md)) |
| npm advisories | `pnpm audit:check`; offline fixtures: `node --test scripts/tests/check-npm-advisories.test.mjs` | Needs the network; fails on known advisories for the locked npm packages ([policy](dependency-policy.md#advisories)) |

`Co-authored-by:` trailers are allowed; the convention checker validates only the subject line.

CI runs these checks through the workflows under `.github/workflows/` using SHA-pinned actions, read-only contents permissions, and no `pull_request_target` execution. CI-only tooling is not an application runtime dependency and is not native-platform verification. Static repository and project configuration is documented in [GitHub setup](github-setup.md).

## External backlog regeneration and dry-run commands

The backlog, coverage slices, and derived reports stay strictly outside both Git repositories in `../.issues/` (excluded defensively by [`.gitignore`](../.gitignore)). Full tool behavior is documented in [backlog validation](backlog-validation.md) and [backlog publication](backlog-publication.md).

```bash
# Read-only external backlog validation (zero writes, network-free)
python scripts/validate-backlog.py
python scripts/validate-backlog.py --backlog-root ../.issues --source-root . --json
```

To preview the offline publication plan from `../.issues/` without touching GitHub or creating any local ledger or lock file:

```powershell
pwsh -NoProfile -File ./scripts/publish-issues.ps1 -DryRun
```

Live issue publication requires explicit authorization for its scope. Never copy local reports or `../.issues/` contents into Git.

## Opt-in Git hooks and commit rules

Repository hooks live under `.githooks/` (`pre-commit`, `commit-msg`, and `.githooks/install.ps1`) and are **opt-in** rather than silently forced on clone:

- `.githooks/pre-commit` requires a working Python 3.12+ and PowerShell 7, then runs repository hygiene and PowerShell parsing. It probes `python` and `python3` rather than accepting an unusable Windows Store alias. Installation refuses to replace another custom local hook path.
- `.githooks/commit-msg` invokes `scripts/check-conventions.py --message-file` to enforce the subject format.
- **Contributor identity rule:** commit under your own standard Git author identity (`user.name` / `user.email`). Hooks never force or rewrite identities, and `Co-authored-by:` trailers are permitted to credit shared work.

## Workspace workflows

The Rust and TypeScript workspaces use the current [module boundaries](architecture/module-boundaries.md). The [testing and quality gates](plan/06-engineering/testing-and-quality-gates.md) document the planning baseline. Development follows a test-first loop:

1. Write a failing contract test for the target ticket and verify the intended failure.
2. Implement the minimal complete behavior inside the owning crate without leaking platform-specific code into the shared core.
3. Run scoped format, lint and test commands for the touched components, plus manual native host verification on Windows 11 where desktop integration is affected. Workflows across crates have a shared harness; see the [test conventions](../tests/README.md).
4. Keep a recovery path (safe mode / CLI) reachable when testing debug desktop hosts, so a faulty surface never strands the desktop.

## Running the manager (Windows)

The manager (`apps/desktop`, MGR-001, [ADR 0011](adr/0011-manager-ui-stack-tauri-react-ui-sdk.md)) is a Tauri 2 window around a React + UI SDK UI. It reads the core over local IPC and never starts the core itself. It is only built for Windows; elsewhere `glint-desktop` exits with "unsupported".

```powershell
corepack pnpm@10.18.0 install --frozen-lockfile
corepack pnpm@10.18.0 --filter @glint/desktop build      # writes apps/desktop/dist, embedded by the binary
cargo run -p glint-daemon-app                             # terminal 1: the core (type `shutdown` to stop)
cargo run -p glint-desktop                                # terminal 2: the manager window
```

Set the same absolute `GLINT_HOME` in both terminals to use a throwaway data root. On Windows the core shows the theme on your desktop and takes the top edge of the screen while it runs; `GLINT_SURFACES=off` in its environment prevents that. On Linux it does so only when built with `--features linux-host` in `apps/daemon`, which needs the development packages of GTK 4 (4.14), gtk4-layer-shell and WebKitGTK 6.0 (Arch: `gtk4 gtk4-layer-shell webkitgtk-6.0`; Ubuntu: `libgtk-4-dev libgtk4-layer-shell-dev libwebkitgtk-6.0-dev`). On macOS it shows panels below the menu bar and reserves nothing. Build the UI before the Rust crate: without `apps/desktop/dist` the crate still compiles (CI does this on Linux and macOS, where Tauri is not a dependency), but the Windows binary only prints how to build the UI. For a release-style build add `--release --features custom-protocol` (not yet exercised; installers are REL-003's). UI checks: `corepack pnpm@10.18.0 --filter @glint/desktop typecheck`, `... test` and `pnpm lint`.

`node apps/desktop/e2e/window.mjs target/debug` runs the debug builds of `glint`, `glint-daemon` and `glint-desktop` together in a temporary home (only a debug build opens the WebView2 debugging port it needs) and uses the real window: it opens, chooses and drops a synthetic theme, installs, pins, uses, exports and removes it, walks through the welcome, Integrations, Customize and Settings pages, tries the navigation and command guard, and stops the core at the end. It moves the mouse for the drop, so leave the computer alone while it runs. The hosted Windows job runs it after `cargo test`. `glint-desktop FILE.glint` opens the review of that file, which is what a file association calls; the association itself is declared in `tauri.conf.json` and is registered by the installer that REL-003 builds.

### The manager's backdrop

`apps/desktop/src/backdrop` draws the picture behind the manager: one chrome sculpture per area, from distance functions in a single WebGL 2 shader (`shader.ts`). It is decoration. It is hidden from assistive technology and never the only sign of a state, so a page must say everything in its own text.

- **A new area** needs a mark in `src/AreaMark.tsx`, a number in `SCULPTURES` (`motion.ts`) and a `sculpture()` branch in the shader; a test fails while the number is missing.
- **State.** Two sculptures say something, always next to words that say it too: Home's sphere comes apart when the core is unwell, Installed's stack lifts apart to take in a file (`gapOf` in `motion.ts`).
- **Text over the backdrop** goes on the left of the page or on a `.plate`. The shader darkens the sculpture's lower left for the same reason. Colours come from `brand.css` only, as uniforms.
- **Cost.** It draws only while something changes, plus a slow drift at about 30 frames a second while the window is focused and was used in the last 20 seconds. Slow frames lower the drawing scale and then end the drift. The Motion switch, the system's reduced motion setting and a missing WebGL 2 each leave a still picture. Frame times on a real GPU have not been recorded yet.

## Contributor safety and workflow rules

- Never place `../.issues/` files, `issue.json` records, `publication-ledger.json`, `publication-ledger.lock`, derived backlog reports, personal media, proprietary fonts, or unredacted host paths inside either repository.
- Never commit unverified placeholder manifests, mock packages, or fake CI passes for unimplemented components.
- Record decisions as ADRs under [`docs/adr/`](adr/README.md) (register and process live there); `docs/plan/` is a frozen baseline.
- Do not edit `docs/plan/` to hide inconsistencies; fix them deliberately and keep accuracy labels (`CONFIRMED`, `RECOMMENDED`, `RESEARCH REQUIRED`, `NOT GUARANTEED`) honest.
- Verify internal relative links with `python scripts/check-repository.py` before opening a pull request.
