# Glint Default theme

The bundled theme (THM-001, THM-002), package ID `official.default`. Glint
uses it when no other theme is installed, when `glint-library` or the network
is unavailable, in safe mode, and when a surface of another theme breaks. It is
a normal `.glint` package: the same `glint-package` reader that checks
third-party themes validates it
(`cargo test -p glint-package --test default_theme`), and it uses only what
`@glint/sdk` gives every theme.

| Surface | What it has |
|---|---|
| `panel` | Launcher button, workspaces, clock, volume, network, battery, control center button |
| `launcher` | A search over what works now: levels, workspaces and the other surfaces |
| `control-center` | Volume, network and battery |
| `notification` | Messages about what Glint sees: a low, full or charging battery, and a lost or returned connection |
| `volume-osd`, `brightness-osd` | The level, for a moment after it was changed in Glint |
| `calendar` | The month, from the host's clock. The panel's time opens it |
| `dock` | What Glint can open here |
| `workspace-switcher` | The workspaces, with the arrow keys |
| `power-menu` | Sleep, restart and shut down, each with a question first |
| `custom:official.default.clock` | A clock on the desktop |

| Path | Purpose |
|---|---|
| `glint.json` | Manifest, *proposed* v1 format. Every capability is optional, so the theme starts everywhere |
| `theme/tokens.json` | Design tokens for the dark and the light color scheme |
| `src/` | The sources: React on `@glint/sdk` |
| `dist/` | What `src/` builds into, and what the package holds. It is in Git because the `glint` binary embeds the theme and is built without Node.js |
| `test/` | The built pages in a real browser with a mock host: rendering, keyboard, Escape, focus and axe-core. `surfaces`: panel, launcher, control center and clock; `transient`: messages, levels, calendar and status colors; `power-dock`: dock, workspaces and power |
| `assets/preview.svg` | Picture for theme lists |

Something that the system does not offer is left out or named, never drawn with
an invented value.

- **Messages are not the notifications of the system.** Glint cannot see those,
  and does not replace the notification center. A message has nothing to press,
  never takes the focus and leaves after five seconds. Its state has a sign and a
  word besides its color ([ADR 0019](../../docs/adr/0019-optional-status-tokens.md)).
- **No second level display.** For the keys of the keyboard Windows, macOS, GNOME
  and KDE show their own. So Glint's appear only for changes made in Glint, which
  its surfaces tell each other on the theme channel `level`. On a compositor
  without a display of its own, the keys show nothing.
- **The dock floats** beside the system's taskbar or dock. It reserves no space,
  hides nothing, and lists no windows, because no system tells Glint about them.
- **A power action needs three things:** the system offers it, the user allowed the
  theme to do it, and the question is answered with the button that names it. The
  focus is on "Cancel" first.

```text
pnpm --filter @glint/theme-default build         # after a change in src/, theme/ or packages/sdk
pnpm --filter @glint/theme-default build:check   # CI: is dist/ up to date?
pnpm --filter @glint/theme-default test          # needs Chrome or Edge
```

`build:check` prints the new files into its log when they differ, for somebody
who cannot build here.

The files outside `dist/scripts` were written by hand for this repository, under
the MIT license in [LICENSE](LICENSE), Copyright (c) 2026 Astraive. The scripts
also contain React; `dist/THIRD-PARTY.txt` has its license. There are no
third-party fonts, images, icons or trademarks, and no personal data.
