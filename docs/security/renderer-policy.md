# Theme renderer policy

What code inside a theme's page may load, who enforces it, and where an engine
cannot (RND-001, RND-002). The rules live in
[`glint-renderer`](../../crates/glint-renderer/src/lib.rs), which knows no webview. A
native adapter asks it about every request and does what it says. No product
host exists yet (WIN-004, LNX-003, MAC-002); today the policy runs in tests and
in the host spikes. This page covers threats B4.3 and B4.4 of the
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
| Remote script, image, `fetch`, WebSocket | CSP, then the host answers 403 | CSP, then content rules | CSP, then content rules |
| Form, frame | CSP, then the navigation event | CSP, then the navigation event | CSP, then the navigation event |
| Navigation to `https:`, `mailto:`, another package | navigation event | navigation event | navigation event |
| Navigation to `data:` | the engine itself | navigation event | navigation event |
| Navigation to `file:` | the engine itself | the engine itself | the engine itself |
| `window.open` | new-window event | the engine itself | the engine itself |
| Refusal logged | all of the above | all but `file:` and `window.open` | all but `file:` and `window.open` |

WebView2 reports what it refuses by itself only through the DevTools protocol
(`Log.entryAdded`), which works with DevTools switched off.

## Gaps for RND-008

Every attempt above was stopped on every engine, so no permission was loosened.
These differences are what RND-008 has to weigh:

1. **`eval` and inline scripts have one layer.** Only the CSP stops them. If an
   engine bug ignores the header, nothing else does.
2. **Neither WebKit lets the host answer every request.** Their second layer is a
   content rule list, enforced by the engine it is meant to back up.
3. **Both WebKits refuse `file:` and `window.open` silently.** Nothing leaks, but
   an attempt cannot be shown to the user or counted against a theme.
4. **WebKitGTK does not say whether a navigation is for a frame.** The host would
   allow the theme's own page in a frame; the CSP refuses it.
5. **CSP reports come from the page.** The host script runs before theme code, but
   a theme can post fake reports. They are diagnostics and decide nothing.
6. **WebKitGTK's sandbox depends on the distribution** (bubblewrap and user
   namespaces). It worked on the hosted Ubuntu as configured.

Outside the CSP altogether, and owned by RND-009: WebRTC, DNS prefetch and
preconnect, and links the user clicks. A clicked external link is refused today
like any other navigation.

## For host authors

1. Register `glint` as a secure scheme with a host, before the first webview.
2. Answer its requests with `RendererPolicy::respond`, and send **all** headers it
   returns. WebKitGTK ignores style sheets without an explicit `Content-Type`.
3. Ask `RendererPolicy::check` in every navigation, frame and new-window event,
   and cancel on an error. On WebView2, answer every other request too.
4. On both WebKits, add a content rule list that blocks all but `glint://`.
5. Inject `VIOLATION_REPORTER` at document start and pass the page's messages to
   `observe_message` first.
6. Deny every engine permission request.

```bash
cargo test -p glint-renderer
cargo test -p glint-windows --test webview_policy   # Windows, needs WebView2
```
