# Mercury

One widget: a clock that floats on the desktop. It shows how to bring a surface
that Glint does not know, a font, a language and an animation. In this
repository, after `pnpm install`:

```text
pnpm --filter @glint/example-widget build
glint theme validate examples/widget --strict
glint theme pack examples/widget -o mercury.glint
glint theme import mercury.glint
glint theme use example.mercury
```

The digits are a font made for this example. `src/clock/make-font.py` draws it
from a few numbers and writes `mercury-digits.woff2`, 632 bytes. Bring only
fonts whose licence lets you pass them on.

| System | What to expect |
|---|---|
| Windows | The clock in the upper right corner of the primary monitor |
| Hyprland, Sway, Niri, Plasma | The same, on compositors with layer-shell |
| GNOME | A window, because GNOME has no layer-shell |
| macOS | A floating panel below the menu bar |

The clock takes no focus and no clicks. The battery line is there only on a
computer that has one and if the user allowed it.
