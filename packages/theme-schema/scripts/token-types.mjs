// Render src/generated/tokens.ts from schemas/glint-tokens-v1.schema.json: the
// token types, and the token names with their value grammar that src/tokens.ts
// checks at run time. The schema's token lists equal the Rust registry
// (crates/glint-schema/tests/tokens.rs), so there is one source for both.
// Needs no dependency: the schema is two flat lists of described properties.

const BANNER = `// GENERATED FILE - DO NOT EDIT.
// Source: schemas/glint-tokens-v1.schema.json (PROPOSED format).
// Regenerate: corepack pnpm@10.18.0 --filter @glint/theme-schema generate
// CI fails when this file differs from the generator output.
`;

/** The `$defs` name a token property refers to, e.g. `dimension`. */
function kindOf(name, property, defs) {
  const kind = /^#\/\$defs\/(\w+)$/.exec(property.$ref ?? "")?.[1];
  if (kind === undefined || !(kind in defs)) throw new Error(`token ${name} has no value definition`);
  return kind;
}

/** `[name, stand-in]` of every token a file may leave out; the others are required. */
function fallbacks(section) {
  return Object.entries(section.properties)
    .filter(([name]) => !section.required.includes(name))
    .map(([name, property]) => {
      const other = property["x-glint-fallback"];
      if (!section.required.includes(other)) throw new Error(`token ${name} is optional and has no fallback`);
      return [name, other];
    });
}

/** `properties` as documented interface members. */
function members(section, typeOf) {
  return Object.entries(section.properties)
    .map(([name, property]) => {
      const mark = section.required.includes(name) ? "" : "?";
      return `  /** ${property.description} */\n  ${JSON.stringify(name)}${mark}: ${typeOf(name, property)};\n`;
    })
    .join("");
}

export function renderTokenTypes(schema) {
  const defs = schema.$defs;
  const colors = defs.colorScheme;
  const { colorSchemes, tokens } = schema.properties;
  const schemes = Object.keys(colorSchemes.properties);
  const typeOf = (name, property) =>
    ({ string: "string", integer: "number", number: "number" })[defs[kindOf(name, property, defs)].type];
  if (fallbacks(tokens).length > 0) throw new Error("only colours can be optional");
  const list = (names) => names.map((name) => `  ${JSON.stringify(name)},\n`).join("");
  const kinds = Object.entries(tokens.properties)
    .map(([name, property]) => `  ${JSON.stringify(name)}: ${JSON.stringify(kindOf(name, property, defs))},\n`)
    .join("");

  return `${BANNER}
/** The colour schemes a theme may define. */
export const COLOR_SCHEMES = [${schemes.map((name) => JSON.stringify(name)).join(", ")}] as const;

/** Every colour token, in contract order. */
export const COLOR_TOKENS = [
${list(Object.keys(colors.properties))}] as const;

/** The colour tokens a file may leave out, with the token that stands in for each. */
export const COLOR_FALLBACKS = {
${fallbacks(colors).map(([name, other]) => `  ${JSON.stringify(name)}: ${JSON.stringify(other)},\n`).join("")}} as const satisfies { [name in ColorTokenName]?: ColorTokenName };

/** Every other token, in contract order, with its value grammar. */
export const VALUE_TOKENS = {
${kinds}} as const;

export type ColorScheme = (typeof COLOR_SCHEMES)[number];
export type ColorTokenName = (typeof COLOR_TOKENS)[number];
export type ValueTokenName = keyof typeof VALUE_TOKENS;
export type TokenName = ColorTokenName | ValueTokenName;

/** The colours of one scheme (hexadecimal). */
export interface ColorTokens {
${members(colors, typeOf)}}

/** The tokens that do not vary by colour scheme. */
export interface ValueTokens {
${members(tokens, typeOf)}}

/** ${schema.description} */
export interface TokensFile {
  /** ${schema.properties.$schema.description} */
  $schema?: string;
  /** ${schema.properties.$comment.description} */
  $comment?: string;
  /** ${schema.properties.schemaVersion.description} */
  schemaVersion: ${schema.properties.schemaVersion.const};
  /** At least one scheme. */
  colorSchemes: { [scheme in ColorScheme]?: ColorTokens };
  tokens: ValueTokens;
}
`;
}
