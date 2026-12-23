# Native providers and desktop preferences

What each adapter crate reads from its system, and which preferences of the
desktop Glint can change and put back. Everything here is tested on hosted
machines, partly against stand-ins; [what is still due](#still-to-be-seen-by-a-person)
needs a person at a real desktop. No platform is claimed as supported.

## Readings

An adapter implements `glint_system::native::SystemBackend` and `AudioBackend`.
`NativeSystem` puts it behind the event bus of a theme's page: a topic is watched
while somebody subscribes to it, each change is one `Reading`, and a device or
service that goes away is a reading with a typed error. Watches wait for the
system; none polls. The core uses the same calls to say which capabilities are
usable, every 15 s.

| | Linux |
|---|---|
| Volume, read and set | `pactl`, which PulseAudio and PipeWire answer |
| Battery, power source | UPower |
| Network | NetworkManager |
| Bluetooth, media players | BlueZ, MPRIS |
| Applications | not provided |
| Other applications' windows, sleep, shut down | not provided |
| Workspaces | [compositor clients](compositor-workspace-observations.md), not connected |

- **Absent is a state.** A machine without a battery or an output is
  `hardware-unavailable`; a service that does not run, or a tool that is not
  installed, is `temporary-unavailable`; a refusal is `permission-required`.
- **Linux services are asked, not assumed.** `glint-linux` has a small D-Bus
  client (method calls with text arguments, any reply, signals) with limits on
  size and nesting, so Glint takes no D-Bus library. A watch follows a service by
  name, so it goes on when the service or the bus restarts.
- Bluetooth and media players have no topic or method in the SDK
  yet, so a theme cannot reach them.

## Preferences

These are `NativeAdapter`s of the [apply journal](core-runtime.md#applying-a-profile):
the change waits for the user's approval, the value from before is recorded
first, and a failure or a crash puts it back and names what could not be.

| Adapter | Settings | Through |
|---|---|---|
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
- Glint refuses to change a wallpaper that it could not bring back: one whose
  file is gone.

Not there yet: profiles and themes cannot name these preferences (`integrations`
in a manifest is refused until SCH-005, #95), and no command or page offers them.
Callers of `Runtime::apply_profile` can.

## Still to be seen by a person

| Where | What to do |
|---|---|
| GNOME, Plasma, Hyprland (LNX-006) | everything in the Linux column and the three Linux adapters |
