# Graphite

A theme made of finished pages: HTML and CSS, no scripts, no build. From here, or
from a copy of this folder anywhere:

```text
glint theme validate --strict
glint theme pack
glint theme import graphite.glint
glint theme use example.graphite
```

`glint.json` says what the theme is and which surfaces it has, `surfaces/` holds
one page for each, `theme/tokens.json` the colours and sizes.

| System | What to expect |
|---|---|
| Windows | A 40 px panel at the top and a launcher in the middle |
| Linux | The same on Wayland compositors with layer-shell (Hyprland, Sway, Niri, Plasma). GNOME has none, so there is no panel |
| macOS | The panel would sit below the menu bar, which no program can replace |

A theme that has no page for a surface leaves it to Glint's default theme.
