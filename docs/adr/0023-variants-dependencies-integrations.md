# ADR 0023: Variants, dependencies and integration intents of a theme

- **Status:** Proposed
- **Date:** 2026-12-23
- **Ticket:** [SCH-005](https://github.com/Astraive/Glint/issues/95)
- **Supersedes:** none
- **Superseded by:** none
- **Plan label affected:** none
- **Plan sections affected:** [Manifest and `.glint` package](../plan/04-themes/manifest-and-glint-package-spec.md)

## Context

A theme has to look different on another system, in a light room or for somebody
who needs more contrast. It may use a set of icons that others use too, and it
may want the wallpaper or the colour scheme of the system to go with it. Each of
these could become a way around the permission review: a variant that asks for
more, a dependency that brings code, a setting that ends in a command line.

## Decision

1. **`variants`** has eight closed names, applied in this order: `windows`,
   `linux`, `macos`, `light`, `dark`, `compact`, `high-contrast`,
   `reduce-motion`. What the user needs to read and use the desktop comes last
   and wins. A variant holds only `tokens` (values of the token contract),
   `assets` (another file for an asset the theme has) and
   `surfaces.<id>.placement` (keys for a surface the theme has).
2. **A variant cannot add a permission.** Capabilities, a surface that the theme
   does not declare and `placement.kind` (an overlay needs consent, SRF-005) are
   refused with their own code, `GLINT_MANIFEST_VARIANT_ESCALATES`. What the user
   reviews at installation is therefore true for every variant. Entry documents
   and behaviour cannot change either; those are unknown fields.
3. Every variant's placement is laid over the theme's own and checked by the rules
   for surfaces, and every file it names must be in the package. A host checks a
   combination of variants when it applies it.
4. **`dependencies`** maps package IDs to version ranges. Only packages of assets
   can be depended on; nothing is imported from another package's code. The
   minimum of the SDK stays in `compatibility.sdk`. `resolve_dependencies` picks
   the newest version that fits and tells a missing package, a version that does
   not fit, a circle and a package that holds code apart. The installer refuses a
   theme whose dependencies are not met, before anything is stored. Version 1 has
   no package kind for assets yet, so today a theme with a dependency cannot be
   installed.
5. **`integrations`** holds, per system, wishes about settings: `wallpaper` (the
   name of one of the theme's own assets), and on Linux `gtkColorScheme` and
   `kdeColorScheme`. They are data. Nothing applies them yet, and an adapter that
   does so has to ask and to use the system's interface, never a shell.
6. **Unknown integrations are ignored with a diagnostic**
   (`GLINT_MANIFEST_WARN_UNKNOWN_INTEGRATION`), because a newer theme stays usable
   without one, and nothing depends on it. They are dropped by the parser, so no
   later step can see or forward them. A known setting with a bad value is an
   error.

## Alternatives

- **A free-form patch of the manifest per variant.** It could change any field,
  so each would need its own rule against escalation.
- **Any name for a variant.** A host would not know when to apply it.
- **Refusing unknown integrations.** The maintainer's review on the ticket
  (2026-12-10) asks for this, so accepting this record means deciding against it. For
  it speaks that a misspelt name is found at once; with a diagnostic the author
  still sees it, in `glint theme validate`. Against it speaks that every new
  integration would shut the theme out of older hosts, for a wish that can go
  unheard. Changing the rule means turning one warning into an error in both
  parsers; the shared fixture `valid/integrations-unknown.json` moves to `invalid`.
- **Installing missing dependencies without asking.** The user reviewed one
  package, not several.

## Consequences

- `schemaVersion` stays 1. A Glint from before this change refuses a manifest with
  one of the three sections (`GLINT_MANIFEST_UNKNOWN_FIELD`), which is the rule for
  new sections. The format is a proposal and has not been released.
- Choosing and applying variants belongs to the profile resolver (PRF-008) and
  reading the preferences of the system to A11Y-004. Both are open.

## Migration

None is needed.

## Evidence

- `tests/package-fixtures/manifests` and `tests/package-fixtures/surfaces/variants.json`,
  run by the Rust parser and by `@glint/theme-schema`.
- `crates/glint-schema/tests/variants.rs`, and
  `a_theme_with_an_unmet_dependency_is_not_installed` in `glint-installer`.
