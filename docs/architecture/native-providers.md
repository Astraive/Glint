# Native providers and desktop preferences

What each adapter crate reads from its system, and which preferences of the
desktop Glint can change and put back. Everything here is tested on hosted
machines, partly against stand-ins; [what is still due](#still-to-be-seen-by-a-person)
needs a person at a real desktop. No platform is claimed as supported.

## Readings

An adapter implements `glint_system::native::SystemBackend` and `AudioBackend`.
`NativeSystem` puts it behind the event bus of a theme's page (no host opens one
yet, see [below](#not-there-yet)): a topic is watched
while somebody subscribes to it, each change is one `Reading`, and a device or
service that goes away is a reading with a typed error. Watches wait for the
system; none polls. The core uses the same calls to say which capabilities are
usable, every 15 s.

| | Windows | Linux | macOS |
|---|---|---|---|
| Volume, read and set | Core Audio, on COM threads of its own | `pactl`, which PulseAudio and PipeWire answer | Core Audio |
| Battery, power source | `GetSystemPowerStatus`, woken by power setting notifications | UPower | `pmset` |
| Network | connectivity hint; the name only with `NetworkLabel::Granted` | NetworkManager | not provided |
| Bluetooth, media players | not provided | BlueZ, MPRIS | not provided |
| Applications | not provided | not provided | list and start (`open`) |
| Other applications' windows, sleep, shut down | not provided | not provided | System Events, after the user allowed it |
| Workspaces | not provided: no public interface | [compositor clients](compositor-workspace-observations.md), not connected | not provided |

- **Absent is a state.** A machine without a battery or an output is
  `hardware-unavailable`; a service that does not run, or a tool that is not
  installed, is `temporary-unavailable`; a refusal is `permission-required`.
- **Linux services are asked, not assumed.** `glint-linux` has a small D-Bus
  client (method calls with text arguments, any reply, signals) with limits on
  size and nesting, so Glint takes no D-Bus library. A watch follows a service by
  name, so it goes on when the service or the bus restarts.
- **macOS permissions.** A control that needs Automation or Accessibility asks
  `PermissionGate`. Without the permission the capability is
  `permission-required`, which disables the control, and the error names the page
  in System Settings. macOS asks at most once per permission while Glint runs,
  and only when the control is used. Switches that Control Center keeps to
  itself (Wi-Fi, Bluetooth, brightness) are `unsupported-platform`.
- **One that hangs is alone.** The core asks each Linux service in a thread of
  its own and waits 2 s for all of them together. The one that did not answer is
  `temporary-unavailable`, and from then on asked in the background until it is
  quick again; its answers then count one refresh later. The first question may
  start a service that the bus can start, a refresh never does.

## Preferences

These are `NativeAdapter`s of the [apply journal](core-runtime.md#applying-a-profile):
the change waits for the user's approval, the value from before is recorded
first, and a failure or a crash puts it back and names what could not be.

| Adapter | Settings | Through |
|---|---|---|
| `windows.wallpaper` | `wallpaper`, `slideshow` | `IDesktopWallpaper`, per monitor |
| `macos.wallpaper` | `wallpaper` | `NSWorkspace`, per display |
| `linux.wallpaper` | `wallpaper` | GNOME: `gsettings`; Plasma: its scripting interface on D-Bus; other sessions are `unsupported-session` |
| `linux.gtk` | `gtkColorScheme` (`dark`, `light`, `default`), `cursorTheme` | `gsettings`, on GNOME, Hyprland, Sway and Niri |
| `linux.plasma` | `kdeColorScheme`, `kdeGlobalTheme` | Plasma's `plasma-apply-*` tools, on Plasma only |

- A setting is for every display, or for one with `/` and the display's name.
- Every change is read back. Only installed cursor themes, colour schemes and
  global themes can be chosen, a name never becomes an option or a path of a
  tool, and an unknown setting is refused before any tool runs.
- A global theme is applied without `--resetLayout`. Restoring it also brings
  back the user's own colours, cursor and Plasma style; for icons, application
  style, splash screen and window decoration there is no such tool, so they are
  named when they differ.
- On Windows and macOS Glint refuses to change a wallpaper that it could not bring
  back: one whose file is gone, or Windows' own slideshow. Windows Spotlight is not
  recognised: its picture of the moment comes back, not Spotlight.
- On GNOME and Plasma the setting itself comes back as it was, also when it
  names a file that is gone. A GNOME setting that was never changed comes back
  with its default value written down.
- A **slideshow** is `{"everySeconds": 600, "pictures": [...]}` or
  `{"daily": [{"from": "07:00", "picture": "..."}]}`. One thread sleeps until the
  next change. It pauses while the emergency shortcut keeps the surfaces off,
  also through `glint safe-mode`, and while the core is stopped. Another
  wallpaper ends it, and undoing the apply brings the one from before back.
- `slideshows.json` in the data directory remembers each slideshow and the
  wallpaper from before it. A display that is away, or does not take its
  wallpaper back, stays in it and is tried again at the next start of the core,
  also when the user chose another wallpaper for it meanwhile. While the file can
  be neither read nor renamed, Glint changes no wallpaper.

## Not there yet

- Themes get readings on Windows only, through the bridge of their
  [pages](surfaces.md#the-windows-host-win-003-win-004-win-005-win-008). On Linux
  and macOS `NativeSystem` is used by tests only until a host opens a page there.
- Bluetooth, media players, applications and windows have no topic or method in
  the SDK either.
- Profiles and themes cannot name these preferences (`integrations` in a manifest
  is refused until SCH-005, #95), and no command or page offers them. Callers of
  `Runtime::apply_profile` can.
- Nobody can end the slideshows as such: `SlideshowControl::stop`, which brings
  every wallpaper from before back, has no command or page yet.

## Still to be seen by a person

| Where | What to do |
|---|---|
| Windows 11 (WIN-006) | `cargo test -p glint-windows --test audio -- --include-ignored --nocapture`; unplug or disable the output when it says so |
| Windows 11 (WIN-002, WIN-014) | with two monitors: `cargo test -p glint-windows --test wallpaper -- --nocapture --test-threads=1`, and look at both |
| Windows 11 laptop (WIN-007) | `cargo test -p glint-windows --test power_network -- --nocapture`, on battery and on mains |
| Windows 11 (WIN-013) | step 12 of the [list for the Windows host](surfaces.md#still-to-be-seen-on-a-real-windows-11-desktop) |
| GNOME, Plasma, Hyprland (LNX-006) | everything in the Linux column and the three Linux adapters |
| A Mac (MAC-006) | everything in the macOS column, dynamic and per-Space wallpapers, and the permission questions |
