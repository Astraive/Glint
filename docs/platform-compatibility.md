# Platform compatibility

What Glint was seen to do, and where. Each claim belongs to one tested
environment, never to a system in general ([DOC-003], [ADR 0002](adr/0002-windows-11-only-hands-on-test-host.md)).
**No system is supported yet**: Glint shows no theme on any desktop.

Last read: 2026-12-23, Glint `b2a3d9c`; the macOS providers 2026-12-24, `7c42429`.

## How to read it

| Word | Meaning |
|---|---|
| **seen** | A person saw it on that computer |
| **hosted** | A test did it on a rented machine: a real system, but no person, no monitor, and hardware missing |
| **simulated** | A test did it with a stand-in for the service or desktop |
| **refused** | Glint looked and said that the machine has none, which is right for it |
| **not run** | Nobody tried. This is not a pass |

No cell says "supported". The word is for a system where a person has checked
everything a user needs, and there is none.

## Tested environments

| | Environment | Hardware | Glint | Evidence |
|---|---|---|---|---|
| **W1** | Windows 11 Home 10.0.26300, signed-in desktop | Laptop, one monitor 1920x1080 at 125 % | `6b924e8` and later spikes; no product build since | [app bar](research/spikes/windows-appbar.md), [system providers](research/spikes/windows-system-providers.md) |
| **W2** | Windows Server 2025 10.0.26100, image `windows-2025-vs2026` 20261213.340.1, signed-in desktop | Virtual machine, one virtual display, no sound, no battery | `b2a3d9c` | [run 51432898606][run], job "Rust workspace (windows-latest)" |
| **L1** | Ubuntu 26.04.1, image `ubuntu-26.04` 20261214.36.1, no desktop session | Virtual machine, no display, no sound | `b2a3d9c` | [run 51432898606][run], job "Rust workspace (ubuntu-latest)" |
| **M1** | macOS 26.7.3, image `macos-26-arm64` 20261215.0569.1 | Apple Silicon, virtual machine, one virtual display, no battery | `b2a3d9c`; volume, battery and wallpaper `7c42429` | [run 51432898606][run], job "Rust workspace (macos-latest)"; [run 51502083238][run-macos], job "Rust workspace (macos-latest, compile-only platform)" |

A row is one exact environment. For another build of the system, another desktop
or a real Windows 11 in place of the server, add a row and leave the old one.

## What was tried there

| | W1 | W2 | L1 | M1 |
|---|---|---|---|---|
| Install, use, mix and remove themes; safe mode; recovery | not run | hosted | hosted | hosted |
| Core, command line and local connection between them | not run | hosted | hosted | hosted |
| Manager window | not run | hosted, WebView2 | none is built | none is built |
| A theme's page kept inside its package | seen as a spike | hosted, WebView2 | not run in this job | not run in this job |
| Space at a screen edge (app bar, layer-shell) | seen as a spike | [hosted as a spike](research/spikes/windows-appbar.md#hosted-runner-follow-up-2026-12-22) | [hosted as a spike](research/spikes/linux-layer-shell.md) | [hosted as a spike](research/spikes/macos-overlay.md) |
| A theme on the desktop | not built | not built | not built | not built |
| Volume | seen as a spike | refused: no output | hosted, PulseAudio with a null output | hosted, the output of the virtual Mac |
| Battery | seen as a spike | refused: none | simulated | refused: none |
| Network state | seen as a spike | hosted | simulated | not built |
| Wallpaper, set and brought back | not run | hosted, one display | simulated | hosted, one display |
| GTK preferences | - | - | hosted, `gsettings` with a private file | - |
| Plasma preferences | - | - | simulated | - |
| Workspaces | no public interface | no public interface | simulated: Hyprland, Sway, Niri | no public interface |
| Shortcuts that work in every program | not run | hosted | not built | not built |
| Passwords for private Git servers | not run | hosted | simulated | hosted |

"Seen as a spike" is code that was written to learn something and is not part of
Glint.

## Pending

Everything here is **not run**. The [test matrix](quality/test-matrix.md) says which
version to install, and which ticket waits for it.

| Environment | What is missing |
|---|---|
| Windows 11, product build | A person who goes through the hardware matrix (WIN-009) |
| Windows 11 with two monitors of different scale | The second monitor |
| Arch with Hyprland, KDE Plasma, GNOME, Sway, Niri or Xfce | Linux hardware (LNX-006). *Experimental* until then |
| macOS on Intel and Apple Silicon hardware | A Mac (MAC-006). *Experimental* until then |

## Ferox

[Ferox](https://github.com/Astraive/Ferox) is a Linux distribution by the same
owner. Glint is optional there ([ADR 0015](adr/0015-ferox-desktop-bundle-boundary.md)).

| | |
|---|---|
| Image | `ferox-0.1.0-alpha.1-x86_64.iso`, SHA-256 `12979686d291437e925a5700ec3461b98f145de2b4b5d2768f4a9f53a03bb2c6`, Ferox `92936a7` |
| Machine | Virtual: QEMU 8.2.2 with KVM, x86_64, 2 CPUs, 2 GiB, no network card, serial console; `pc-i440fx-8.2` for BIOS, `pc-q35-8.2` for UEFI |
| Session, compositor, renderer | None. The image has no desktop and no graphics session |
| Glint build | None in the image |
| Tested (virtual machine only) | It starts and logs in without Glint, and `ferox-status` says that Glint is not there: [BIOS](https://github.com/Astraive/Ferox/blob/82d6bd2/tests/boot/observed/integration-bios-receipts.json) and [UEFI](https://github.com/Astraive/Ferox/blob/82d6bd2/tests/boot/observed/integration-uefi-receipts.json) receipts |
| Glint on Ferox | **not run**: installing it, any surface, any reading, removing it |
| Physical computer | **not run** |

This row says nothing about Arch or another distribution, and the rows above say
nothing about Ferox. Ferox decides what its image contains, how packages get there
and which version it takes. Glint decides what Glint does on the system it finds,
and answers for nothing in the image. Whoever wants Glint on Ferox today builds it
from source, on their own.

## Changing this page

Add evidence first, then the word. A hosted run changes "not run" to "hosted" and
nothing more. "Seen" needs a person, the date and the exact environment, recorded as
the [test matrix](quality/test-matrix.md#recording-environment-evidence-for-spikes)
describes.

[run]: https://github.com/Astraive/Glint/actions/runs/51432898606
[run-macos]: https://github.com/Astraive/Glint/actions/runs/51502083238
[DOC-003]: https://github.com/Astraive/Glint/issues/247
