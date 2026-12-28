# Surfaces: catalog and definition format

Status: **proposed** (SRF-001). This page specifies the portable surface
catalog and the `placement` and `behavior` objects of a theme manifest's
`surfaces.<id>` entries. It follows the
[surface contract](../plan/02-architecture/surfaces-and-layout-engine.md#surface-contract),
[placement semantics](../plan/02-architecture/surfaces-and-layout-engine.md#placement-semantics)
and the [standard surface contract](../plan/docs/superpowers/specs/2026-11-23-glint-platform-design.md#7-standard-surface-contract).
The reference implementation is `crates/glint-surfaces`; the shared case
corpus is [`tests/package-fixtures/surfaces/cases.json`](../../tests/package-fixtures/surfaces/cases.json).
Like the manifest format, everything here may change until stabilized by
tests and an ADR.

## Where validation happens

`glint-schema` parses `glint.json` and checks each surface's ID syntax,
`entry` path and that `placement` and `behavior` are objects; it keeps those
two objects as raw JSON. `glint_surfaces::surface_definitions(&manifest)`
then validates their shape and returns one `SurfaceDefinition` per surface:

```text
SurfaceDefinition { id, kind, entrypoint, placement, behavior, capabilities }
```

The package reader and packer (`glint-package`, PKG-004) already call it
on every imported or packed theme and refuse a failure as
`GLINT_PACKAGE_INVALID_SURFACE`, keeping the `GLINT_SURFACE_*` code and
pointer; they also require each entrypoint to be a file in the archive. A
host must still call it before mounting any surface. `SurfaceDefinition::parse(id,
&value)` validates a single entry the same way. Checks stop at the first
problem, in this order: ID, object type, unknown fields, `entry`,
`placement`, `behavior`. Unknown keys are rejected at every level (a surface
is a security-sensitive section, see
[manifest compatibility](manifest-compatibility.md)).

In v1 a surface's ID is its key in `surfaces` and is also its kind, so a
theme provides at most one surface per kind. `id` and `kind` are separate
fields so profiles can later place several instances of a kind.

## Catalog

Each standard kind requires `surface.<id>`: the host must offer it or the
surface cannot be shown and the profile falls back (SRF-004). Optional
capabilities only enable controls; without them the surface still shows with
those controls disabled. The first placement listed is the default.

| ID | Required | Optional | Placements | Default anchor | Default focus | Default dismiss / auto-hide |
|---|---|---|---|---|---|---|
| `panel` | `surface.panel` | none | edge, floating | top | non-activating | none |
| `dock` | `surface.dock` | `desktop.windows.list`, `desktop.windows.focus` | floating, edge | bottom | non-activating | none |
| `launcher` | `surface.launcher` | none | floating, overlay, popup | center | exclusive | escape, outside-click |
| `control-center` | `surface.control-center` | `system.audio.read/write`, `system.brightness.read/write`, `system.network.read/toggle`, `system.bluetooth.read/toggle` | popup, overlay, floating | top-right | on-demand | escape, outside-click |
| `notification` | `surface.notification` | none | overlay | top-right | none | 5000 ms |
| `notification-center` | `surface.notification-center` | none | popup, overlay | top-right | on-demand | escape, outside-click |
| `desktop` | `surface.desktop` | none | desktop | none | none | none |
| `calendar` | `surface.calendar` | none | popup, overlay | top-right | on-demand | escape, outside-click |
| `power-menu` | `surface.power-menu` | `system.power.sleep`, `system.power.shutdown` | overlay, popup, floating | center | exclusive | escape, outside-click |
| `workspace-switcher` | `surface.workspace-switcher` | `desktop.workspaces.read`, `desktop.workspaces.switch` | overlay, popup, floating | center | exclusive | escape, outside-click |
| `window-switcher` | `surface.window-switcher` | `desktop.windows.list`, `desktop.windows.focus` | overlay | center | exclusive | escape, outside-click |
| `volume-osd` | `surface.volume-osd` | `system.audio.read` | overlay | bottom | none | 1500 ms |
| `brightness-osd` | `surface.brightness-osd` | `system.brightness.read` | overlay | bottom | none | 1500 ms |
| `media-overlay` | `surface.media-overlay` | `system.media.read`, `system.media.control` | overlay, popup, floating | top-right | on-demand | escape, outside-click |
| `custom:<namespace>.<name>` | `surface.custom` | none | any | must declare `placement.kind` | must declare `behavior.focus` | none |

A surface with a dismiss trigger waits: when a theme starts, the shell creates it
but does not show it. `toggle_surface` shows or hides it, which is what
`surfaces.toggle` of `@glint/sdk` asks for, and closing it hides it again. Every
other surface is shown at once.

Custom IDs use the package ID rule after `custom:`: at least two
dot-separated lowercase segments (`custom:dev.example.clock`). An
unnamespaced ID such as `custom:clock` is refused
(`GLINT_SURFACE_INVALID_CUSTOM_ID`; `glint-schema` already refuses it as an
invalid key). A well-formed name outside the catalog, such as `taskbar`, is
`GLINT_SURFACE_UNKNOWN_KIND`.

## Entrypoint

`entry` must be a package-local `.html` or `.htm` document: relative,
`/`-separated, no empty, `.` or `..` segments, no `\`, no `:`, no
non-portable characters or Windows device names, at most 512 bytes. Remote
pages, `file://`, `data:` and protocol-relative URLs are never loaded. These
are the `glint-schema` package-path rules; a test runs both parsers on the
same inputs.

## `placement`

| Key | Type | Applies to | Default |
|---|---|---|---|
| `kind` | `edge` \| `floating` \| `desktop` \| `overlay` \| `popup` | all | catalog default; required for custom |
| `anchor` | `top-left` `top` `top-right` `left` `center` `right` `bottom-left` `bottom` `bottom-right` | all but desktop; edge accepts only `top`/`bottom`/`left`/`right` | catalog anchor for the default kind, else `center`; edge without a catalog anchor must declare one |
| `monitor` | `primary` \| `active` \| `all` | all; `all` not for popup | `primary` |
| `width`, `height` | integer 1..16384 (logical px) | see below | none |
| `minWidth`, `maxWidth`, `minHeight`, `maxHeight` | integer 1..16384 | floating, overlay, popup | none |
| `margin` | integer 0..1024 | all but desktop | 0 |

- **edge** spans the anchored edge and needs its thickness: `height` on a
  top/bottom edge, `width` on a left/right edge. `panel` defaults it to 40
  and `dock` to 64; custom surfaces must declare it. The other size and all
  min/max keys are refused. A `panel` with only an `entry` (as in the
  bundled default theme) is therefore a 40 px top edge.
- **desktop** fills the monitor: `anchor`, sizes and `margin` are refused.
- **floating, overlay, popup** may set any size; `min* <= max*` and the
  requested size must lie between them.
- Specific monitors are chosen by the user's profile (stable, privacy-safe
  monitor keys), never by a theme. The layer follows from the kind; exact
  z-order is never promised.

## `behavior`

| Key | Type | Rule | Default |
|---|---|---|---|
| `focus` | `none` \| `non-activating` \| `on-demand` \| `exclusive` | desktop cannot be `exclusive` | catalog; required for custom |
| `reserveWorkArea` | boolean | only `edge` | `false` |
| `dismissOn` | array of unique `escape` \| `outside-click` | not for edge or desktop | catalog (empty for edge and desktop) |
| `autoHideMs` | integer 250..60000 | only overlay and popup | catalog for overlay/popup |
| `clickThrough` | boolean | only desktop and overlay, and `focus` must be `none` | `false` |

On Windows, `reserveWorkArea` maps to an application appbar
([appbar spike](../research/spikes/windows-appbar.md)); on Wayland to a
layer-shell exclusive zone where advertised. Whether a host can honour a
placement or focus policy is a host capability reported by the surface
backend (SRF-002), never assumed from this format.

## Host lifecycle (SRF-002)

`glint_surfaces::SurfaceBackend` operates on a validated definition and its
surface ID. Hosts advertise the placement kinds they can attempt in this
session via `supports_placement`: edge, floating, desktop, overlay and popup.
This does not grant permissions, promise exact z-order, choose fallback
geometry, or establish that an OS host is available.

1. `create` rejects an unsupported placement with `BackendErrorKind::Unsupported`
   before allocating resources. A supported definition is created hidden,
   without a reservation. A second create cannot overwrite a live ID.
2. `show` makes the surface visible and reports whether it holds a
   reservation; `hide` relinquishes it but leaves the ID allocated. Both
   can be repeated without duplicating a reservation.
3. `destroy` releases an allocated surface, visible or hidden. Failures
   retain the previous state and their kind: unsupported, permission-denied,
   unavailable, timeout or failure.

The shell re-exports this internal Rust contract. It creates and shows each
surface, destroys failed presentations, and retains any failed cleanup for
another `close_all` call. `HeadlessBackend` simulates placement support and
counts one **logical** reservation per visible edge to exercise cleanup.
It creates no windows and does not change the desktop or measure native support.
`cargo test -p glint-surfaces --test backend_contract` exercises the fake;
shell integration is covered by `cargo test -p glint-shell --test shell`.
No manifest, capability registry, SDK or IPC format changes.

## Portable fallback and crash recovery (SRF-004)

For each requested ID, `glint_surfaces::select_surface` tries the active
theme's definition, then the bundled default's definition for the same ID.
Its read-only compatibility check receives the package source as well as
the definition, because equal relative entry paths can belong to different
packages. If neither qualifies, an optional surface is omitted; a required
surface reports any typed rejection reasons. This does not opt out of the
theme activation capability gate. With those bundled definitions present,
a launcher-only theme can supply the launcher while requests for panel,
control center, and notifications select the compatible defaults.

The core follows the same rules through the profile resolver: a surface that the
theme does not have comes from the bundled default theme, a theme that needs what
the host lacks gives way to that theme as a whole, and a surface that the host
cannot show is left out with its reason
(`crates/glint-daemon/tests/theme_fallback.rs`, `daemon.rs`, `profile_lock.rs`).

For a crash reported on a mounted surface, `glint_surfaces::recover_surface`
releases the old allocation (including its reservation) before creating
and showing a compatible default. If unmount fails, the default is not
attempted. If show fails, recovery tries to release the hidden allocation
and reports any cleanup failure separately. A crashed default does not
immediately restart itself. Every outcome is returned as a typed crash
diagnostic. The caller still owns renderer event routing, package loading,
and presentation state; the helpers do not wire themselves into a desktop.

### A renderer that dies (RND-004)

A host tells the running core which surface lost its renderer
(`Runtime::crash_reports`). `glint_renderer::RendererSupervisor` counts the crashes
of each surface and says what happens next:

| Crash in a row | What happens |
|---|---|
| 1st to 4th | The surface comes back after 0.5 s, 1 s, 2 s, 4 s. The other surfaces stay |
| 5th (`shell.safe_mode_after_crashes`) | Safe mode: the default theme replaces the theme |
| 5th in safe mode | The surface stays closed. Nothing restarts it by itself |

A surface that ran for ten minutes counts from the start again. The newest crash of
each surface is a `GLINT_CORE_WARN_RENDERER_CRASHED` warning in the core's snapshot,
until another theme is presented
(`crates/glint-core/tests/renderer_crash.rs`, `crates/glint-renderer/tests/supervisor.rs`).
The Windows host reports single windows instead (`SurfaceEvent::RendererGone`): there
the window stays, each has its own count, and the warning is `GLINT_CORE_WARN_SURFACE_FAILED`
(`crates/glint-core/tests/pages.rs`).
The limits on memory and processor time are SEC-004.

`cargo test -p glint-surfaces --test fallback` covers the portable matrix
with synthetic definitions and a headless backend, not native windows.

## Logical geometry (SRF-003)

`SurfacePlacement::resolve(&topology, &request)` resolves a parsed placement
plus trusted runtime inputs into one or more `ResolvedPlacement` records. It
has no OS calls or cached coordinates. On a display, primary/active monitor,
work area, scale or reservation change, replace the snapshot and call it
again. The caller is responsible for acquiring these snapshots and applying
new geometry to the host; this resolver does not subscribe to native display
events, register reservations, or determine host capability or z-order.

- **Coordinates:** the adapter supplies each display's signed logical
  top-left in a shared desktop space (right/down positive) plus scale in
  physical pixels per logical pixel. The physical size, work area and
  per-edge insets are local to the unrotated panel. The resolver rotates
  the local edges clockwise before dividing by scale, then adds the logical
  origin without rescaling it. Results retain fractional logical pixels.
- **Usable area:** intersect the physical work area, safe-area rectangle
  and reservation rectangle. Insets are total exclusions measured from
  the full panel edges, not additional gaps from the work area. A work area
  which already reflects a reservation is not reduced by that reservation
  twice. The caller supplies any stacked reservations as total extents and
  must omit the current surface's old reservation from both reservation
  and work-area inputs if replacing it. There is no reservation arbitration.
- **Monitor selection:** which monitors a surface is on is decided from the
  profile first ([monitors and workspaces](profile-format.md#monitors-and-workspaces)).
  An explicit profile display key overrides the
  manifest selector. Unknown explicit and active keys fall back to the
  connected primary, never the last coordinates. Unoverridden `all` returns
  one result per connected display in stable key order. A single target
  needing a missing primary gets a typed unavailable result.
- **Placement:** desktop fills the display and also returns the usable
  rectangle. Edge spans the usable edge and applies margin on its anchor
  side only. Floating, overlay and popup sizes use manifest dimensions,
  or a host measurement on each unspecified axis, bounded by manifest
  min/max. A popup can optionally align the same anchor to a trusted logical
  trigger point; the result is clamped to the selected display. An anchor
  gap only applies on an axis aligned to an edge. Clamp the size to the
  available extent first, then reduce the margin as needed. If the usable
  rectangle is smaller than a requested minimum, fitting a positive visible
  rectangle takes precedence.
- **Failure:** no successful result is empty or off-screen. No connected
  displays, a missing primary, a missing dimension and an exhausted usable
  area return typed unavailable errors; invalid input returns failure.
  There is no partial success when a display selected by `all` cannot be
  placed on. The Rust-only API does not change the manifest, its error codes,
  the capability registry, the SDK, or the IPC protocol.

Run `cargo test -p glint-surfaces --test placement` for the repository-owned,
MIT-licensed synthetic snapshots. They exercise signed origins, 1.25×/1.5×
scales, both quarter-turn rotations and a half-turn, four edge and nine
free-sized anchors, safe areas, reservations, and unplug/replug recomputation.
They do not establish native display or compositor support.

## Reservation conflict preflight (SRF-005)

`glint_surfaces::plan_reservation` considers a validated placement, the host's
observation of the reservation, and the placement kinds the host offers. A
known conflict can yield a non-reserving overlay offer, or a floating offer
when the catalog or host rules out overlay. For example, the standard panel
does not allow overlay, so its eligible offer is floating. The user must
explicitly choose an offer, and the caller must then validate its placement
and behavior; no existing surface, work area, or OS taskbar changes here.
Unknown availability and an unavailable alternative defer the reservation.
A free reservation remains only eligible for the normal attempt.

Before creating or showing a surface with `reserveWorkArea: true`,
`Shell::present` asks its backend for a read-only observation. Backends that
lack an observation report `Unknown` by default; observation errors retain
their backend error kind. Unknown or conflicting requests never reach
allocation. When possible, a conflict also returns a typed `ReservationOffer`
in `PresentReport`, alongside an unavailable result for the original
placement. It is not applied by the shell. Non-reserving surfaces do not
query the observation method and follow their existing lifecycle.

The `conflicts` and `shell` tests are portable and use repository-owned
synthetic observations. The headless backend's reservation accounting is
in-memory only; no backend detects a conflict on a real desktop yet.

## What a theme may do on the desktop (SRF-005, SEC-003)

`glint_shell::Shell` applies these rules before a backend allocates anything, so
neither a theme nor a native host can skip them.

| Rule | Where |
|---|---|
| A theme opens the surfaces its verified manifest declares, each once and at most 32. `show_surface` shows one of them again; it never makes a window. A page's own `window.open` is refused by the [renderer policy](../security/renderer-policy.md) | `Shell`, `glint-renderer` |
| `overlay` and `popup` placement and `exclusive` focus need the user's [consent](../spec/capabilities-v1.md#package-consent) for the exact release. There is no weaker form: without consent the surface is left out | daemon and `Shell` |
| An `edge` or `floating` surface stays among ordinary windows, never topmost, unless the user gave the same consent. The host is told the highest layer of each surface when it creates it | `SurfaceLayer`, `SurfaceBackend::create` |
| No surface above the desktop covers more than 80 % of a display in both directions, so nothing can pass for a full-screen prompt or a lock screen | `SurfacePlacement::resolve` |
| A surface that stays above others or takes the keyboard opens only on a host that draws Glint's mark: a strip with the Glint name and the theme's name, outside the renderer | `SurfaceBackend::marks_surfaces` |
| While the session is locked, nothing of Glint is shown. No surface kind and no capability has to do with signing in or unlocking | `Shell::desktop_changed` |
| While another application fills the screen, surfaces hide and give their work area back. `shell.hide_on_fullscreen`, `shell.fullscreen_keep_over_apps` and `shell.fullscreen_keep_on_workspaces` in the [configuration](application-config.md) change that | `FullscreenPolicy` |
| The emergency switch closes every surface and opens none until it is pressed again. An operation that is running, such as an import, is finished first; pressing again before the core could act changes nothing. Themes, profiles and safe mode can be changed meanwhile, and only the new choice opens at the next press. On Windows it is **Ctrl+Alt+Shift+G** | `PanicSwitch`, `glint-windows` |
| The recovery switch turns safe mode on and lets surfaces open again, so the default theme comes back even when the emergency switch was used, and tells every client, such as the manager. It acts on the core's own thread, so a hung renderer does not stop it. On Windows it is **Ctrl+Alt+Shift+R**; a combination that another program holds is reported at the start | `PanicSwitch::recover`, `glint-windows` |
| The system's taskbar, dock or panel is hidden only by a native change to `taskbar.visibility`. It needs the user's approval, a theme cannot ask for it, and an adapter that cannot undo it is refused | [apply](core-runtime.md#applying-a-profile) |

On Windows a [native host](#the-windows-host-win-003-win-004-win-005-win-008)
applies them. What is missing there: it names no workspace, so
`shell.fullscreen_keep_on_workspaces` has no effect. The
[Linux host](#the-linux-host-lnx-003-lnx-009-lnx-010) applies them too, except that the
compositor of a Wayland session decides what a full-screen window covers. Linux has
no emergency shortcut, and neither has macOS, whose [host](#the-macos-host-mac-002) knows of
no full-screen application.

`cargo test -p glint-surfaces --test conflicts --test placement`,
`cargo test -p glint-shell --test policy --test overlay_spoofing`,
`cargo test -p glint-core --test surface_policy` and, on Windows,
`cargo test -p glint-windows --test panic_shortcut --test recovery`, which send
the keys to the session, the second one while the window in front hangs.

## The Windows host (WIN-003, WIN-004, WIN-005, WIN-008)

`glint_windows::WindowsHost` opens the surfaces of the theme in use as real
windows with a WebView2 page in each. `glint-daemon` uses it on Windows 11 and,
as far as it goes, on Windows 10; `GLINT_SURFACES=off` in the environment leaves
the desktop alone. It follows the proposed
[ADR 0017](../adr/0017-renderer-and-host-backends.md).

**Threads.** All windows and views belong to one thread with a message loop. The
core gives it work and waits for the answer, at most ten seconds. That thread
never waits for the core: it reports what happens as `SurfaceEvent`s, which the
core reads about 50 times a second. So a hung page or a busy core cannot freeze
the other. The core's side (`glint-core/src/pages.rs`) opens the
[bridge](../security/renderer-policy.md#the-bridge) for each document, and a
document never loads without a script and a token of its own.

**Placement.**

| Placement | Window |
|---|---|
| `edge` with `reserveWorkArea` | An application desktop toolbar (`SHAppBarMessage`). Explorer decides where it goes, beside its taskbar and other bars, and shrinks the work area |
| `edge`, `floating` | A window among the others; above them only with the user's consent |
| `overlay`, `popup` | Above the others, with Glint's mark. A popup opens on the display with the window in front |
| `desktop` | Not possible. Windows documents no layer between the wallpaper and the icons, so `host.desktop-layer` is reported as unavailable and the default theme's clock stays closed |

`monitor: all` opens one window per display. A display is known by a hash of its
device path, so it keeps its name when it is plugged in elsewhere in the order.
After a change of displays, resolution, rotation or scale the host waits 100 ms,
measures again, moves every window to where it belongs now, opens or closes the
ones of `all`, and the core prints `display.topology.changed`.

**The mark.** Popups, overlays and everything that takes the keyboard have a
strip of 20 logical pixels at the bottom with "Glint" and the name of the theme.
A bar of an installed theme that stays above the other windows has it at its right end. The host
paints it outside the page, in its own colors. The bundled default theme's own
panel has none, and neither have ordinary windows, which other windows cover.

**Focus.** Showing a panel or a notification never activates it. A popup does get
the keyboard, and Escape closes it before its page sees the key; so does a click
beside it. While another application fills the screen, surfaces hide, so
nothing takes the keyboard from a game.

**When something goes wrong.**

| What | Then |
|---|---|
| Explorer restarts | Every bar registers again when the new taskbar says it is there |
| A page crashes, or WebView2 says that it does not answer | The window stays; the page starts again after the pauses of [the table above](#a-renderer-that-dies-rnd-004). The fifth time (`shell.safe_mode_after_crashes`) safe mode turns on, or, for the default theme itself, the surface stays closed. WebView2 does not notice every page that hangs, least of all one that nobody uses; **Ctrl+Alt+Shift+R** is the way out then |
| Glint stops, by whatever [request](core-runtime.md#shutdown) | Windows close and every edge is given back |
| The shutdown is stuck | After 4.5 s the edges are given back, unless Explorer hangs for 0.3 s more, and the process ends with code 1 |
| The process is killed | Windows destroys its windows, and Explorer gives the edges of windows that are gone back |
| No WebView2 Runtime, or an [old one](../security/webview-runtimes.md) | Without one the core says so and runs without surfaces. With an old one it shows the bundled default theme only |

**Not limited yet.** A surface that is closed keeps its page, one for each display, and
the page keeps running; nobody has measured what that costs (PERF-002, SEC-004). One bar may
reserve up to 80 % of a display, and several together more. A page may have 256 messages
of at most 64 KiB waiting for a busy core; what is over that is dropped.

Tests with real windows on the desktop of the session:

```bash
cargo test -p glint-windows --test surface_host --test live_core --test recovery -- --nocapture --test-threads=1
cargo build -p glint-daemon-app
pwsh apps/daemon/e2e/windows-surfaces.ps1 target/debug/glint-daemon.exe
```

The last one looks at the pixels of the panel, restarts Explorer and ends the
core in seven ways. CI runs all of them on a hosted Windows Server with one
display at 100 %.

### Still to be seen on a real Windows 11 desktop

A hosted runner has one virtual display, no other scale and nobody who looks at
it. Close other work first; every step is safe to stop with
**Ctrl+Alt+Shift+G**. Write down the Windows version, the graphics card and the
WebView2 version that `glint doctor` prints.

| # | What to do | What has to happen |
|---|---|---|
| 1 | `cargo build --release -p glint-daemon-app -p glint-cli`, then `pwsh apps/daemon/e2e/windows-surfaces.ps1 target/release/glint-daemon.exe -Pictures pictures` | It ends with "All of it worked." Look at the pictures. It needs PowerShell 7.6 (Windows brings 5.1), a scale of at most 225 %, and the mouse and keyboard for itself; without that, go on with step 2 |
| 2 | Start `target\release\glint-daemon.exe` in a terminal. Maximise a window | The default panel is at the top and the dock near the bottom, both sharp, and the window ends below the panel |
| 3 | Click the panel's controls, then press Escape; open one again and click elsewhere | The control center and the launcher open with the keyboard in them, have the "Glint" strip at the bottom, and close |
| 4 | Settings > System > Display: change the scale to 125 % and 150 %, then the orientation to portrait and back | The panel keeps its size to the eye and its edge; the terminal prints `display.topology.changed` each time |
| 5 | Plug in a second monitor with another scale. Make it the main display, move it to the other side, unplug it | The panel follows the main display. Nothing stays where the monitor was |
| 6 | Restart "Windows Explorer" in the Task Manager | The taskbar and the panel come back; a maximised window ends below the panel |
| 7 | Set the taskbar to hide itself, move the pointer to the bottom, set it back | It works as without Glint |
| 8 | Start a full-screen game or a full-screen video, and record the screen with the Snipping Tool | The panel is away, the game keeps the keyboard, and the panel is back afterwards |
| 9 | Lock the session with Windows+L and unlock it; close the lid or choose Sleep, and wake it | Nothing of Glint is on the lock screen. The panel is there afterwards, once, at its place |
| 10 | Close the terminal window; start again and press Ctrl+C; start again and sign out, then in | Every time the panel is gone and a maximised window fills the screen again. `glint doctor` finds no stale lock |
| 11 | Start again, end `glint-daemon.exe` in the Task Manager | The panel is gone. A maximised window fills the screen, at the latest after another window opens |
| 12 | Import a theme whose page never answers (`while (true);` in its script), use it, press **Ctrl+Alt+Shift+R** | The default panel is back within a few seconds |

WIN-008 stays open until steps 4 and 5 have been seen, and WIN-005 until step 8.
The others look with a person's eyes at what CI has shown on the hosted machine.

## Error codes

Every error carries a stable code, an RFC 6901 pointer relative to the
manifest root (e.g. `/surfaces/panel/placement/height`) and a message. Codes
and pointers are stable; message wording is not. Codes are only added.

| Code | Meaning |
|---|---|
| `GLINT_SURFACE_INVALID_ID` | Surface ID is neither a lowercase name nor a `custom:` ID |
| `GLINT_SURFACE_UNKNOWN_KIND` | Well-formed name that is not a standard kind |
| `GLINT_SURFACE_INVALID_CUSTOM_ID` | `custom:` ID without a dotted namespace, or malformed |
| `GLINT_SURFACE_MISSING_FIELD` | Required field absent (`entry`, custom `placement.kind`/`behavior.focus`, edge `anchor` or thickness) |
| `GLINT_SURFACE_UNKNOWN_FIELD` | Key not in the format (first in sorted order) |
| `GLINT_SURFACE_INVALID_TYPE` | Wrong JSON type (including fractional numbers) |
| `GLINT_SURFACE_INVALID_VALUE` | String outside its vocabulary, corner anchor on an edge, duplicate dismiss trigger |
| `GLINT_SURFACE_OUT_OF_RANGE` | Number outside its range |
| `GLINT_SURFACE_INVALID_ENTRYPOINT` | Entry is not a package-local `.html` document |
| `GLINT_SURFACE_UNSUPPORTED_PLACEMENT` | Placement kind not allowed for this surface kind |
| `GLINT_SURFACE_CONFLICT` | Fields contradict each other |

## TypeScript types

`packages/types/src/surfaces.ts` (`@glint/types`) is generated by
`glint_surfaces::typescript_module()`: kinds, vocabularies, input and
resolved interfaces, the catalog, limits and error codes. The resolved
interfaces describe the JSON a host gets from serializing a
`SurfaceDefinition`. `cargo test -p glint-surfaces --test typegen` fails on
drift; regenerate with
`GLINT_UPDATE_TYPES=1 cargo test -p glint-surfaces --test typegen`.

## Decisions where the plan is ambiguous

- The plan's illustrative `"position": "center"` for floating surfaces is
  not accepted: `anchor` is used for every placement kind. The
  `full-programmable.json` manifest fixture (modelled on the plan) passes
  `glint-schema` but is refused here with `GLINT_SURFACE_UNKNOWN_FIELD` at
  `/surfaces/launcher/placement/position`, and a test records that.
- The illustrative definition's surface-level `monitor` and
  `requiredCapabilities` are not manifest fields: `monitor` lives in
  `placement`, and surface capabilities are implied by the catalog.
- The plan's capability list names `surface.notification-overlay` and
  `surface.desktop-widget`; the catalog uses `surface.<id>` for every kind
  (`surface.notification`, `surface.desktop`). Widgets are not surfaces.
  The frozen v1 capability registry keeps the catalog names
  ([ADR 0009](../adr/0009-frozen-v1-capability-registry.md)).
- Optional provider capabilities follow each kind's role in the plan's
  surface table. Every catalog capability is in the frozen v1
  [capability registry](../spec/capabilities-v1.md) (`tests/registry.rs`).

## The Linux host (LNX-003, LNX-009, LNX-010)

`glint_linux::surface_host` opens the surfaces of the theme in use as GTK 4
windows with a WebKitGTK 6 page in each. `glint-daemon` has it when it is built
with `--features linux-host`, which needs the development files of GTK 4,
gtk4-layer-shell and WebKitGTK 6.0; without that feature the core runs with no
surfaces, as with `GLINT_SURFACES=off`. It follows the proposed
[ADR 0017](../adr/0017-renderer-and-host-backends.md) and works as the
[Windows host](#the-windows-host-win-003-win-004-win-005-win-008) does: one thread
has all windows, reports `SurfaceEvent`s and never waits for the core.

**What a session gets.** The host asks the compositor, not the name of the desktop:

| Session | `HostMode` | Panels | Reserved edge | Desktop layer |
|---|---|---|---|---|
| Wayland with `zwlr_layer_shell_v1` (Sway, Hyprland, niri, KWin) | `LayerShell` | Layer surfaces | Exclusive zone | Background layer |
| X11 with a window manager that knows EWMH | `X11` | Dock windows | `_NET_WM_STRUT_PARTIAL` | Desktop windows |
| Any other Wayland, GNOME above all | `Window` | Ordinary windows with a title bar | None | Not possible |

In the last case `host.layer-shell`, `host.desktop-layer` and
`host.transparent-overlay` are `unsupported-session` with a text for the user
(`glint doctor` shows it), every window says "Glint" and why it is no panel, and
the default theme's clock stays closed. Glint does not claim to replace GNOME's top
bar or message tray. A GNOME Shell extension could draw real panels. It would be a
separate component with its own version that the user installs; none exists, and
Glint neither installs nor needs one.

Everything that works is `experimental`: no Linux computer has shown it to a person
yet (ADR 0002).

**X11 and privacy.** Every X11 program can see and control every other one. Glint
asks for no more than it needs: the window list has the ID, the application's class,
the workspace, and which window is active or fills the screen. Titles are never
read, and no key or pointer event of another window. The page of a theme gets
workspaces only, and only with the user's consent. Surfaces above other windows have
Glint's mark, but another X11 program could draw the same.

**Workspaces.** On X11 a page that may use `desktop.workspaces.read` and
`desktop.workspaces.switch` sees and changes them. On Wayland there is no such
provider yet.

**When something goes wrong.**

| What | Then |
|---|---|
| A display comes, goes, or changes size or scale | Windows and pages are built again for the displays there are |
| Another X11 program fills the screen | Surfaces hide. Wayland compositors put such a window above layer surfaces themselves |
| Another program's X11 dock has the edge where the surface would be | The surface stays closed and the core says why; two docks at one edge would cover each other. Layer-shell compositors put one below the other |
| A page crashes | As on Windows. A page that hangs is not noticed: nobody asks WebKitGTK about it yet, and there is no recovery shortcut. `glint safe-mode` is the way out |
| Glint is killed | The compositor or X server closes its windows and frees the edges. WebKit's processes end by themselves |
| WebKitGTK is [older than 2.54.3](../security/webview-runtimes.md) | The bundled default theme only |

Tests, all without a screen or a person:

```bash
cargo test -p glint-linux --test layer_host --test gnome     # which session gets what, anywhere
crates/glint-linux/tests/x11-window-managers.sh openbox xfwm4 icewm   # X11_TESTS is the built tests/x11.rs
xvfb-run cargo test -p glint-linux --features gtk --test surface_host -- --ignored
cargo build -p glint-daemon-app --features linux-host
apps/daemon/e2e/linux-surfaces.sh target/debug/glint-daemon out sway   # or gnome, weston, openbox, xfwm4
```

The last one starts the session itself, looks at the panel from the compositor's
side and ends the core with SIGTERM, SIGINT and `kill -9`. The workflow "Native
surface hosts" runs all of them.

### Still to be seen on a real Linux desktop

Build with `cargo build --release -p glint-daemon-app -p glint-cli --features
glint-daemon-app/linux-host`. Write down the distribution, the desktop and its
version, the graphics card and driver, and the versions of GTK, gtk4-layer-shell and
WebKitGTK. Stopping `glint-daemon` with Ctrl+C takes everything away.

| # | Where | What to do | What has to happen |
|---|---|---|---|
| 1 | Sway or Hyprland | Start `target/release/glint-daemon` in a terminal | The default panel is at the top, sharp, and windows start below it |
| 2 | same | Click the panel's Glint button, type, press Escape; open it again and click elsewhere | The launcher has the keyboard and the "Glint" strip, and closes both times |
| 3 | same | Set the scale to 1.25, 1.5 and 2 | Text and lines stay sharp, with no unpainted strip at the edges |
| 4 | same | Plug in a second monitor with another scale, unplug it | The panel follows; nothing stays behind |
| 5 | same | Watch a full-screen video for a minute, then lock the session, sleep and wake | The panel is not over the video or the lock screen, and is back afterwards |
| 6 | same | `kill -9` the core, start it again, press Ctrl+C, start it again, log out and in | Each time the panel is gone and windows fill the screen |
| 7 | KDE Plasma (Wayland) | Steps 1 to 6 beside Plasma's own panel, once at the same edge | Both are visible; Plasma's panel is unchanged afterwards |
| 8 | GNOME (Wayland) | Step 1 | An ordinary window that says why it is no panel. The top bar is unchanged |
| 9 | An X11 session, for example Xfce or Openbox | Steps 1 to 6, and click a workspace number in the panel | As above, and the workspace changes |
| 10 | any | Leave it on for an hour and read `ps -o rss,pcpu` of `glint-daemon` and `WebKitWebProcess` | Write the numbers down. There is no limit yet |

Steps 1 to 7 decide LNX-003, 8 LNX-009, 9 LNX-010.

## The macOS host (MAC-002)

`glint_macos::surface_host` opens the surfaces of the theme in use as borderless
AppKit panels with a WKWebView page in each. `glint-daemon` uses it in a login
session; over SSH, or with `GLINT_SURFACES=off`, it runs without surfaces. It
follows the proposed [ADR 0017](../adr/0017-renderer-and-host-backends.md).

**Threads.** AppKit belongs to the main thread of a process, so
`glint_macos::with_application` keeps that one and gives the core another. Only
plain data crosses: the core sends work to the main queue and waits for the answer,
at most 20 seconds, and the main thread reports `SurfaceEvent`s and never waits for
the core. The windows and pages are in a `thread_local` of the main thread, so no
other thread can touch them. The wallpaper goes the same way (`src/wallpaper.rs`).

**Placement.** macOS lets no program reserve screen space. A panel is therefore an
overlay below the menu bar and the camera housing: the host lays surfaces out in the
visible frame of the display and answers that nothing is reserved. It never touches
the menu bar or the Dock.

| Placement | Window |
|---|---|
| `edge`, `floating` | A panel among the windows, or above them where the [rules](#what-a-theme-may-do-on-the-desktop-srf-005-sec-003) allow it, on every Space |
| `overlay`, `popup` | Above the others, with Glint's mark. It gets the keyboard without making Glint the active application |
| `desktop` | Above the wallpaper, below the icons |

**Readings.** Pages get the clock, the volume and the battery
(`glint_macos::MacosSystem`, [providers](native-providers.md)). There is no provider for
the network, and the page is told so.

**Limits.** All of it is `experimental`. Only the bundled default theme is shown,
because nobody knows yet which macOS version is
[safe enough](../security/webview-runtimes.md) for other people's code. The host does
not report full-screen applications or a locked session: a panel is not on the Space
of a full-screen application, and the lock screen covers everything. WebKit has no public way to make a page
transparent; the host uses `_setDrawsBackground:`, as other applications do, and
the corners stay white if a macOS version drops it.

**When it ends.** SIGTERM, SIGINT and SIGHUP stop the core cleanly, and so does
AppKit's own question at log-out, restart and shutdown: the host passes it on as
SIGTERM and lets macOS wait for the core. A page that crashes starts again as on
Windows. When Glint is killed, the window server removes its windows and WebKit ends
its processes.

```bash
cargo test -p glint-macos --test surface_host     # opens panels for a few seconds
cargo build -p glint-daemon-app
apps/daemon/e2e/macos-surfaces.sh target/debug/glint-daemon out
```

The workflow "Native surface hosts" runs both on a hosted virtual Mac.

### Still to be seen on a real Mac

MAC-006 collects this. Write down the model, the macOS version and the displays.
Stopping `glint-daemon` with Ctrl+C takes everything away.

| # | What to do | What has to happen |
|---|---|---|
| 1 | `cargo build --release -p glint-daemon-app`, then start `target/release/glint-daemon` in Terminal | The default panel is below the menu bar, sharp, and covers neither the menu bar nor the camera housing. No icon in the Dock |
| 2 | Click the panel's Glint button, type, press Escape; open it again and click elsewhere | The launcher has the keyboard and the "Glint" strip, and closes both times. Terminal stays the active application |
| 3 | Change the resolution; plug in a second display, make it the main one, unplug it | The panel follows the main display |
| 4 | Change the Space, open Mission Control, make a video full screen | The panel is on every Space, stays still in Mission Control and is not over the video |
| 5 | Hide the menu bar and the Dock automatically, and undo it | The panel stays at the top of the free area |
| 6 | Lock the screen, sleep and wake | The panel is not on the lock screen and is there once afterwards |
| 7 | `kill -9` the core; start it again and log out | The panel is gone; the log-out is not held up |
| 8 | Leave it on for an hour and read the energy impact in Activity Monitor | Write it down. There is no limit yet |
