# Theme manifest and surface preflight

Use the two exports from `@glint/theme-schema` for different checks:

- **`validateThemeManifest(text)`** checks the manifest schema. It preserves the
  placement and behavior objects as raw data for compatibility with SCH-002.
- **`validateThemeManifestWithSurfaces(text)`** checks the entire manifest first,
  then resolves each surface in key order. On success it returns the manifest,
  the schema warnings, and the ordered array of resolved surfaces (including
  defaults and implied capabilities). On failure it returns the first error
  with a stable code and JSON Pointer. Pass the original JSON text rather than
  parsing and reserializing it: `640.0` and `640` have different validity as sizes.

Both checks are content-only. They do not verify package files or hashes, open
entry documents, run scripts, grant capabilities, or establish that a platform
can display a surface. The Rust package validator already runs the Rust surface
checks for `glint theme validate`. The TypeScript preflight is available for
creator tooling. It is not wired into a dev server; the dev server itself
is tracked in [#228](https://github.com/Astraive/Glint/issues/228).

The Rust and TypeScript validators run the same surface fixture corpus in
repository CI. See [package fixtures](../../tests/package-fixtures/README.md).
