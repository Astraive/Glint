// GENERATED FILE - DO NOT EDIT.
// Source: schemas/glint-tokens-v1.schema.json (PROPOSED format).
// Regenerate: corepack pnpm@10.18.0 --filter @glint/theme-schema generate
// CI fails when this file differs from the generator output.

/** The colour schemes a theme may define. */
export const COLOR_SCHEMES = ["dark", "light"] as const;

/** Every colour token, in contract order. */
export const COLOR_TOKENS = [
  "background.default",
  "background.subtle",
  "surface.default",
  "surface.raised",
  "surface.overlay",
  "text.primary",
  "text.secondary",
  "text.muted",
  "text.on-accent",
  "border.subtle",
  "border.default",
  "accent.default",
  "accent.subtle",
  "focus.ring",
  "status.success.fill",
  "status.success.on-fill",
  "status.success.text",
  "status.warning.fill",
  "status.warning.on-fill",
  "status.warning.text",
  "status.danger.fill",
  "status.danger.on-fill",
  "status.danger.text",
  "status.info.fill",
  "status.info.on-fill",
  "status.info.text",
] as const;

/** The colour tokens a file may leave out, with the token that stands in for each. */
export const COLOR_FALLBACKS = {
  "status.success.fill": "accent.default",
  "status.success.on-fill": "text.on-accent",
  "status.success.text": "text.primary",
  "status.warning.fill": "accent.default",
  "status.warning.on-fill": "text.on-accent",
  "status.warning.text": "text.primary",
  "status.danger.fill": "accent.default",
  "status.danger.on-fill": "text.on-accent",
  "status.danger.text": "text.primary",
  "status.info.fill": "accent.default",
  "status.info.on-fill": "text.on-accent",
  "status.info.text": "text.primary",
} as const satisfies { [name in ColorTokenName]?: ColorTokenName };

/** Every other token, in contract order, with its value grammar. */
export const VALUE_TOKENS = {
  "font.family.base": "fontFamily",
  "font.family.mono": "fontFamily",
  "font.size.small": "dimension",
  "font.size.base": "dimension",
  "font.size.large": "dimension",
  "font.weight.regular": "fontWeight",
  "font.weight.strong": "fontWeight",
  "font.line-height.base": "number",
  "space.xs": "dimension",
  "space.sm": "dimension",
  "space.md": "dimension",
  "space.lg": "dimension",
  "space.xl": "dimension",
  "radius.sm": "dimension",
  "radius.md": "dimension",
  "radius.lg": "dimension",
  "border.width": "dimension",
  "focus.width": "dimension",
  "focus.offset": "dimension",
  "elevation.low": "shadow",
  "elevation.medium": "shadow",
  "elevation.high": "shadow",
  "motion.duration.fast": "duration",
  "motion.duration.normal": "duration",
  "motion.duration.slow": "duration",
  "motion.easing.standard": "easing",
  "motion.easing.emphasized": "easing",
  "panel.height": "dimension",
} as const;

export type ColorScheme = (typeof COLOR_SCHEMES)[number];
export type ColorTokenName = (typeof COLOR_TOKENS)[number];
export type ValueTokenName = keyof typeof VALUE_TOKENS;
export type TokenName = ColorTokenName | ValueTokenName;

