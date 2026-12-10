# Technical reference verification log

**Checked 2026-12-10 (UTC).** This log rechecks the sources used in the
[frozen research baseline](../plan/08-research/official-references.md) and its related
[platform matrix](../plan/03-platforms/compatibility-matrix.md),
[Windows](../plan/03-platforms/windows-architecture.md),
[Linux](../plan/03-platforms/linux-architecture.md),
[macOS](../plan/03-platforms/macos-architecture.md) and
[prior-art notes](../plan/08-research/prior-art-and-differentiation.md) for
[DOC-007](https://github.com/Astraive/Glint/issues/16). The numbered entries retain
the 19 distinct original URLs, including redirected or script-rendered pages.
Supplemental links point to primary sources used to clarify a version or limitation.

**Evidence boundary:** Documentation or another project's implementation shows that an
integration can be investigated. It does not show that Glint implements it, that it
works on a particular host, or that a platform or release is supported. No Glint or
native-hardware test was performed for this log. A moving page is not a version pin;
when no version or change history is stated, the entry records only what the page
documented at this check.

## Runtime and framework

| # | Original source | Checked (UTC) | Version and verified behavior | Drift or limit |
| --- | --- | --- | --- | --- |
| 1 | [Tauri WebView versions](https://tauri.app/reference/webview-versions/) | 2026-12-10 | The Tauri reference distinguishes Windows WebView2, macOS WKWebView and Linux WebKitGTK. Windows can follow WebView2 runtime updates; the OS or distribution affects WebKit availability. | This is a moving framework reference, not a tested engine matrix. The upstream Windows availability notes do not set Glint's minimum Windows version. |
| 2 | [Tauri capabilities](https://v2.tauri.app/security/capabilities/) | 2026-12-10 | Tauri v2 scopes frontend permissions to configured windows or webviews. If a window belongs to more than one capability, the documentation says those permissions combine. | Framework permissions do not implement or verify Glint's separate per-theme permission policy. |
| 3 | [Wry crate docs](https://docs.rs/wry/latest/wry/) | 2026-12-10 | The moving URL resolved to Wry 0.58.2. The documentation distinguishes Linux X11 through a raw window handle from the GTK route for X11 and Wayland. | Glint's [lockfile](../../Cargo.lock) has Wry 0.57.3 and Tauri 2.12.7. The [Wry 0.58.0 release notes](https://v2.tauri.app/release/wry/v0.58.0/) record changes to GTK, GDK X11 and WebKitGTK bindings; this is not evidence those bindings or behaviors are present at Glint's pin. |
| 4 | [Wry WebViewBuilder](https://docs.rs/wry/latest/wry/struct.WebViewBuilder.html) | 2026-12-10 | The builder docs also resolved to 0.58.2. Linux child windows built with `build_as_child` are X11-only; the GTK route is documented separately. | Use the [0.57.3 release notes](https://tauri.app/release/wry/v0.57.3/) to distinguish the pin and verify the API at the pinned revision and target host before selecting an embedding path. Do not equate X11 child-window behavior with Wayland behavior. |

## Windows

| # | Original source | Checked (UTC) | Version and verified behavior | Drift or limit |
| --- | --- | --- | --- | --- |
| 5 | [Application Desktop Toolbars](https://learn.microsoft.com/en-us/windows/win32/shell/application-desktop-toolbars) | 2026-12-10 | The Win32 guide documents app-owned edge bars, desktop work-area reservation, and release of that space on deregistration. | The guide describes coexistence with the taskbar, not replacement or permission to modify Explorer's taskbar. It does not establish Glint's multi-monitor or recovery behavior. |
| 6 | [SHAppBarMessage](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shappbarmessage) | 2026-12-10 | Microsoft documents message-dependent registration, position, state and removal operations. The API reference lists Windows XP for desktop apps as its minimum client. | The function's historical minimum is not a Glint support floor, a tested OS range or a guarantee about present Explorer behavior. |
| 7 | [IDesktopWallpaper](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nn-shobjidl_core-idesktopwallpaper) | 2026-12-10 | Microsoft documents the desktop COM interface from Windows 8, with monitor enumeration, wallpaper get/set, positioning and slideshow operations. | Desktop API availability does not establish write access under Glint's runtime context or correct behavior on all monitor configurations. |

## Linux, Wayland and desktop environments

| # | Original source | Checked (UTC) | Version and verified behavior | Drift or limit |
| --- | --- | --- | --- | --- |
| 8 | [Hyprland IPC](https://wiki.hypr.land/ipc/) | 2026-12-10 | The wiki's moving **Latest git** view describes a synchronous command socket and a separate live event socket. It warns against leaving synchronous command connections open. | No installed Hyprland version or integration was verified; use the documentation for the actual compositor version when implementing. |
| 9 | [wlr layer-shell protocol](https://wayland.app/protocols/wlr-layer-shell-unstable-v1) | 2026-12-10 | The rendered protocol and [Sway's copy of the XML](https://github.com/swaywm/sway/blob/master/protocols/wlr-layer-shell-unstable-v1.xml) describe layers, anchoring, exclusive zones and input behavior. The interface is version 5 there, including `set_exclusive_edge` since version 5. | `unstable-v1` is part of the protocol name, not the interface version negotiated with a compositor. Verify the offered version and behavior on the target compositor. |
| 10 | [KDE Plasma development](https://develop.kde.org/docs/plasma/) | 2026-12-10 | The developer index covers Plasma styles, plugins and Global Themes, including separate Plasma 5 and 6 porting guidance. A Global Theme combines Plasma-native components. | Component and packaging details are version-dependent. They do not imply interchangeability with a Glint package. |
| 11 | [KDE Global Theme handbook](https://docs.kde.org/stable_kf6/en/plasma-workspace/kcontrol/lookandfeel/) | 2026-12-10 | The handbook describes applying a group of appearance components. Despite the `stable_kf6` path, this page identifies its revision as Plasma 5.27 (2023-01-26). | Do not treat this particular handbook page as proof of Plasma 6 behavior. Pair it with the developer docs when choosing a target. |
| 12 | [GNOME Shell Extensions](https://extensions.gnome.org/about/) | 2026-12-10 | GNOME's About page describes Shell extensions and their scope, not a versioned extension API. The [Shell 45 porting guide](https://gjs.guide/extensions/upgrading/gnome-shell-45.html) documents its move to ECMAScript modules. | Shell-version compatibility is material. Neither source establishes a Glint extension, native integration or package interoperability. |
| 13 | [Quickshell](https://quickshell.org/about/) | 2026-12-10 | The project describes a QtQuick/QML toolkit for shell components such as bars and widgets. The About page does not pin a release. | Prior art only. Its UI capabilities do not establish a portable Glint surface contract or equivalent system integrations. |
| 14 | [Caelestia Shell](https://github.com/caelestia-dots/shell) | 2026-12-10 | The moving project README names Quickshell for widgets and Hyprland as the window manager. It distinguishes the shell from the wider dotfiles setup and the stable package from the latest-commit package. | Prior art for visual and interaction design, not a Glint component or proof of portable behavior. No particular Caelestia release was tested. |
| 15 | [Wayle getting started](https://wayle.app/guide/getting-started) | 2026-12-10 | The moving guide describes a Rust desktop shell using GTK4/Relm4 and requiring `wlr-layer-shell`; it lists GTK 4.12 as a minimum. Its compositor modules target Hyprland, Niri and Mango; Sway support is described as in development. | These are Wayle's documented dependencies and targets, not a Glint support or test matrix. |

## macOS

| # | Original source | Checked (UTC) | Version and verified behavior | Drift or limit |
| --- | --- | --- | --- | --- |
| 16 | [AppKit NSStatusBar](https://developer.apple.com/documentation/appkit/nsstatusbar) | 2026-12-10 | The canonical URL returned Apple's JavaScript shell to the text reader. Apple's indexed [AppKit class reference](https://developer.apple.com/documentation/appkit/nsstatusbar?changes=_5) and [NSStatusItem reference](https://developer.apple.com/documentation/appkit/nsstatusitem?changes=_8) corroborate that apps create and remove their own items in the system menu bar. | The text viewer limitation is not a dead-link diagnosis. App-owned items are not menu-bar replacement; the check does not establish an SDK/OS floor for Glint. |
| 17 | [AppKit NSWorkspace wallpaper](https://developer.apple.com/documentation/appkit/nsworkspace/setdesktopimageurl%28_%3Afor%3Aoptions%3A%29) | 2026-12-10 | Apple normalized the encoded URL and served its JavaScript shell; its [linked Markdown reference](https://developer.apple.com/documentation/appkit/nsworkspace/setdesktopimageurl%28_%3Afor%3Aoptions%3A%29.md) documents a main-thread call taking a file URL and one `NSScreen`. Its availability metadata starts at macOS 10.6. | This API's availability is not a supported Glint OS floor or evidence of behavior under sandboxing, multiple displays or Spaces. |

## Git and distribution

| # | Original source | Checked (UTC) | Version and verified behavior | Drift or limit |
| --- | --- | --- | --- | --- |
| 18 | [Git partial clone](https://git-scm.com/docs/partial-clone.html) | 2026-12-10 | The manual says last updated in Git 2.56.0. Object filters can omit objects at clone/fetch time; a later operation may fetch them from a promisor remote. | This is a transfer optimization, not a package trust check or a guarantee that all necessary objects are available offline. |
| 19 | [Git sparse checkout](https://git-scm.com/docs/git-sparse-checkout.html) | 2026-12-10 | The manual says last updated in Git 2.55.0 and describes it as experimental. Sparse checkout limits tracked paths in the working tree. | A smaller working tree does not itself imply less object transfer; partial clone is the separate mechanism. Neither source proves safe package content or Glint integration. |

When revisiting an integration, record the exact SDK, runtime or compositor version and
the relevant documented behavior here; keep actual Glint test results and platform
support decisions in their own evidence and decision records.
