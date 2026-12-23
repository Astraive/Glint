# Spike: macOS window + WKWebView + wallpaper (SPK-005)

Status: **code spike complete; runtime on real hardware pending (SPK-006)**.
Result: **compiles and runs in hosted CI; no hardware result**. The spike ran in
the login session of a hosted virtual Mac.
[ADR 0002](../../adr/0002-windows-11-only-hands-on-test-host.md) does not accept
that as evidence of macOS support, and this page claims none.

This prepares [Spike 3: macOS overlay + WKWebView](../../plan/08-research/feasibility-spikes.md#spike-3-macos-overlay--wkwebview).
The spike is throwaway: it lives in
[`spikes/macos-overlay`](../../../spikes/macos-overlay/src/host.rs), is never shipped
and is never imported by product code.

## Environment

| Item | Value |
|---|---|
| Machine | GitHub-hosted `macos-latest`, Apple Silicon virtual machine, no person |
| OS | macOS 26.7.3 (25G342) with its system WebKit |
| Display | 1 virtual display, 1024x768, scale 1, no notch |
| Rust | 1.95.0 (pinned); `objc2` 0.6.5, `objc2-app-kit`, `objc2-foundation` and `objc2-web-kit` 0.3.2, `block2` 0.6.2 |
| Run | [51199224755](https://github.com/Astraive/Glint/actions/runs/51199224755), 2026-12-22 |

## What it does

- A borderless `NSWindow`, 44 pt high, sits directly below the menu bar. It
  joins all Spaces, is left out of window cycling, and is shown without
  activating the application (`Accessory` policy, no Dock icon).
- `WKWebView` shows the unmodified SPK-001 page through the same host scripts,
  assets, policy and probes as the [Linux spike](linux-layer-shell.md). The
  workspace list is a fixed sample: macOS has no public API that lists Spaces.
- `--smoke --wallpaper <image>` sets the wallpaper of the main screen, reads it
  back and restores the previous one.
- All AppKit and WebKit work happens on the main thread. `MainThreadMarker`
  makes that a compile-time rule, and the delegates are main-thread-only types.

```bash
cargo run -p spike-macos-overlay
spikes/macos-overlay/smoke.sh target/release/spike-macos-overlay /tmp/spike
```

## Evidence (hosted)

![The panel below the menu bar: brand, two sample desktops, clock and quit button](native-hosts/macos-panel.png)

| Observation | Value |
|---|---|
| Window | 1024x44 at the top of the visible frame; the application stays inactive and the window never becomes key |
| Window levels | desktop, normal, floating and status levels are accepted and visible; at the desktop level the window server reports it covered |
| Work area | Not reserved, and macOS has no API for it: maximised windows go underneath |
| First load | 0.5 to 4.7 s |
| `requestAnimationFrame` | 60 per second |
| Resident memory | host 62 MiB, web content 55 MiB, networking 28 MiB |
| Wallpaper | set, read back and restored through `NSWorkspace`, without a permission prompt |
| Web content process killed | Host survives, is told, and shows the page again after 1.7 s |
| Host killed with `kill -9` | Its web content process ends too |

The policy results are the same as in [WebKitGTK](linux-layer-shell.md#policy-in-webkitgtk),
probe by probe: the CSP header blocks and reports everything, content rules
alone stop network loads, and `file:` navigations and `window.open` are refused
by the engine without asking the host. A link with `target=_blank` reaches the
navigation delegate. The custom scheme is a secure context without registration.

## Findings

1. **AppKit and WKWebView do what a Glint overlay needs**, with bindings that
   keep the main-thread rule at compile time. The spike uses `unsafe` for the
   calls the bindings cannot check.
2. **No reserved edge.** A macOS panel is an overlay. A theme must not count on
   `host.appbar` behaviour there.
3. **WebKit's processes are not children of the host.** They belong to
   `launchd`, so supervision must use the delegate callback, not process IDs.
4. **The wallpaper read-back is a path.** Dynamic and per-Space wallpapers may
   not survive a restore from it; that needs a real Mac (MAC-003).

## Pending on real hardware (SPK-006)

| Check | Hosted | Mac hardware |
|---|---|---|
| Panel below the menu bar, text sharp on a Retina display | screenshot at scale 1 | pending-hardware |
| Layering against the Dock, desktop icons, Stage Manager and Mission Control | levels accepted only | pending-hardware |
| Spaces and fullscreen applications | not tried | pending-hardware |
| Focus with the pointer and keyboard | no focus taken on show | pending-hardware |
| External monitors, mixed scale, notch safe area | not possible | pending-hardware |
| Status items (MAC-004 has the code) | not tried | pending-hardware |
| Sandbox, signing and notarization | unsigned binary only | pending-hardware |
| Dynamic wallpaper restore | plain file only | pending-hardware |
| Intel | not run | pending-hardware |

**Not available on macOS, whatever the hardware:** reserving screen space,
replacing the menu bar, Dock, Notification Center or login screen, and listing
Spaces through public API.

## Recommendations

- Take `objc2` with AppKit and WKWebView for the macOS host, provisionally.
- Keep the CSP and the content rules, as on Linux.
- Decide signing and the minimum version in MAC-007, after SPK-006.
