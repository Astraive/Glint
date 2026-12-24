# Spike: Linux layer-shell + WebKitGTK panel (SPK-003)

Status: **code spike complete; runtime on real hardware pending (SPK-004)**.
Result: **compiles and runs in hosted CI; no hardware result**. Every row of the
hardware checklist below is pending. The spike ran in a headless Sway on a
hosted virtual machine. [ADR 0002](../../adr/0002-windows-11-only-hands-on-test-host.md)
does not accept that as evidence of Linux support, and this page claims none.

This prepares [Spike 1: Linux native surface hosting](../../plan/08-research/feasibility-spikes.md#spike-1-linux-native-surface-hosting-highest-priority).
The spike is throwaway: it lives in
[`spikes/linux-layer-shell`](../../../spikes/linux-layer-shell/src/host.rs), is never
shipped and is never imported by product code.

## Environment

| Item | Value |
|---|---|
| Machine | GitHub-hosted `ubuntu-latest`, image `ubuntu-26.04` 20261214.36.1; virtual machine, no GPU, no screen, no person |
| OS | Ubuntu 26.04.1 LTS, kernel 7.0.0-1024-azure |
| Compositor | Sway 1.11, `WLR_BACKENDS=headless`, `WLR_RENDERER=pixman`; one output 1920x1080, a second 1280x720 for one test |
| GTK / layer-shell / WebKitGTK | 4.22.4 / gtk4-layer-shell 1.3.0 (protocol version 4) / 2.52.6 |
| Rust | 1.95.0 (pinned); `gtk4` 0.11.5, `gtk4-layer-shell` 0.9.0, `webkit6` 0.6.1 |
| Runs | [51202399168](https://github.com/Astraive/Glint/actions/runs/51202399168) and earlier runs of the "Native host spikes" workflow on 2026-12-22 |

## What it does

- A GTK 4 window becomes a layer surface: layer `top`, anchored to the top,
  left and right edges, 44 px high, automatic exclusive zone, keyboard mode
  `none`.
- WebKitGTK shows the **unmodified SPK-001 page** (`panel.html`, `panel.js`,
  `spike.css`). A host script gives the page the `window.chrome.webview` object
  it expects and replaces its note with a workspace list.
- The clock is the page's own. The workspace list is the compositor's: the
  spike asks Sway or Hyprland through the `glint-linux` decoders, which met a
  live compositor here for the first time.
- Assets come from memory on `glint-spike://panel/` with the SPK-001 policy as a
  response header. Navigations are decided in `decide-policy`, permissions are
  denied, and the engine's content rules form a second layer.
- `--smoke` probes the policy and reports; [`smoke.sh`](../../../spikes/linux-layer-shell/smoke.sh)
  runs it in a headless Sway and checks the result from the compositor's side.

## How to run

```bash
# Arch: gtk4 gtk4-layer-shell webkitgtk-6.0; Ubuntu: libgtk-4-dev libgtk4-layer-shell-dev libwebkitgtk-6.0-dev
cargo run -p spike-linux-layer-shell --features gtk
cargo run -p spike-linux-layer-shell --features gtk -- --smoke
```

The host is behind the `gtk` feature, so a plain workspace build on Linux needs
none of these packages. The workflow builds, lints and tests it with the
feature on. Exit codes: 0 success, 1 failure, 2 bad arguments or built without
the host, 3 no layer-shell in this session.

## Evidence (hosted)

![The panel as Sway composed it: brand, workspaces 1 and 2, clock and quit button](native-hosts/linux-panel.png)

| Observation | Value |
|---|---|
| Panel surface | 1920x44, exclusive zone 44, on the requested output |
| Usable area reported by Sway | `0,0 1920x1080` -> `0,44 1920x1036` while shown; back after a normal exit and after `kill -9` |
| Focus | The focused window kept focus when the panel appeared |
| Fullscreen window | Covers the panel (layer `top` is below fullscreen) |
| Second output | Panel and reservation on it alone; after the output is removed the process keeps running without a surface |
| Scale 1.25 | Reservation right (`0,44 1536x820`); a panel *started* at 1.25 is drawn; a *running* panel loses its content, see below |
| First load | 0.3 to 0.6 s warm, 0.9 to 9.1 s for the first start on a fresh machine |
| Host process at rest | 3 to 27 clock ticks in 10 s, so at most 2.7 % of one core, the 1 s workspace poll included |
| `requestAnimationFrame` | 62 per second |
| Memory (proportional) | host 131 MiB, web process 188 MiB, network process 35 MiB |
| Web process killed | Host survives, is told, and shows the page again after 0.4 s |
| WebKitGTK sandbox | Runs (`bwrap` and `xdg-dbus-proxy` are children); needed no change to Ubuntu's user namespace restriction |

### Policy in WebKitGTK

| Attempt | CSP header alone | No policy | Content rules alone |
|---|---|---|---|
| Inline script, `eval` | blocked, reported | runs | runs |
| Remote script, `fetch` | blocked, reported | loads | blocked |
| Remote image, WebSocket | blocked, reported | fails for another reason | blocked |
| Remote frame, form submission | blocked, reported | host refuses the navigation | host refuses the navigation |
| `location` to https, `data:`, `mailto:`; link with `target=_blank` | n/a | n/a | host refuses, page stays |
| `location` or frame to `file:`, `window.open` | n/a | n/a | engine refuses without asking the host, page stays |

### A theme package through the product's policy

With `--theme themes/default` the spike shows Glint's bundled default theme
instead of its own page. The package goes through the strict reader, and
`glint-renderer` serves it at its own `glint://` origin (RND-001, RND-002). The
probes give the same results, and the refusals are in the policy's log. The macOS
spike does the same.

![Glint's default theme as a layer-shell panel](native-hosts/linux-default-theme.png)

## Findings

1. **The combination works.** GTK 4, layer-shell and WebKitGTK share one main
   loop on one thread, with safe Rust bindings for all three.
2. **A running panel loses its content when the output's scale changes.** Only
   the background colour is left, for good, and going back to the old scale does
   not help. It happened in every run. Reloading the page, a new web process,
   reattaching the web view, hiding and showing the window, Cairo as GTK's
   renderer and WebKit without DMA-BUF all failed; only a new host process drew
   again. Whether this is WebKitGTK, GTK or this software-rendered session is
   unknown. **SPK-004 must try it first**: a panel that dies on a scale change
   is a fail.

   *Follow-up, 2026-12-24 (LNX-003):* the page is alive, but zoomed without end:
   its `devicePixelRatio` is infinite. When the displays change, WebKitGTK sets
   the page zoom from `gtk-xft-dpi` or, without that setting, from the size of the
   display in millimetres, which is 0 on a virtual output. The product host sets
   `gtk-xft-dpi` to 96 when the desktop names none, and its pages stay drawn at 1.25,
   2 and back to 1 on the same runner. SPK-004 still has to look at it.
3. **`nosniff` needs a real `Content-Type` header.** With only
   `set_content_type`, WebKitGTK refused the style sheet and said nothing. A
   screenshot showed it; the first self-check did not, and now it does.
4. **Refusals are not all visible.** WebKitGTK drops `file:` navigations and
   script-opened windows by itself. Nothing leaks, but the host cannot log them.
5. **There is no way to intercept every request** as WebView2 has. The CSP and
   the content rules must do it inside the engine.
6. **An unplugged output takes the surface with it** and tells the process
   nothing. A product host has to watch outputs and create surfaces again.

## Pending on real hardware (SPK-004)

The SPK-002 checklist, adapted. Nothing here has been seen by a person.

| Check | Hosted | Arch + Hyprland |
|---|---|---|
| Bar at the top, 44 px, windows start below it | seen in a screenshot | pending-hardware |
| Text sharp at 1.0 and 1.25; content survives a scale change | **content lost** | pending-hardware |
| Two monitors, different scales, unplug and replug | partly | pending-hardware |
| Buttons react to the pointer; no focus stolen; input falls through transparent parts | focus only | pending-hardware |
| Fullscreen video or game | terminal window only | pending-hardware |
| Frame pacing and repaint under a GPU compositor | not possible | pending-hardware |
| Memory and CPU with the vendor's driver | not possible | pending-hardware |
| Compositor restart and crash; `kill -9`; clean exit | the last two | pending-hardware |
| Rounded transparent region | not tried | pending-hardware |

Hyprland, KWin, Niri and X11 were not run at all.

## Fail path

If SPK-004 fails, two routes stay open; neither is chosen here.

- **GTK 4 native renderer.** Same window and layer-shell code. Themes would need
  a portable description instead of a page, which changes the theme contract.
- **Qt/QML renderer** (`layer-shell-qt`). Mature on Plasma, but a second UI
  toolkit, C++ bindings, and theme code in a language Glint would have to
  sandbox itself.

[ADR 0017](../../adr/0017-renderer-and-host-backends.md) lists what would trigger them.

## Recommendations

- Take `gtk4`, `gtk4-layer-shell` and `webkit6` for the Linux host, provisionally.
- Send every header explicitly, register the scheme as secure, and keep both the
  CSP and the content rules.
- The system libraries are LGPL and linked dynamically from the distribution;
  the crates are MIT. A package must depend on them and never bundle them
  without a license review.
