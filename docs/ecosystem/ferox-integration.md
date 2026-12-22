# Glint in the Ferox Ecosystem

> Ecosystem design note. Platform targets describe the vision, not current shipped coverage. See the [Glint repository README](../../README.md) for implemented features and support.

**Status:** Independent cross-platform project; default desktop customization platform in Ferox.

## Product vision

A Rust-powered programmable desktop, widget, animation and theming platform. Glint is not Ferox-exclusive and is not required to replace a host desktop environment or compositor.

## Platform targets

| Platform | Integration direction |
| --- | --- |
| Ferox | Default Glint integration, optional in headless deployments |
| Other Linux distributions (Arch, Kali, Fedora, Debian, Ubuntu and others) | Native packaging and capability-based adapters |
| Windows | Native adapter with supported shell and overlay APIs |
| macOS | Native adapter respecting platform permissions |
| Wayland / X11 | Protocol integration plus compositor-specific capabilities |
| GNOME / Mutter, KDE / KWin, Hyprland, Sway, Niri, COSMIC, XFCE, Cinnamon, i3 and others | Desktop/compositor-specific adapters where feasible |

## Core architecture

Shared Rust core; theme runtime; programmable widget and animation engines; configuration and theme SDK; OS-specific adapters; capability detection and graceful fallback. Expose differences between Windows, macOS, Wayland and X11 instead of promising identical native shell modification everywhere.

## Theme distribution

`glint-library` is the official public theme registry, not a required place for community themes. A unified installer accepts official registry entries, third-party Git repositories and local `.glint` packages. Theme authors remain free to distribute independently. Themes require permission declarations and safe handling of untrusted code.

## Project boundary

Glint owns the desktop customization experience, not Ferox system management or Scud package lifecycle. Ferox may bundle a curated default Glint configuration; alternative desktops remain supported. Each project has independent releases and repositories.

See [ADR 0015](../adr/0015-ferox-desktop-bundle-boundary.md) for the accepted
optional bundle pinning, compatibility and fallback rules. The decision does
not select a released artifact, establish native support or activate Glint.
