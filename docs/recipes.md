# Recipes for theme creators

Each recipe is one problem, a short answer and a place in an
[example](../examples/README.md) where it is done. The examples are built,
checked, packed, imported and photographed in CI, so what you read here compiles.

> **Pre-release.** The SDK and every name are *proposed*. No version shows a
> theme on the desktop yet: what is said here about a system is what its
> capability map and Glint's rules say, not something that was seen there. The
> [SDK reference](../packages/sdk/API.md) has every call; `createMockHost` lets
> you try each state without the hardware.

## Several monitors

A theme says *which kind* of monitor a surface is for: `primary`, `active` (where
the user is working) or `all`. It cannot name a certain monitor; the user does
that in a profile.

```json
"placement": { "kind": "edge", "anchor": "top", "monitor": "all", "height": 36 }
```

Monitors have different widths, so let the page adapt with CSS and not with a
fixed size. Example: [`glint.json`](../examples/react-theme/glint.json) and the
media query in [`panel.css`](../examples/react-theme/src/panel/panel.css).

## A computer without sound

Without an output device the volume is not 0, it is missing. `useAudio()` then
has the state `unavailable` and no `value`, so TypeScript makes you decide.
Leave the reading out of the panel, and say in the control center why there is no
slider. When headphones are plugged in, the hook changes by itself.

Example: `Readings` in [the panel](../examples/react-theme/src/panel/main.tsx),
`Volume` in [the control center](../examples/react-theme/src/control-center/main.tsx).

## When something is not offered or not allowed

Every reading has the same five states. "This computer offers no volume" and "You
have not allowed it" are different sentences: only the second one is up to the
user. Do not ask again and again, and never show a made-up value.

List what you can do without as `optionalCapabilities`. A theme with a
`requiredCapabilities` that is missing cannot be used at all.

Example: [`reading.tsx`](../examples/react-theme/src/shared/reading.tsx), one
function that every control uses.

## A widget of your own

A surface that Glint does not know is called `custom:` and an ID of yours. It has
to say where it goes and whether it takes the keyboard:

```json
"custom:example.mercury.clock": {
  "entry": "dist/clock/index.html",
  "placement": { "kind": "floating", "anchor": "top-right", "width": 240, "height": 240, "margin": 32 },
  "behavior": { "focus": "none" }
}
```

Example: the whole [widget](../examples/widget/README.md).

## Readings of the system

Themes can read the time, volume, battery, network state and workspaces.
Processor load, memory and temperature are **not offered**, and there is no way
round it: a page cannot start a program or read a file. Each topic you use is one
capability the user sees, so read only what you show.

Example: `Readings` in [the panel](../examples/react-theme/src/panel/main.tsx),
`Power` and `Connection` in
[the control center](../examples/react-theme/src/control-center/main.tsx).

## Animations

- Put motion into `@media (prefers-reduced-motion: no-preference)`, or use the
  `--glint-motion-…` durations, which are 0 for people who asked for less motion.
- Move `transform`, `opacity` or a registered custom property. Do not animate
  sizes and positions.
- Let it end. A clock is on the desktop all day, and an endless animation keeps
  the graphics card awake for as long.

Example: `.ring` in [`clock.css`](../examples/widget/src/clock/clock.css). Its
light sways once and then rests at the minute hand.

## A font in the package

Nothing is loaded from the network, so a font has to be in the package. Put the
file beside the CSS and name it with a relative `url()`; the build copies it to
`dist/` and the page may load it from there. WOFF2 is the smallest. Name a
fallback, and use only fonts whose licence lets you pass them on.

Example: `@font-face` in [`clock.css`](../examples/widget/src/clock/clock.css). The
digits were [drawn for it](../examples/widget/src/clock/make-font.py).

## Other languages

Take the language from `useThemeContext()`. `Intl`, which is behind
`toLocaleTimeString` and `toLocaleDateString`, knows dates and numbers in all of
them; only your own words need a table. Set `lang` so that a screen reader
pronounces them, and leave room: German words are long.

Example: [`words.ts`](../examples/widget/src/clock/words.ts) and
[`main.tsx`](../examples/widget/src/clock/main.tsx). The packaged font has Latin
digits only, so the time asks for them with `numberingSystem: "latn"`.

## A theme without Git

A theme is a folder and a package is a file. You need neither Git nor an account:

```sh
glint theme validate examples/declarative-theme --strict
glint theme pack -o graphite.glint examples/declarative-theme
glint theme import ./graphite.glint
```

Keep the `.glint` of each version you give away. More in
[Publish a theme](publishing.md). Example: [Graphite](../examples/declarative-theme/README.md),
which needs no build either.

## A panel that other windows make room for (Windows)

`reserveWorkArea` asks for that. On Windows it becomes an app bar, the way the
taskbar works; it is meant for the edge of a screen only:

```json
"placement": { "kind": "edge", "anchor": "top", "height": 36 },
"behavior": { "reserveWorkArea": true }
```

The taskbar stays: a theme cannot hide it. Keep the height fixed, because other
windows move whenever it changes. Example: `panel` in
[`glint.json`](../examples/react-theme/glint.json).

## Workspaces on Hyprland

`useWorkspaces()` gives the number of workspaces and the active one on Hyprland,
Sway and Niri. Windows and macOS offer programs no such thing, so there the state
is `unavailable`. Do not ask which compositor it is: ask whether there are
workspaces, and leave them out if not. Their names and windows are never given
to a theme.

Example: `Workspaces` in [the panel](../examples/react-theme/src/panel/main.tsx).

## A launcher that also works on a Mac

macOS keeps its menu bar and its Dock, and a theme cannot replace them. So do not
make the panel the only way to anything, and let the launcher float in the
middle, away from the top edge:

```json
"placement": { "kind": "floating", "anchor": "center", "monitor": "active", "width": 520, "height": 320 }
```

Offer only actions that work now, and close with Escape. A theme cannot start
programs on any system yet; a launcher that pretends to is worse than none.

Example: [the launcher](../examples/react-theme/src/launcher/main.tsx).
