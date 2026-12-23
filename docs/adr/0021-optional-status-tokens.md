# ADR 0021: Optional status colours in the token contract

- **Status:** Proposed
- **Date:** 2026-12-23
- **Ticket:** [THM-007](https://github.com/Astraive/Glint/issues/242)
- **Supersedes:** none
- **Superseded by:** none
- **Plan label affected:** none
- **Plan sections affected:** [Style system versus platform style](../plan/01-product/brand-and-design-language.md#style-system-versus-platform-style)

## Context

Notifications and level displays have to say that something worked, needs
attention, failed or is only for information. The token contract had no colour
for that, so a surface could only make up its own. The registry is closed and
complete: a new required token would make every existing theme invalid.

Glint's brand avoids green and has no hue at all. The usual green, amber and red
are therefore not available to the default theme, and they would not be enough
for somebody who cannot tell them apart.

## Decision

1. The contract gets twelve colours: `status.success`, `status.warning`,
   `status.danger` and `status.info`, each with `fill`, `on-fill` (what is drawn
   on it) and `text` (readable on every surface). They are held to the contrast
   of text, 4.5:1.
2. They are the only **optional** tokens. When a scheme leaves one out, the
   theme's own `accent.default`, `text.on-accent` or `text.primary` takes its
   place. Those already meet the contrast that is asked, so an old theme stays
   valid and readable, and no colour of another palette appears in it.
3. They are theme tokens and never brand colours. The default theme gives them
   neutral values that differ in brightness. A theme may use any hue.
4. A colour never says a state alone. A surface also names it and gives it a mark
   of its own shape.

## Alternatives

- **Required tokens in `tokens.json` v2.** Every theme would have to be changed
  for something most do not show.
- **The default theme's colours as stand-ins.** They need not be readable on
  another theme's surfaces.
- **Green, amber and red in the default theme.** Against the brand, and still
  not enough on its own.

## Consequences

- `tokens.json` stays at version 1. A Glint from before this change refuses a
  file that has these names (`GLINT_TOKENS_UNKNOWN_TOKEN`), because the registry
  is closed on purpose. The format is a proposal and has not been released.
- `TOKEN_REGISTRY`, the JSON Schema (`x-glint-fallback`), the generated
  TypeScript, `glint theme build` and the profile resolver know the same rule.
  A profile may override each of the twelve.

## Migration

None is needed. A theme that wants its own status colours adds them to each
scheme and then needs a Glint that knows them.

## Evidence

`crates/glint-schema/tests/tokens_status.rs`, the shared corpus in
`tests/package-fixtures/tokens/cases.json`, and
`themes/default/test/transient.test.mjs`.
