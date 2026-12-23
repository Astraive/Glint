# __TITLE__

A theme for Glint made of finished pages: HTML and CSS, no scripts, no build.

```text
glint theme validate   what is wrong or could be better
glint theme pack       __NAME__.glint, to give to somebody
glint theme import __NAME__.glint
```

- `glint.json` says what the theme is and which surfaces it has.
- `surfaces/` has one page per surface. They share `surfaces/theme.css`.
- `theme/tokens.json` has the colors and sizes; keep the custom properties in
  `theme.css` equal to it.

A page without scripts cannot show the time or react to a click. For that, start
from `glint theme create NAME --template react-basic`.
