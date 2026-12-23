# __TITLE__

A theme for Glint.

```text
npm install            once; no account needed
glint theme build      src/ becomes dist/
glint theme validate   what is wrong or could be better
glint theme pack       __NAME__.glint, to give to somebody
glint theme import __NAME__.glint
```

- `glint.json` says what the theme is, which surfaces it has and which
  capabilities it uses. A capability that is not listed there never works.
- `src/<surface>/index.html` is the page of a surface.
- `theme/tokens.json` has the colors and sizes. CSS gets them as `--glint-…`
  from `virtual:glint/tokens.css`.
- `vendor/` is the Glint SDK and its build tool. They are not on npm yet. Update
  them by creating a new theme with a newer Glint and copying the folder.

`dist/` and the package hold everything the theme needs. Nothing is loaded from
the network when it runs.
