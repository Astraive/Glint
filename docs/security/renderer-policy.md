# Theme renderer policy

What code inside a theme's page may load, who enforces it, and where an engine
cannot (RND-001, RND-002), and how it talks to Glint (RND-003). The rules live in
[`glint-renderer`](../../crates/glint-renderer/src/lib.rs), which knows no webview. A
native adapter asks it about every request and does what it says. On Windows that
is the [surface host](../architecture/surfaces.md#the-windows-host-win-003-win-004-win-005-win-008)
(WIN-004), on Linux the [GTK host](../architecture/surfaces.md#the-linux-host-lnx-003-lnx-009-lnx-010)
(LNX-003), and on macOS the [AppKit host](../architecture/surfaces.md#the-macos-host-mac-002) (MAC-002). This page covers threats B4.3 and B4.4 of the
[threat model](threat-model.md#b4-renderer-and-sdk-bridge).

## The asset origin

Each installed release has its own origin, `glint://p<first 32 hex digits of its
SHA-256>/`. `AssetOrigin::open` hashes the stored archive again and lists its
files. A request is answered from that list only:

| Request | Answer |
|---|---|
| `GET` or `HEAD` for a file of this package, by exact name | 200 with a fixed content type |
| Any other path: `..`, `%2e%2e`, a backslash, a NUL, a device name, a directory, a wrong case, a file that is on disk but not in the package | 404 |
| Another package, another scheme, a look-alike host | 403 |
| Another method | 405 |
| A listed file whose bytes changed on disk | 500, and none of the bytes |

A URL never becomes a file system path: the path that is opened is the list's
own spelling. Every answer, errors included, carries the policy below,
`nosniff`, `no-referrer`, `same-origin` resource policy and `no-store`. Range
requests are not answered in parts.

Because the origin follows the digest, two versions of a theme do not share web
storage. Persistent theme data belongs in the SDK, and RND-011 separates the
profiles on disk.

## The rules

| Attempt | Rule |
|---|---|
| Script, style, font, media | own origin only; no inline script, no `eval`, no worker |
| Image | own origin or `data:` |
| `fetch`, WebSocket, beacon, form | never |
| Frame, new window | never, own pages included |
| Download | never: neither a file the page made nor one of its package |
| `print()`, `alert()` and the like | never; the sandbox in the CSP leaves them out |
| Navigation | own origin only. `https:`, `file:`, `data:`, `about:`, `mailto:` and every other scheme are refused, and nothing is handed to the default browser |

Refusals go to a log with 64 distinct entries that counts repeats. An entry has
the kind, the reason and the scheme and host of the target. The rest of the URL
is dropped, because it may be what the theme tried to send.

## What each engine enforces

Measured on hosted runners, not on hardware ([ADR 0002](../adr/0002-windows-11-only-hands-on-test-host.md)):
WebView2 158 by [`webview_policy.rs`](../../crates/glint-windows/tests/webview_policy.rs),
WebKitGTK 2.52.6 and WKWebView on macOS 26.7.3 by the
[Linux](../research/spikes/linux-layer-shell.md) and [macOS](../research/spikes/macos-overlay.md)
spikes, which show the default theme through this policy.

| Attempt | WebView2 | WebKitGTK | WKWebView |
|---|---|---|---|
| Inline script, `eval` | CSP | CSP | CSP |
| Remote script, image, `fetch` | CSP, then the host answers 403 | CSP, then content rules [1] | CSP, then content rules [1] |
| Beacon | CSP, then the host answers 403 | not tried | not tried |
| WebSocket | CSP, then the engine arguments [2] | CSP, then content rules [1] | CSP, then content rules [1] |
| Form, frame | CSP, then the navigation event | CSP, then the navigation event | CSP, then the navigation event |
| Navigation to `https:`, `mailto:`, another package | navigation event | navigation event | navigation event |
| Navigation to `data:` | the engine itself | navigation event | navigation event |
| Download | CSP (`sandbox`), then the download event [3] | CSP (`sandbox`), then the host [4] | not tried |
| `print()` | CSP (`sandbox`) | CSP (`sandbox`), then the host [4] | not tried |
| Full screen, after a click | it fills the page's own window only | the host [4] | not tried |
| File dialog (`<input type=file>`), after a click | shown; the page gets only what the user picks | the host [4] | not tried |
| Navigation to `file:` | the engine itself | the engine itself | the engine itself |
| `window.open` | new-window event | the engine itself | the engine itself |
| Refusal logged | all of the above but downloads and `print()` | all but `file:` and `window.open` | all but `file:` and `window.open` |

The second layers were measured with the CSP out of the way: on WebView2 by
leaving out the header, on both WebKits by the spikes' own page without a policy.

1. Remote image and WebSocket also failed in the WebKit spikes with neither CSP
   nor content rules, for another reason. For these two the content rules are set
   but not shown to be what stops them.
2. Without the CSP and the [arguments](#ways-out-that-are-no-fetch), a WebSocket to a
   listener on the same machine connected. WebView2 raised no `WebResourceRequested`
   and no other event for it.

3. A page without the `sandbox` in a host that did not know of downloads wrote a file
   of its own choice, name and content, to the user's disk
   (`a_theme_page_saves_no_file`). The sandbox refuses in silence; the event, which
   comes only without it, is logged. A link to a file of the package saved nothing and
   raised no event even with neither of the two.
4. [`surface_host.rs`](../../crates/glint-linux/tests/surface_host.rs) clicks on a page
   that tries each of them under X11, and looks for new windows, a window of another
   size and files. Before the host refused them, only the file dialog came up in
   WebKitGTK 2.52.6. The others are refused as well, since the engine offers them and
   other versions may do more.

WebView2 reports what it refuses by itself only through the DevTools protocol
(`Log.entryAdded`), which works with DevTools switched off.

## Gaps for RND-008

Every attempt above was stopped on every engine, so no permission was loosened.
These differences are what RND-008 has to weigh:

1. **`eval` and inline scripts have one layer.** Only the CSP stops them. If an
   engine bug ignores the header, nothing else does.
2. **WebView2 never asks the host about a WebSocket, WebTransport or WebRTC.** Below
   the CSP and the host script, only the arguments it was started with stop them. A
   host that starts it without them has one layer there.
3. **Neither WebKit lets the host answer every request.** Their second layer is a
   content rule list, enforced by the engine it is meant to back up.
4. **Both WebKits refuse `file:` and `window.open` silently.** Nothing leaks, but
   an attempt cannot be shown to the user or counted against a theme.
5. **WebKitGTK does not say whether a navigation is for a frame.** The host would
   allow the theme's own page in a frame; the CSP refuses it.
6. **CSP reports come from the page.** The host script runs before theme code, but
   a theme can post fake reports. They are diagnostics and decide nothing.
7. **WebKitGTK's sandbox depends on the distribution** (bubblewrap and user
   namespaces). It worked on the hosted Ubuntu as configured.

8. **The channels below are measured on WebView2 only.** Neither WebKit has a
   switch for WebRTC, prefetch or preconnect in this policy yet, and none was tried.
9. **A preview in somebody's own browser** (`glint theme dev`) has the CSP, the
   headers and, in every HTML page, the host script, but not the engine arguments.
   A page that finds WebRTC again, in an empty frame or in an SVG document of its
   own, could use it there. Glint's own window has all of them.

## Ways out that are no `fetch`

RND-009, measured by [`exfiltration_channels.rs`](../../crates/glint-windows/tests/exfiltration_channels.rs)
in WebView2 on hosted Windows. Each channel gets a TCP and a UDP listener of its own.
With everything on, none is reached and no program starts.

| Channel | Without CSP, host script and arguments | What stops it |
|---|---|---|
| Link, link that downloads | the engine connects before the host cancels the click | navigation event, and the arguments for that connection |
| Link in a new window | nothing | new-window event |
| Link `ping` | nothing | the arguments switch it off |
| Beacon, `fetch` with `keepalive`, image, event source, preload, modulepreload | the host answers 403 | CSP, then the host |
| WebSocket, WebTransport | **connects** | CSP, then the arguments |
| `prefetch` | **connects** | CSP, then the arguments |
| `preconnect`, `prerender` | **connects** | **the arguments only** |
| `dns-prefetch` | not seen: a lookup reaches no listener | header and arguments, not measured |
| Speculation rules | nothing | CSP |
| WebRTC over UDP and TCP | **sends** | host script, then the arguments |
| `calculator:`, `ms-settings:`, `mailto:` | the host cancels it | navigation and new-window events |

With only the arguments, without the CSP and the host script, no listener was
reached either. That page found WebRTC in itself and in an empty frame.

The host adds three things to the CSP:

- `RESPONSE_HEADERS` go with every asset: no DNS prefetch, and no camera, location,
  USB and the like.
- `WEBRTC_REMOVER` runs in every document before the theme.
- `webview2_arguments` starts the engine so that it resolves no name and reaches no
  address, and WebRTC has no UDP. The preview's window makes an exception for this
  computer, where the preview is served; a theme there can still open a connection
  to a port of this computer with a preconnect, but send nothing over it.

A clicked external link goes nowhere: no browser opens, in no window. The refusal is
logged with the address's host. A program can be started in no way at all. The bridge
has no such request, and addresses such as `calculator:` are refused. When a launcher
gets one (WIN-011), it takes the ID of an application that the system listed, and
nothing else from the theme.

## The bridge

A page talks to Glint in one way only: JSON messages through `window.glintHost`
([ADR 0016](../adr/0016-scoped-theme-settings-and-context.md), RND-003).
[`Bridge`](../../crates/glint-renderer/src/bridge.rs) is the host's side:

- `Bridge::open` ties a page to one surface of one release and gives it a random
  128-bit token. Every request carries it. It lasts five minutes, is replaced
  before that, and dies with the page.
- Every request is checked again: the token, the size (64 KiB), the rate (bursts
  of 240, then 120 a second), what the manifest declares, what the user allowed for
  exactly this release and what the system offers now. A refusal says which of
  them it was.
- A page has at most 32 subscriptions, and the surfaces of a release share at most
  32 channels. When a capability or a consent goes, its subscriptions end at once.
- The page never says which theme it belongs to. Settings and channels are found
  by the package ID of the page.

`tests/bridge_security.rs` tries to get past each of these, and
[`bridge_hostile.rs`](../../crates/glint-windows/tests/bridge_hostile.rs) does so from
a page in a real WebView2: commands it was not allowed, a leaked and an old token,
a page and a language rebuilt under the bridge's script, 5,000 requests at once and
remote scripts. All are refused and counted in `Bridge::refusals`, and the system
behind the bridge stays as it was.

## For host authors

1. Register `glint` as a secure scheme with a host, before the first webview.
2. Answer its requests with `RendererPolicy::respond`, and send **all** headers it
   returns. WebKitGTK ignores style sheets without an explicit `Content-Type`.
3. Ask `RendererPolicy::check` in every navigation, frame, new-window and download event,
   and cancel on an error. On WebView2, answer every `WebResourceRequested` too,
   but do not count on it for WebSockets: never send a page without the CSP.
4. On both WebKits, add a content rule list that blocks all but `glint://`.
5. Inject `WEBRTC_REMOVER` and `VIOLATION_REPORTER` at document start and pass the page's messages to
   `observe_message` first.
6. Deny every engine permission request, and files dropped on the page. Start WebView2 with `webview2_arguments`.
7. Call `Bridge::open` for each page before it loads and inject the script that it
   returns at document start. Hand the page's messages to
   `Bridge::receive` only when the engine says that they come from the top frame
   of that page, call `Bridge::poll` at least once a second and `Bridge::close`
   when the page goes.

8. Start each document of a page with a new script: stop a navigation that the
   host did not ask for, and load an allowed one again as a new document.
9. Ask `Engine::check` about the version of the engine before the first page, and
   show the bundled default theme only when it is [too old](webview-runtimes.md).
10. Tell `RendererSupervisor` about each crash and do what it answers.

`crates/glint-windows/src/host/page.rs` does all ten for WebView2, and
`crates/glint-linux/src/host/page.rs` for WebKitGTK. `crates/glint-macos/src/host/page.rs`
does them for WKWebView, except that 9 has no version to compare yet: it always shows
the bundled theme only. Neither of these two refuses dropped files yet.

```bash
cargo test -p glint-renderer
cargo test -p glint-windows -- --test-threads=1   # on Windows; the webview tests need WebView2
```
