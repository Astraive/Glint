# Theme manifest, surface and design token preflight

Use the exports from `@glint/theme-schema` for different checks:

- **`validateThemeManifest(text)`** checks the manifest schema. It preserves the
  placement and behavior objects as raw data for compatibility with SCH-002.
- **`validateThemeManifestWithSurfaces(text)`** checks the entire manifest first,
  then resolves each surface in key order. On success it returns the manifest,
  the schema warnings, and the ordered array of resolved surfaces (including
  defaults and implied capabilities). On failure it returns the first error
  with a stable code and JSON Pointer. Pass the original JSON text rather than
  parsing and reserializing it: `640.0` and `640` have different validity as sizes.
- **`validateTokens(text)`** checks the text of a theme's tokens file. On failure
  it returns every missing token and every contrast problem, as
  `glint theme validate` does; `TokensFile` is the type of a valid file.

`src/generated/` holds the types generated from the JSON Schemas; CI fails when
they are out of date.

The checks are content-only. They do not verify package files or hashes, open
entry documents, run scripts, grant capabilities, or establish that a platform
can display a surface. The Rust package validator already runs the Rust surface
checks for `glint theme validate`. The TypeScript preflight is available for
creator tooling. It is not wired into a dev server; the dev server itself
is tracked in [#228](https://github.com/Astraive/Glint/issues/228).

The Rust and TypeScript validators run the same manifest, surface and token
fixture corpora in repository CI. See [package fixtures](../../tests/package-fixtures/README.md).
