# KDE Plasma and GNOME adapter scope

**Research only, checked 2026-12-10 (UTC).** [LNX-007](https://github.com/Astraive/Glint/issues/105)
compares native integration options and proposes a reviewable, non-destructive prototype.
It does not ship an adapter, extension, capability, permission, support tier, or minimum version.

## Current Glint boundary

[LNX-001](https://github.com/Astraive/Glint/issues/88) added
[`LinuxAdapter::discover_session`](../../crates/glint-linux/src/lib.rs). It classifies supplied
session and desktop hints and interprets a supplied Wayland registry observation. It does not open a
Wayland connection, read live settings, change the desktop, or publish a usable native capability.
Keep desktop identity, compositor, session type, protocol advertisement, and permission separate.
An XWayland client in a Wayland desktop does not make that desktop a native X11 session.

The [Linux architecture plan](../plan/03-platforms/linux-architecture.md), the
[prior-art notes](../plan/08-research/prior-art-and-differentiation.md), and the
[open design choices](../plan/06-engineering/risks-feasibility-and-tradeoffs.md#open-design-choices-requiring-evidence)
guide the questions here. They do not establish implemented behavior. Windows 11 is the only
hands-on host in [ADR 0002](../adr/0002-windows-11-only-hands-on-test-host.md) and the
[living test matrix](../quality/test-matrix.md). For Linux, even a green hosted compile or fixture
test provides no native, visual, or support evidence.

## KDE Plasma: separate appearance from shell changes

| Native option | Research boundary |
| --- | --- |
| Global Theme (Look and Feel) | [KDE's theme guide](https://develop.kde.org/docs/plasma/) describes a bundle that can group appearance components and desktop layout. The [Plasma 6.8.4 Breeze metadata](https://github.com/KDE/plasma-workspace/blob/v6.8.4/lookandfeel/org.kde.breeze/metadata.json) shows a native `Plasma/LookAndFeel` KPackage. [Plasma scripting](https://develop.kde.org/docs/plasma/scripting/) covers scripted desktop and applet setup. Do not import, apply, or preview a complete Global Theme as part of a Glint theme. |
| Individual appearance components | Colors, Plasma Style (shell artwork), application style, icons, cursors, and window decorations have distinct scopes. For a later experiment, the narrowest candidate is selecting one **already installed** color scheme in System Settings. KDE's [tagged color-scheme tool source](https://github.com/KDE/plasma-workspace/blob/v6.8.4/kcms/colors/plasma-apply-colorscheme.cpp) is upstream evidence for a separate color operation, not a Glint interface or an instruction to invoke it. Selecting colors does not promise equivalent GTK, Qt, or application coverage. |
| Plasmoids, layout templates, wallpaper plugins, KWin scripts and effects | These are native Plasma/KWin integration points. QML/JavaScript and compiled plugin options carry different execution and compatibility risks from static visual assets. [KF6 Plasmoid porting](https://develop.kde.org/docs/plasma/widget/porting_kf6/) shows why Plasma 5 and 6 must not be conflated. No loading or installation from Glint, native panel changes, KWin scripts/effects, or shell configuration writes are proposed. |
| Glint-owned surface under KWin | The tagged KWin sources for [6.8.4](https://github.com/KDE/kwin/blob/v6.8.4/src/wayland_server.cpp) and [6.7.6](https://github.com/KDE/kwin/blob/v6.7.6/src/wayland_server.cpp) initialize layer shell in `WaylandServer::initWorkspace`. A source declaration is no proof that a particular distributed build advertises the interface to the intended client, that binding works, or that a Glint webview can use it. KWin is not Hyprland; no reuse of Hyprland IPC or behavior is assumed. |

Use the [Wayland registry](https://wayland.freedesktop.org/docs/book/Protocol.html) of the same
session and client packaging when observing protocols in future work. For a request that depends
on `zwlr_layer_shell_v1`, record the advertised version and verify client negotiation and actual
surface behavior separately. Neither a desktop name nor a protocol advertisement grants native
settings access. The [Settings portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Settings.html)
exposes limited read-only preferences, not a native theme writer or a reliable snapshot of an
installed color-scheme identifier. The separate
[Wallpaper portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Wallpaper.html)
does not make general theme or plugin changes possible; wallpaper changes are outside this prototype.
A portal name alone does not establish backend availability or permission.

## GNOME: ordinary window first, extension as a separate decision

The [GNOME Shell project](https://extensions.gnome.org/about/) identifies the top bar,
Activities Overview, and message tray as Shell UI. The proposed extension-free fallback is a
Glint-owned, compositor-managed [ordinary toplevel](https://raw.githubusercontent.com/wayland-mirror/wayland-protocols/1.47/stable/xdg-shell/xdg-shell.xml)
for a launcher or widget preview, if separately verified. It is not a top bar replacement,
always-on-top overlay, reserved screen edge, or native notification/overview integration.
Do not infer whether the intended client can use layer shell from a GNOME/Mutter label.

In a [GNOME Shell extension](https://gjs.guide/extensions/overview/anatomy.html), `extension.js`
runs in the Shell process; `prefs.js` runs separately. The extension can affect the desktop's
stability and is outside Glint's renderer sandbox. GNOME Shell 45
[changed the module format](https://gjs.guide/extensions/upgrading/gnome-shell-45.html);
GNOME Shell 51 [rejects asynchronous `disable()`](https://gjs.guide/extensions/upgrading/gnome-shell-51.html).
Support cannot be extrapolated to another Shell release.

If an ordinary window cannot satisfy a future use case, review that need separately before even
prototyping an extension. Any later project-owned extension would have a separate artifact,
identity (UUID), release/version tracking, a tested Shell compatibility list in `shell-version`,
and its own review, user-controlled install/enable/disable/update/removal, and rollback evidence.
GNOME's [extension review guidance](https://gjs.guide/extensions/review-guidelines/review-guidelines.html)
is a useful minimum, not proof of safety. Keep compatibility validation enabled and verify that
disable removes only the extension's own UI, signals and other resources. A `.glint` theme will
never implicitly install, enable, update, or remove an extension. Installing, applying, switching,
previewing, or uninstalling a theme does not confer permission to change GNOME Shell.

## Version matrix: candidates for future evidence

These are upstream reference versions, not Glint targets or support floors. Distro builds may
carry different patches or package combinations. No named physical Linux environment has been
tested; every row is **pending / not-run**, including legacy and negative rows.

| Desktop / session | Upstream reference | Role in a later test | Native status |
| --- | --- | --- | --- |
| KDE Plasma 6.8.4 / KWin 6.8.4 / Wayland | [KDE archive](https://download.kde.org/stable/plasma/) and [6.8 release notes](https://kde.org/announcements/plasma/6/6.8.0/) | Primary Plasma candidate; check normal window first and observe per-client registry. Upstream 6.8 retired native X11 sessions; XWayland apps are not a separate session. | pending / not-run |
| KDE Plasma 6.7.6 / KWin 6.7.6 / Wayland | [KDE 6.7.6 source package list](https://kde.org/info/plasma-6.7.6/) | Comparison before the X11 retirement. Recheck registry and compositor behavior independently. | pending / not-run |
| KDE Plasma 6.7.6 / KWin X11, if distro provides it | [KDE 6.7.6 source package list](https://kde.org/info/plasma-6.7.6/) includes KWin X11 | Legacy negative control: no Wayland layer shell in a true X11 session; no automatic X11 workaround. | pending / not-run |
| KDE Plasma 5.27 / older KWin | [KDE Global Theme handbook, revision Plasma 5.27](https://docs.kde.org/stable_kf6/en/plasma-workspace/kcontrol/lookandfeel/) | Historical packaging/UI reference only. No reuse of Plasma 6 assumptions. | pending / not-run |
| GNOME Shell 51.2 / Mutter 51.2 / Wayland | [GNOME release calendar](https://release.gnome.org/calendar/), [Shell release notes](https://github.com/GNOME/gnome-shell/blob/51.2/NEWS) and [Mutter release notes](https://github.com/GNOME/mutter/blob/51.2/NEWS) | Primary GNOME candidate; verify an ordinary window with no extension; treat extensions as a separate lifecycle. | pending / not-run |
| GNOME Shell 50.7 / Mutter 50.7 / Wayland | [Shell archive](https://download.gnome.org/sources/gnome-shell/50/), [Mutter archive](https://download.gnome.org/sources/mutter/50/), and [Shell 50 porting guide](https://gjs.guide/extensions/upgrading/gnome-shell-50.html) | Previous release line; compare extension-free behavior. Upstream Shell 50 removed native X11 support. | pending / not-run |
| GNOME Shell 45–49 or 44 and earlier | [Shell 45 porting guide](https://gjs.guide/extensions/upgrading/gnome-shell-45.html) | Compatibility boundary only: test mismatched or absent extension metadata in fixtures. Neither range implies a deployed session or shared extension build. | pending / not-run |

## Proposed non-destructive prototype

1. **Start offline with a dry-run.** Use repository-authored synthetic fixture data with recorded
   provenance and license. Feed desktop/session hints, simulated registry or portal results, and
   mock native settings to the proposal; do not query a live desktop. Present the intended action,
   affected setting or owned surface, precise effect, and how to undo it. Verify that the dry-run sends no calls to
   host files or settings, session sockets, commands, plugin managers, or download paths. Leave UI
   explicitly in preview/dry-run state; it must not say the native action was applied.
2. **Keep consent distinct from theme actions.** Default to off for host changes. A later live
   opt-in would name one action, value, target session, and scope and require a separate explicit
   decision. A renderer or theme cannot provide that approval. Before execution, cancellation, denial, an
   unknown restore baseline, or a changed target means no write. Do not carry consent over to a
   different action or updated artifact. No admin/root, security overrides,
   private configuration edits, desktop restart, or executable theme payloads.
3. **On real Linux hardware later, start with read-only checks and one owned window.** Use a
   disposable non-admin desktop account and offline synthetic content. Record the baseline, then
   check an ordinary window on each named Wayland row with no companion extension or layout
   change. Verify normal focus, input and scaling with single and multiple displays, including
   mixed/fractional scale, and that closing the window leaves no owned UI or new shell state.
   Probe optional protocols separately. Failure to observe them never triggers an install,
   extra permissions, or a silent switch to X11.
4. **Consider only one reversible Plasma setting after separate approval.** First document the
   difference between choosing an already-installed color scheme in native Settings and applying
   a Global Theme. If a later test is approved, limit it to native Settings in the disposable
   account with an exact restorable pre-test selection; do not enable layout changes or call
   native tools from Glint. Compare the selection plus panels, widgets, and layout against the
   baseline. Restore the exact prior selection and verify readback and visual state. If the
   user or desktop changed state in the meantime, do not overwrite their change; report any
   incomplete restore. If no exact restore can be verified, stop before changing anything.
   The GNOME prototype stays extension-free; evaluation of an extension is a separate proposal.

### Negative cases and expected outcomes

These are proposed assertions, not new error codes or executed tests.

| Condition | Expected outcome |
| --- | --- |
| Unobserved registry, unknown or conflicting session | Keep uncertainty explicit and decline native placement; do not report a missing protocol from lack of observation. |
| Complete Wayland observation lacks a usable version of the required interface, or the session is X11 | Refuse the requested native placement as unsupported for that session. If the layout allows an ordinary window, label it as a fallback; never mark placement or reservation successful. |
| Positive advertisement but failed bind, unsupported client version, or invalid render/input result | Report the actual failure or unsupported version. Do not infer window/webview support from a registry result. |
| Consent denied, dismissed or revoked before execution; portal/backend unavailable | No host action; distinguish denial/cancellation from temporary unavailability. No alternate privileged path or repeated prompt as a workaround. |
| Probe or adapter timeout, or another adapter failure | Preserve the typed timeout or failure instead of converting it to unsupported or success. If an authorized operation may have changed state, verify actual state before retrying; report unverified or incomplete restore. |
| Theme requests a Global Theme, scripted layout, plugin, Shell extension, or settings mutation; extension is absent, disabled, incompatible, or from an unknown source | No native load, installation, version-check override, or trust escalation. Leave unrelated system state unchanged; offer only the verified ordinary-window path if it meets the request. |

## Review and evidence

A scope reviewer should read this document, verify that upstream references and version rows
are evidence for investigation only, and walk one approval and one refusal on each desktop.
Check that declining before execution leaves host and theme state unchanged, that KDE's optional candidate can
be refused without disabling a Glint-owned experience, and that GNOME's fallback does not
depend on an extension. Record the review on the PR against the exact document revision.
This manual design review is separate from future native verification.

For any future native claim, record the Glint revision/artifact hash; distro and package builds;
desktop, compositor and session; portal backend and client packaging; observed and bound protocol
versions; GPU/driver, displays and scale; and the exact action, permission, fallback, cleanup and
restore result with sanitized logs/screenshots. A result applies to that exact tested
configuration and capability. No native host operation was run for this research.

Follow-on work remains separate: [KDE adapter #125](https://github.com/Astraive/Glint/issues/125),
[GNOME fallback #126](https://github.com/Astraive/Glint/issues/126),
[GTK/cursor #127](https://github.com/Astraive/Glint/issues/127),
[Linux hardware smoke #209](https://github.com/Astraive/Glint/issues/209), and the
[M3 evidence gate #256](https://github.com/Astraive/Glint/issues/256).
