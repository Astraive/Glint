# ADR 0017: Renderer and host backends per operating system

- **Status:** Proposed
- **Date:** 2026-12-22
- **Ticket:** SPK-012
- **Supersedes:** none
- **Superseded by:** none
- **Plan label affected:** RECOMMENDED (webview renderers in native hosts), RESEARCH REQUIRED (Linux layer-shell with WebKitGTK)
- **Plan sections affected:** [renderer architecture](../plan/02-architecture/renderer-and-state.md#renderer-architecture), [Windows surface host](../plan/03-platforms/windows-architecture.md#surface-host-behavior), [Linux surface hosting](../plan/03-platforms/linux-architecture.md#layer-shell--native-surface-hosting), [macOS surface behavior](../plan/03-platforms/macos-architecture.md#surface-behavior)

## Context

The plan recommends compiled web surfaces inside native windows and asks for
spikes before any native host is built. They exist now:

| Report | What it shows | Kind of evidence |
|---|---|---|
| [Windows appbar + WebView2](../research/spikes/windows-appbar.md) (SPK-001) | Appbar, two webviews, policy, clean and forced exit | Hands-on Windows 11 machine for what a process can observe; [hosted](../research/spikes/windows-appbar.md#hosted-runner-follow-up-2026-12-22) for Explorer restart, a fullscreen window and `kill`; **nobody has looked at the screen** (SPK-002) |
| [WebView2 baseline](../research/spikes/webview2-baseline.md) (SPK-008) | Fonts, layout, 49 CSS probes, frame timing, accessibility, memory | Hands-on Windows 11 machine |
| [Package security](../research/spikes/package-security.md) (SPK-007) | Hostile packages are refused before anything is written | Tests on every OS |
| [Linux layer-shell + WebKitGTK](../research/spikes/linux-layer-shell.md) (SPK-003) | Panel, reservation, policy, recovery; **content lost on a scale change** | Hosted headless Sway only |
| [macOS window + WKWebView](../research/spikes/macos-overlay.md) (SPK-005) | Overlay, levels, policy, recovery, wallpaper | Hosted virtual Mac only |

Hosted machines are not hands-on evidence ([ADR 0002](0002-windows-11-only-hands-on-test-host.md)),
so the Linux and macOS hardware rows stay pending whatever the runs above show.

## Decision

Theme surfaces are web pages in the engine each system already has. A native
adapter owns the window, the engine and every request it makes; the rules about
what a page may do are portable code.

| Platform | Window | Renderer | Bindings | Standing |
|---|---|---|---|---|
| Windows 11 | Win32 window owned by `glint-windows`; appbar for panels | WebView2 (Evergreen) | `windows` + `webview2-com`, same `windows` minor | **Chosen from measured results.** Visual confirmation by SPK-002 is open |
| Linux, compositor with `wlr-layer-shell` | GTK 4 layer surface | WebKitGTK 6.0 | `gtk4`, `gtk4-layer-shell`, `webkit6` | **Provisional until SPK-004** |
| Linux without it (GNOME, X11) | Ordinary GTK 4 window, with the reason shown | WebKitGTK 6.0 | as above | **Provisional until SPK-004**; never run |
| macOS | Borderless AppKit window; an overlay, never a reserved edge | WKWebView | `objc2` family | **Provisional until SPK-006** |

Three rules hold for every engine, because all three showed the same behaviour:

1. Each package has its own origin on a custom scheme, answered by the host from
   verified files. The CSP is a response header.
2. The host decides every navigation and new window. On WebView2 it also
   answers every request that `WebResourceRequested` covers; on both WebKits,
   content rules in the engine take that place. That event does not cover
   WebSocket, so on WebView2 only the CSP stops one
   ([measured](../security/renderer-policy.md#what-each-engine-enforces)).
3. The host expects the renderer process to die, notices, and loads again.

### Fallbacks

| Trigger | Then |
|---|---|
| SPK-004 finds that a panel cannot survive a scale change, crashes the compositor, or cannot keep focus and input right | Linux moves to a **GTK 4 native renderer** or **Qt/QML**. The choice needs its own spike and ADR, because either changes what a theme can contain |
| A distribution has no WebKitGTK 6.0 or its sandbox cannot start | Report surfaces as unavailable there; never turn the sandbox off |
| SPK-006 finds that WKWebView overlays break in Spaces or fullscreen | Limit macOS to ordinary windows and status items |
| SPK-002 finds the Windows panel unusable on screen | Fix or replace the appbar; the renderer choice stays, since SPK-008 measured it separately |
| RND-008 finds that an engine cannot isolate theme code | Theme code moves to a sandboxed subprocess on that engine |

### What can start now, and what cannot

"Proposed" is not binding, and implementation must not depend on this ADR until
it is accepted. The owner's Windows run (SPK-002) is formally due first.

- **Can start:** work that stays valid under every row and fallback above. The
  asset origin (RND-001) and the policy (RND-002) are portable code about
  packages and URLs. Windows discovery (WIN-001) asks the system what it has and
  opens no window.
- **Waits for acceptance:** every native surface host (WIN-003, WIN-004,
  LNX-003, MAC-002). None merges on a proposed decision.

### What the hands-on runs could still change

SPK-002 can change the Windows appbar details (DPI, focus, z-order,
multi-monitor), not the engine. SPK-004 can overturn the Linux row: the scale
defect alone is enough if it shows on real hardware. SPK-006 can narrow the
macOS row to fewer surface kinds. None of them touches the three common rules
unless an engine behaves differently on hardware than it did here.

## Consequences

- One theme format and one policy for three engines, at the cost of two engine
  families to test. SPK-009 still has to compare the rendering.
- Glint depends on engines it does not ship. RND-010 sets the minimum versions.
- Linux packages depend on the distribution's GTK 4, gtk4-layer-shell and
  WebKitGTK (LGPL, linked dynamically).
- Each webview costs memory: about 175 MiB private for two on Windows; the
  hosted Linux panel took about 350 MiB. RND-005 groups surfaces for that reason.
- On acceptance: set the status, update the register and the
  [test matrix](../quality/test-matrix.md).

## Alternatives considered

- **`wry` on every system.** One API, but on Linux version 0.58 is bound to GTK 3
  and its WebKitGTK, so it cannot sit on a GTK 4 layer surface. On Windows the host must
  own the window procedure and needs `WebResourceRequested`,
  `NewWindowRequested` and `PermissionRequested` directly. It stays in the
  manager through Tauri ([ADR 0011](0011-manager-ui-stack-tauri-react-ui-sdk.md)).
- **Bundled Chromium (CEF, Electron).** One engine, but a large download, more
  memory, and Glint would have to ship every security update itself.
- **Native toolkits per system.** Best integration, no portable theme format.
- **Waiting for all hardware runs.** They need machines that do not exist in the
  project today; the portable work does not depend on their outcome.

## Migration notes

None: no public contract changes.