/** The colours of one scheme (hexadecimal). */
export interface ColorTokens {
  /** Window or desktop backdrop behind surfaces. */
  "background.default": string;
  /** Quiet variation of the backdrop (wells, zebra rows). */
  "background.subtle": string;
  /** Base surface such as a panel or dock. */
  "surface.default": string;
  /** Surface above the base: cards, menus, hovered controls. */
  "surface.raised": string;
  /** Surface above everything else: dialogs, popovers. */
  "surface.overlay": string;
  /** Main text and icons. */
  "text.primary": string;
  /** Supporting text. */
  "text.secondary": string;
  /** De-emphasised metadata; still readable (4.5:1). */
  "text.muted": string;
  /** Text and icons drawn on accent.default. */
  "text.on-accent": string;
  /** Hairline separators. */
  "border.subtle": string;
  /** Control and surface outlines. */
  "border.default": string;
  /** Emphasis colour for selected or primary controls. */
  "accent.default": string;
  /** Low-emphasis accent fill (selection backgrounds). */
  "accent.subtle": string;
  /** Keyboard focus indicator (3:1 against surfaces). */
  "focus.ring": string;
  /** Background of a badge or button that says that something worked. */
  "status.success.fill"?: string;
  /** Text and icons drawn on status.success.fill. */
  "status.success.on-fill"?: string;
  /** Text and icons on a surface that say that something worked. */
  "status.success.text"?: string;
  /** Background of a badge or button that says that something needs attention soon. */
  "status.warning.fill"?: string;
  /** Text and icons drawn on status.warning.fill. */
  "status.warning.on-fill"?: string;
  /** Text and icons on a surface that say that something needs attention soon. */
  "status.warning.text"?: string;
  /** Background of a badge or button that says that something failed or cannot be undone. */
  "status.danger.fill"?: string;
  /** Text and icons drawn on status.danger.fill. */
  "status.danger.on-fill"?: string;
  /** Text and icons on a surface that say that something failed or cannot be undone. */
  "status.danger.text"?: string;
  /** Background of a badge or button that says that there is something to know. */
  "status.info.fill"?: string;
  /** Text and icons drawn on status.info.fill. */
  "status.info.on-fill"?: string;
  /** Text and icons on a surface that say that there is something to know. */
  "status.info.text"?: string;
}

/** The tokens that do not vary by colour scheme. */
export interface ValueTokens {
  /** UI font stack (system fonts only). */
  "font.family.base": string;
  /** Monospace font stack. */
  "font.family.mono": string;
  /** Small text size. */
  "font.size.small": string;
  /** Body text size. */
  "font.size.base": string;
  /** Large text size. */
  "font.size.large": string;
  /** Regular text weight. */
  "font.weight.regular": number;
  /** Emphasised text weight. */
  "font.weight.strong": number;
  /** Unitless body line height. */
  "font.line-height.base": number;
  /** Smallest gap. */
  "space.xs": string;
  /** Small gap. */
  "space.sm": string;
  /** Medium gap. */
  "space.md": string;
  /** Large gap. */
  "space.lg": string;
  /** Largest gap. */
  "space.xl": string;
  /** Small corner radius. */
  "radius.sm": string;
  /** Medium corner radius. */
  "radius.md": string;
  /** Large corner radius. */
  "radius.lg": string;
  /** Width of default borders. */
  "border.width": string;
  /** Width of the focus ring. */
  "focus.width": string;
  /** Gap between a control and its focus ring. */
  "focus.offset": string;
  /** Shadow of raised surfaces. */
  "elevation.low": string;
  /** Shadow of menus and popovers. */
  "elevation.medium": string;
  /** Shadow of dialogs. */
  "elevation.high": string;
  /** Micro-interactions. Zero under reduced motion. */
  "motion.duration.fast": string;
  /** Standard transitions. Zero under reduced motion. */
  "motion.duration.normal": string;
  /** Large transitions. Zero under reduced motion. */
  "motion.duration.slow": string;
  /** Default easing. */
  "motion.easing.standard": string;
  /** Easing for entrances and attention. */
  "motion.easing.emphasized": string;
  /** Height of the top panel. */
  "panel.height": string;
}

/** Values for the closed registry of semantic design tokens. Names describe roles (background.default, text.primary, focus.ring, panel.height), never brand colours. Colour tokens are per scheme (dark and/or light, each complete but for the optional status colours, which fall back to the token in x-glint-fallback); all other tokens are scheme independent and required. */
export interface TokensFile {
  /** Editor hint only; Glint never dereferences it. */
  $schema?: string;
  /** Free text for authors; ignored. */
  $comment?: string;
  /** Tokens format version. */
  schemaVersion: 1;
  /** At least one scheme. */
  colorSchemes: { [scheme in ColorScheme]?: ColorTokens };
  tokens: ValueTokens;
}
