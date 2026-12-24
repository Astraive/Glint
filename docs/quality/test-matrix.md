# OS test matrix and environment pinning

This page records which operating systems and checks are real today, which are not, and which tool versions are pinned. It follows [ADR 0002](../adr/0002-windows-11-only-hands-on-test-host.md) and the plan's [OS matrix](../plan/06-engineering/testing-and-quality-gates.md#os-matrix) and [test environment policy](../plan/03-platforms/compatibility-matrix.md#test-environment-policy).

**Rule:** a compatibility claim attaches to a tested matrix row, never to an OS family. Only claim an environment after a real test passes there. A row that has not been exercised is `not-run`, and `not-run` is never reported as a pass.

Status values: `real` (executed and recorded), `ci` (ran on a hosted runner only), `not-run` (never executed), `pending` (not run because no hardware exists for it yet).

## Hosts that exist today

| Host | Kind | Version | Used for |
|---|---|---|---|
| Windows 11 Home Single Language | Physical, hands-on | OS version 10.0.26300; 1 monitor, 1920x1080, 125% scale (see [spike environment](../research/spikes/windows-appbar.md#environment)) | Hands-on and visual checks, local fmt/clippy/test |
| `windows-latest` | GitHub-hosted runner | Windows Server 2025, 10.0.26100; image `windows-2025-vs2026` 20261213.340.1 | Compile and test in CI |
| `ubuntu-latest` | GitHub-hosted runner | Ubuntu 26.04.1 LTS; image `ubuntu-26.04` 20261214.36.1 | Compile and test in CI; repository checks, fuzzing |
| `macos-latest` | GitHub-hosted runner | macOS 26.7.3 (25G342), Apple Silicon; image `macos-26-arm64` 20261215.0569.1 | Compile and test in CI |

Runner images move with GitHub and are not pinned. The versions above were read from the logs of [run 51025491682](https://github.com/Astraive/Glint/actions/runs/51025491682) (2026-12-22); the "Set up job" step of every run names the image it used, and each Rust job prints `rustc --version` and `cargo --version`. Pin a runner image only when a failure is traced to an image change.

CI is not native-platform verification. Linux and macOS are **compile-only platforms**: the Rust jobs carry that label, and Glint claims no more for them than that the workspace, `glint-linux` and `glint-macos` included, builds there. The portable tests that also run in those jobs never touch a desktop. Every Rust job writes this caveat to its step summary, and cargo runs with `--locked` so `Cargo.lock` is enforced (see [repository-checks.yml](../../.github/workflows/repository-checks.yml)).

## Matrix: OS and environment by check

**Pinned version** is the exact environment a row stands for. A result from another version belongs in a new row, or needs the pin moved in the same pull request. For a row without hardware the pin is the version to install first, chosen on 2026-12-22 as the current stable release; it says nothing about support.

**fmt / clippy / test** is `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test --workspace`. **Hands-on** is a person exercising real desktop integration. **Visual** is a person (or recorded capture) confirming what is on screen.

| Platform | Environment | Pinned version | fmt / clippy / test | Hands-on | Visual | Status |
|---|---|---|---|---|---|---|
| Windows | Windows 11, one display at 125% | 10.0.26300 | real (local) and ci (`windows-latest`) | real for the SPK-001 and SPK-008 code spikes; product hosts not-run | not-run (pending SPK-002) | Hands-on host. Second display/DPI combination not-run |
| Linux | Arch, Hyprland (Wayland) | Arch snapshot 2026-12-21; Hyprland 0.57.2 | ci (`ubuntu-latest`, no compositor) | not-run | not-run | **Pending hardware** |
| Linux | KDE Plasma (Wayland) | Arch snapshot 2026-12-21; Plasma 6.8.4 | ci (`ubuntu-latest`, no compositor) | not-run | not-run | **Pending hardware** |
| Linux | GNOME (Wayland) | Arch snapshot 2026-12-21; GNOME Shell 51.2, no extensions | ci (`ubuntu-latest`, no compositor) | not-run | not-run | **Pending hardware** |
| Linux | Sway (Wayland) | Arch snapshot 2026-12-21; Sway 1.12 | ci (`ubuntu-latest`, recorded IPC fixtures only) | not-run | not-run | **Pending hardware** |
| Linux | Niri (Wayland) | Arch snapshot 2026-12-21; Niri 26.04 | ci (`ubuntu-latest`, recorded IPC fixtures only) | not-run | not-run | **Pending hardware** |
| Linux | X11 session, Xfce | Arch snapshot 2026-12-21; X.Org Server 26.1.0, xfwm4 4.20.0 | ci (`ubuntu-latest`, no X server) | not-run | not-run | **Pending hardware** |
| macOS | Apple Silicon | macOS 26.7.3 (25G342), the version CI runs | ci (`macos-latest`, no AppKit UI) | not-run | not-run | **Pending hardware** |
| macOS | Intel | macOS 26.7.4, from the last release line that supports Intel | not-run (no runner assigned) | not-run | not-run | **Pending hardware** |

The Linux rows share one distribution so that a difference between them comes from the desktop. "Arch snapshot" is that day's [Arch Linux Archive](https://wiki.archlinux.org/title/Arch_Linux_Archive) state, which fixes every other package too: kernel, Mesa, PipeWire, portals. The desktop versions were read from Arch's package pages; nobody has installed the snapshot yet, so the first person to use a row confirms them with `pacman -Q` and corrects the pin if needed. GPU, display and scale are properties of the machine; record them with the run, because they cannot be chosen before one exists.

A pending row stays `not-run` until someone runs it on real hardware and attaches evidence. The `ci` entries support no claim beyond "it compiled and its portable tests passed on a hosted runner".

The [native host spikes](../../.github/workflows/native-host-spikes.yml) go one step further and open windows on hosted runners: a headless Sway 1.11 on `ubuntu-latest`, the login session of `macos-latest` and the desktop of `windows-latest`. They change no row above. Those machines have no GPU, no real display and no person, and none is a pinned environment, so their results count as `ci` and are recorded only in the [spike reports](../research/spikes/README.md).

[Native surface hosts](../../.github/workflows/native-hosts.yml) does the same with the product: the real `glint-daemon` shows the default theme in Sway, GNOME Shell, Weston, Openbox and xfwm4 sessions without a screen, and in the login session of a virtual Mac. What a person still has to see is in the architecture page, [for Linux](../architecture/surfaces.md#still-to-be-seen-on-a-real-linux-desktop) and [for macOS](../architecture/surfaces.md#still-to-be-seen-on-a-real-mac).

## Pinned toolchains

| Tool | Pin | Where it is pinned |
|---|---|---|
| Rust | 1.95.0, components `rustfmt` and `clippy`, minimal profile | [rust-toolchain.toml](../../rust-toolchain.toml); applied on CI by the Rust setup action |
| Rust for fuzzing | nightly-2026-12-15, with `cargo-fuzz` 0.13.2 | [scripts/fuzz.sh](../../scripts/fuzz.sh), [fuzz.yml](../../.github/workflows/fuzz.yml) |
| Node.js | 24.24.0 on CI; `>=24.0.0` accepted | [.node-version](../../.node-version); `engines` in [package.json](../../package.json) |
| pnpm | 10.18.0 | `packageManager` in [package.json](../../package.json) |
| Biome (TypeScript lint) | 2.6.11, exact | `devDependencies` in [package.json](../../package.json) and [biome.json](../../biome.json); run with `pnpm lint` |
| Python | 3.12 on CI (repository checks); 3.12+ locally | `python-version` in [repository-checks.yml](../../.github/workflows/repository-checks.yml); [development guide](../development.md) |
| PowerShell | 7+ (`pwsh`) | [development guide](../development.md) |

Record the exact `node --version` with evidence from a machine that does not use the pin. Manager UI dependencies are pinned exactly per [ADR 0011](../adr/0011-manager-ui-stack-tauri-react-ui-sdk.md) (supersedes ADR 0003).

## Recording environment evidence for spikes

Every spike report under [`docs/research/spikes/`](../research/spikes/README.md) starts with an **Environment** table, as the plan's [decision outputs](../plan/08-research/feasibility-spikes.md#decision-outputs) require. Copy the one in the [Windows appbar spike](../research/spikes/windows-appbar.md#environment) and fill in:

| Item | How to capture it |
|---|---|
| OS and build | `winver`, or `[System.Environment]::OSVersion.Version` (Windows); `uname -a` and `/etc/os-release` (Linux); `sw_vers` (macOS) |
| Desktop / compositor | Name and exact version, session type (Wayland or X11) on Linux; Explorer version on Windows |
| Hardware | CPU architecture, GPU, displays (count, resolution, scale factor), power state if relevant |
| Toolchain | `rustc --version`, `cargo --version`, `node --version`, `pnpm --version`, `python --version` |
| Library versions | Exact versions from `Cargo.lock` or the lockfile, not ranges |
| Code revision | `git rev-parse --short HEAD`, and say whether the tree was clean |
| Date | ISO date of the run |

Then state, per matrix row touched, one of `pass`, `fail`, `blocked` or `not-run`, with the evidence (command output, log excerpt, or a screenshot/recording reference). Rules:

- Evidence must come from a real execution on the stated environment. Never copy results from a different host.
- Record absent environments as `not-run` with the reason (for example "no hardware"), never omit the row and never leave it blank.
- Distinguish what a process can observe about itself from what a person saw on screen; mark the latter `visual` only if someone actually looked.
- Keep no personal data or unredacted host paths in evidence.
- When a result changes a matrix row, update this page in the same pull request, and write an [ADR](../adr/README.md) if it changes support policy.

Milestone gate evidence is planned for `tests/evidence/gates/M0/`; no evidence there exists yet.
