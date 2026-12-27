# Webview runtimes: oldest version and updates

Glint shows themes in the webview engine of the system. This page says which
version may run a theme from somebody else, why, and who updates it (RND-010). It
covers threat B4.7 of the [threat model](threat-model.md#b4-renderer-and-sdk-bridge).

## The oldest version

| Engine | At least | Features | Security |
|---|---|---|---|
| WebView2 Evergreen (Windows) | 157.0.0 | The [browser baseline](../spec/browser-baseline.md) was first measured on 157 ([spike](../research/spikes/webview2-baseline.md)); nobody knows what an older one lacks | CVE-2026-119263, memory corruption that can leave the renderer's sandbox, is fixed in Chromium 156.0.8078.79 |
| WebKitGTK 6.0 (Linux) | 2.54.3 | The [spike](../research/spikes/linux-layer-shell.md) ran the default theme on 2.52.6 | CVE-2026-135055, used as a part of a sandbox escape, affects everything before 2.54.3 ([WSA-2026-0008](https://openwall.com/lists/oss-security/2026/12/18/3)) |
| WKWebView (macOS) | **not decided** | The [spike](../research/spikes/macos-overlay.md) ran the default theme on macOS 26.7.3 | Apple's notes for Safari 27.3 do not mention CVE-2026-135055, so it is not known which macOS has the fix |

The numbers are in [`runtime.rs`](../../crates/glint-renderer/src/runtime.rs).
MAC-002 has to add macOS before a host there may show a theme from somebody else.

An older engine gets no code of installed themes:

- At its start the core reads the version. Below the floor it shows the bundled
  default theme, which is part of Glint, and warns with
  `GLINT_CORE_WARN_THEME_FALLBACK`, the reason `engine-too-old` and how to update.
  The user's choice is kept and counts again with a new engine.
- `glint theme use` for another theme is refused with
  `GLINT_DAEMON_THEME_INCOMPATIBLE` and the same text.
- `glint doctor` prints the engine, its version, the floor and a `renderer` check.
  A saved report has them too, and so should every statement about what a theme
  runs on: the engine's version is part of the evidence.

Only the Windows host asks today, because it is the only host. The Linux floor is in
the code for LNX-003 to use, and `glint doctor` reports no engine there yet.

## Updates

- **WebView2**: always Evergreen, which Microsoft updates by itself. Glint does not
  bundle a fixed version. Whoever wants to change that has to name a person who
  ships an engine update within days of each Chromium release, in an ADR.
- **WebKitGTK and WKWebView**: the distribution and macOS update them. Glint
  bundles neither.
- **Raising the floor**: a sandbox escape that is known to be used, or whose fix
  names the version, raises it in the next release of Glint, once the fixed
  version has reached the stable channel of that engine. The change goes into
  `runtime.rs` and the table above, with the advisory.
- **Packages** have to state the dependency. The Windows installer (REL-003) needs
  the Evergreen runtime and offers Microsoft's bootstrapper when it is missing. The
  Arch package (REL-004) depends on `webkitgtk-6.0>=2.54.3`. The macOS app (REL-005)
  names its oldest macOS version once it is decided.
