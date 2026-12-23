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
| `launcher` | A search over what works now: workspaces and the other surfaces |
| `control-center` | Volume, network and battery |
| `custom:official.default.clock` | A clock on the desktop |

| Path | Purpose |
|---|---|
| `glint.json` | Manifest, *proposed* v1 format. Every capability is optional, so the theme starts everywhere |
| `theme/tokens.json` | Design tokens for the dark and the light color scheme |
| `src/` | The sources: React on `@glint/sdk` |
| `dist/` | What `src/` builds into, and what the package holds. It is in Git because the `glint` binary embeds the theme and is built without Node.js |
| `test/` | The built pages in a real browser with a mock host: rendering, keyboard, Escape, focus and axe-core |
| `assets/preview.svg` | Picture for theme lists |

Something that the system does not offer is left out or named, never drawn with
an invented value.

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
