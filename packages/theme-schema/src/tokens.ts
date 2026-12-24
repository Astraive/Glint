// Hand-written mirror of crates/glint-schema/src/tokens.rs (the authority).
// Token names and value grammars come from the generated table; every check
// runs in the same order with the same codes and JSON Pointers. The shared
// corpus is tests/package-fixtures/tokens/cases.json.

import { type Diagnostic, type ErrorCode, ManifestRejection } from "./codes.ts";
import {
  COLOR_FALLBACKS,
  COLOR_SCHEMES,
  COLOR_TOKENS,
  VALUE_TOKENS,
  type ColorScheme,
  type ColorTokenName,
  type TokenName,
  type ValueTokenName,
} from "./generated/tokens.ts";
import { asciiLower, byteLength, child, compareUtf8 } from "./json-helpers.ts";
import { parseStrictJson, type JsonObject, type JsonValue } from "./strict-json.ts";

/** Largest accepted tokens file, in UTF-8 bytes (256 KiB). */
export const MAX_TOKENS_BYTES = 256 * 1024;
/** The only `schemaVersion` understood. */
export const SUPPORTED_TOKENS_SCHEMA_VERSION = 1;

/** Every tokens error code, in the Rust declaration order. */
export const TOKEN_ERROR_CODES = [
  "GLINT_TOKENS_INVALID_JSON",
  "GLINT_TOKENS_TOO_LARGE",
  "GLINT_TOKENS_DUPLICATE_KEY",
  "GLINT_TOKENS_NOT_AN_OBJECT",
  "GLINT_TOKENS_MISSING_SCHEMA_VERSION",
  "GLINT_TOKENS_UNSUPPORTED_SCHEMA_VERSION",
  "GLINT_TOKENS_UNKNOWN_FIELD",
  "GLINT_TOKENS_INVALID_TYPE",
  "GLINT_TOKENS_INVALID_VALUE",
  "GLINT_TOKENS_UNKNOWN_TOKEN",
  "GLINT_TOKENS_BRAND_NAME",
  "GLINT_TOKENS_MISSING_TOKEN",
  "GLINT_TOKENS_INVALID_COLOR_SCHEME",
  "GLINT_TOKENS_LOW_CONTRAST",
] as const;

export type TokenErrorCode = (typeof TOKEN_ERROR_CODES)[number];
export type TokenError = Diagnostic<TokenErrorCode>;

/** Minimum WCAG 2.x contrast of each scheme: foreground, background, ratio. */
export const CONTRAST_REQUIREMENTS: readonly (readonly [ColorTokenName, ColorTokenName, number])[] = [
  ["text.primary", "background.default", 4.5],
  ["text.primary", "surface.default", 4.5],
  ["text.primary", "surface.raised", 4.5],
  ["text.primary", "surface.overlay", 4.5],
  ["text.secondary", "background.default", 4.5],
  ["text.secondary", "surface.default", 4.5],
  ["text.secondary", "surface.raised", 4.5],
  ["text.muted", "background.default", 4.5],
  ["text.muted", "surface.default", 4.5],
  ["text.on-accent", "accent.default", 4.5],
  ["focus.ring", "background.default", 3],
  ["focus.ring", "surface.default", 3],
  ["focus.ring", "surface.raised", 3],
  ["status.success.on-fill", "status.success.fill", 4.5],
  ["status.success.text", "background.default", 4.5],
  ["status.success.text", "surface.default", 4.5],
  ["status.success.text", "surface.raised", 4.5],
  ["status.success.text", "surface.overlay", 4.5],
  ["status.warning.on-fill", "status.warning.fill", 4.5],
  ["status.warning.text", "background.default", 4.5],
  ["status.warning.text", "surface.default", 4.5],
  ["status.warning.text", "surface.raised", 4.5],
  ["status.warning.text", "surface.overlay", 4.5],
  ["status.danger.on-fill", "status.danger.fill", 4.5],
  ["status.danger.text", "background.default", 4.5],
  ["status.danger.text", "surface.default", 4.5],
  ["status.danger.text", "surface.raised", 4.5],
  ["status.danger.text", "surface.overlay", 4.5],
  ["status.info.on-fill", "status.info.fill", 4.5],
  ["status.info.text", "background.default", 4.5],
  ["status.info.text", "surface.default", 4.5],
  ["status.info.text", "surface.raised", 4.5],
  ["status.info.text", "surface.overlay", 4.5],
];

/** Accepted tokens as normalised CSS text (Rust `TokenFile`). */
export interface DesignTokens {
  readonly colors: { readonly [scheme in ColorScheme]?: Readonly<Record<ColorTokenName, string>> };
  readonly values: Readonly<Record<ValueTokenName, string>>;
}

export type TokensValidationResult =
  | { readonly ok: true; readonly tokens: DesignTokens }
  | { readonly ok: false; readonly problems: readonly TokenError[] };

type Kind = "color" | (typeof VALUE_TOKENS)[ValueTokenName];

const TOP_LEVEL_FIELDS = ["$schema", "$comment", "schemaVersion", "colorSchemes", "tokens"];
const BRAND_NAMES = ["obsidian", "graphite", "gunmetal", "titanium", "silver", "chrome", "frost", "glint"];
const MAX_COMMENT_LEN = 2048;
const MAX_VALUE_LEN = 256;

class TokenRejection extends Error {
  readonly problem: TokenError;

  constructor(code: TokenErrorCode, pointer: string, message: string) {
    super(`${code} at ${pointer === "" ? "(root)" : pointer}: ${message}`);
    this.problem = { code, pointer, message };
  }
}

function fail(code: TokenErrorCode, pointer: string, message: string): never {
  throw new TokenRejection(code, pointer, message);
}

function asObject(value: JsonValue, pointer: string): JsonObject {
  if (value.type !== "object") {
    fail("GLINT_TOKENS_INVALID_TYPE", pointer, `expected an object, found ${value.type}`);
  }
  return value;
}

const sortedEntries = (object: JsonObject): [string, JsonValue][] =>
  [...object.entries].sort(([a], [b]) => compareUtf8(a, b));

// ----------------------------------------------------------------- value rules

/** Rust `str::trim` and `split_whitespace`: Unicode White_Space. */
const trim = (text: string): string => text.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, "");

const HEX_COLOR = /^#(?:[0-9a-fA-F]{3,4}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$/;
const GENERIC_FAMILIES = [
  "serif",
  "sans-serif",
  "monospace",
  "cursive",
  "fantasy",
  "system-ui",
  "ui-serif",
  "ui-sans-serif",
  "ui-monospace",
  "ui-rounded",
];
const CSS_WIDE_KEYWORDS = ["inherit", "initial", "unset", "revert", "revert-layer", "default"];

/** A plain decimal such as `12` or `0.5` (no sign, no exponent), at most 1e4. */
function plainNumber(text: string): number | null {
  if (!/^[0-9]{1,6}(?:\.[0-9]{1,6})?$/.test(text)) return null;
  const value = Number(text);
  return value <= 10_000 ? value : null;
}

function isDimension(text: string, allowNegative: boolean): boolean {
  const body = allowNegative && text.startsWith("-") ? text.slice(1) : text;
  if (body === "0") return true;
  const number = /^(.*?)(?:px|rem|em)$/s.exec(body)?.[1];
  return number !== undefined && plainNumber(number) !== null;
}

function isDuration(text: string): boolean {
  const match = /^(.*?)(ms|s)$/s.exec(text);
  const number = plainNumber(match?.[1] ?? "");
  return number !== null && number * (match?.[2] === "s" ? 1000 : 1) <= 5000;
}

function isEasing(text: string): boolean {
  if (["linear", "ease", "ease-in", "ease-out", "ease-in-out"].includes(text)) return true;
  const args = /^cubic-bezier\((.*)\)$/s.exec(text)?.[1]?.split(",").map(trim);
  if (args?.length !== 4) return false;
  return args.every((arg, index) => {
    const magnitude = plainNumber(arg.startsWith("-") ? arg.slice(1) : arg);
    if (magnitude === null) return false;
    const value = arg.startsWith("-") ? -magnitude : magnitude;
    return index % 2 === 0 ? value >= 0 && value <= 1 : value >= -4 && value <= 4;
  });
}

function isFontFamily(text: string): boolean {
  const entries = text.split(",").map(trim);
  if (entries.length > 8) return false;
  const valid = entries.every((entry) =>
    entry.startsWith('"')
      ? /^"[A-Za-z0-9 _-]+"$/.test(entry) && trim(entry.slice(1, -1)) !== ""
      : /^[A-Za-z][A-Za-z0-9-]*$/.test(entry) && !CSS_WIDE_KEYWORDS.includes(entry),
  );
  return valid && GENERIC_FAMILIES.includes(entries.at(-1) ?? "");
}

function isShadow(text: string): boolean {
  if (text === "none") return true;
  const layers = text.split(",").map(trim);
  if (layers.length > 4) return false;
  return layers.every((layer) => {
    const lengths = layer.split(/\p{White_Space}+/u);
    const color = lengths.pop() ?? "";
    // Offsets and spread may be negative; blur (index 2) may not.
    return (
      (lengths.length === 3 || lengths.length === 4) &&
      lengths.every((part, index) => isDimension(part, index !== 2)) &&
      HEX_COLOR.test(color)
    );
  });
}

/** Rust `serde_json::Number::to_string` for a float in 0.5..=3. */
const formatNumber = (value: number): string => (Number.isInteger(value) ? value.toFixed(1) : String(value));

/** Validate one value and return its normalised CSS text. */
function tokenValue(name: TokenName, kind: Kind, value: JsonValue, pointer: string): string {
  const bad = (expected: string): never =>
    fail("GLINT_TOKENS_INVALID_VALUE", pointer, `${JSON.stringify(name)} must be ${expected}`);
  if (kind === "fontWeight") {
    const weight = value.type === "number" ? value.u64 : null;
    return weight !== null && weight >= 1n && weight <= 1000n
      ? weight.toString()
      : bad("an integer from 1 to 1000");
  }
  if (kind === "number") {
    return value.type === "number" && value.value >= 0.5 && value.value <= 3
      ? formatNumber(value.value)
      : bad("a number from 0.5 to 3");
  }
  if (value.type !== "string") {
    fail("GLINT_TOKENS_INVALID_TYPE", pointer, `expected a string, found ${value.type}`);
  }
  if (byteLength(value.value) > MAX_VALUE_LEN) bad(`at most ${MAX_VALUE_LEN} bytes`);
  const text = trim(value.value);
  switch (kind) {
    case "color":
      return HEX_COLOR.test(text) ? asciiLower(text) : bad("a hex colour such as `#1b1c20` (3, 4, 6 or 8 digits)");
    case "dimension":
      return isDimension(text, false) ? text : bad("`0` or a non-negative number with px, rem or em");
    case "fontFamily":
      return isFontFamily(text)
        ? text
        : bad(
            "a comma-separated font stack of at most 8 plain or double-quoted family names " +
              "ending in a generic family such as `sans-serif`",
          );
    case "duration":
      return isDuration(text) ? text : bad("a duration such as `120ms` or `0.2s`, at most 5s");
    case "easing":
      return isEasing(text)
        ? text
        : bad(
            "`linear`, `ease`, `ease-in`, `ease-out`, `ease-in-out` or " +
              "`cubic-bezier(x1, y1, x2, y2)` with x1 and x2 in 0..=1",
          );
    case "shadow":
      return isShadow(text)
        ? text
        : bad("`none` or up to four comma-separated layers of `<x> <y> <blur> [<spread>] <hex colour>`");
  }
}

// -------------------------------------------------------------------- contrast

/** Red, green, blue and alpha (0 to 255) of a validated colour. */
function channels(color: string): [number, number, number, number] {
  const digits = color.slice(1);
  const wide = digits.length <= 4 ? digits.replace(/./g, "$&$&") : digits;
  const at = (index: number): number => Number.parseInt(wide.slice(index, index + 2), 16);
  return [at(0), at(2), at(4), wide.length === 8 ? at(6) : 255];
}

function relativeLuminance(color: string): number {
  const linear = (channel: number): number => {
    const c = channel / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  const [r, g, b] = channels(color);
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}

/** WCAG 2.x contrast ratio of two hex colours, from 1 to 21, ignoring alpha. */
export function contrastRatio(a: string, b: string): number {
  const [dark = 0, light = 0] = [relativeLuminance(a), relativeLuminance(b)].sort((x, y) => x - y);
  return (light + 0.05) / (dark + 0.05);
}

/** The stand-in of a token that a file may leave out. */
const fallbackOf = (name: string): ColorTokenName | undefined =>
  (COLOR_FALLBACKS as Partial<Record<string, ColorTokenName>>)[name];

function checkContrast(
  scheme: ColorScheme,
  pointer: string,
  given: ReadonlySet<string>,
  colors: ReadonlyMap<string, string>,
  problems: TokenError[],
): void {
  const translucent = new Set<string>();
  for (const [foreground, background, minimum] of CONTRAST_REQUIREMENTS) {
    // A pair of stand-ins is a pair of the contract that is checked already.
    const optional = [foreground, background].filter((name) => fallbackOf(name) !== undefined);
    if (optional.length > 0 && !optional.some((name) => given.has(name))) continue;
    const fg = colors.get(foreground);
    const bg = colors.get(background);
    // A missing colour is already reported.
    if (fg === undefined || bg === undefined) continue;
    let opaque = true;
    for (const [name, color] of [[foreground, fg], [background, bg]] as const) {
      if (channels(color)[3] === 255) continue;
      opaque = false;
      if (translucent.has(name)) continue;
      translucent.add(name);
      problems.push({
        code: "GLINT_TOKENS_INVALID_VALUE",
        pointer: child(pointer, name),
        message: `${JSON.stringify(name)} takes part in a contrast requirement and must be opaque`,
      });
    }
    if (!opaque) continue;
    const ratio = contrastRatio(fg, bg);
    if (ratio < minimum) {
      problems.push({
        code: "GLINT_TOKENS_LOW_CONTRAST",
        pointer: child(pointer, foreground),
        message:
          `${JSON.stringify(foreground)} on ${JSON.stringify(background)} in the ${scheme} scheme ` +
          `has contrast ${ratio.toFixed(2)}:1; the minimum is ${minimum}:1`,
      });
    }
  }
}

// -------------------------------------------------------------------- sections

const usesBrandName = (name: string): boolean =>
  name.split(/[.\-_ ]/).some((word) => BRAND_NAMES.includes(asciiLower(word)));

/**
 * @internal What is wrong with one token value outside a tokens file, or null
 * (Rust `validate_token_value`).
 */
export function tokenValueProblem(name: string, value: JsonValue): string | null {
  if (usesBrandName(name)) return `${JSON.stringify(name)} uses a Glint brand constant`;
  const kind = COLOR_TOKENS.some((color) => color === name)
    ? "color"
    : Object.hasOwn(VALUE_TOKENS, name)
      ? VALUE_TOKENS[name as ValueTokenName]
      : undefined;
  if (kind === undefined) return `${JSON.stringify(name)} is not a token of the contract`;
  try {
    tokenValue(name as TokenName, kind, value, "");
    return null;
  } catch (error) {
    if (error instanceof TokenRejection) return error.problem.message;
    throw error;
  }
}

/** Read the token object of one section, whose names are `names`. */
function section<Name extends TokenName>(
  object: JsonObject,
  pointer: string,
  names: readonly Name[],
  kind: (name: Name) => Kind,
  problems: TokenError[],
): Map<string, string> {
  const out = new Map<string, string>();
  for (const [name, value] of sortedEntries(object)) {
    const at = child(pointer, name);
    if (usesBrandName(name)) {
      fail(
        "GLINT_TOKENS_BRAND_NAME",
        at,
        `${JSON.stringify(name)} uses a Glint brand constant; token names are semantic roles such as ` +
          "`background.default`",
      );
    }
    const known = names.find((candidate) => candidate === name);
    if (known === undefined) {
      const misplaced = Object.hasOwn(VALUE_TOKENS, name) || COLOR_TOKENS.some((color) => color === name);
      if (!misplaced) fail("GLINT_TOKENS_UNKNOWN_TOKEN", at, `${JSON.stringify(name)} is not a token of the contract`);
      fail(
        "GLINT_TOKENS_INVALID_VALUE",
        at,
        Object.hasOwn(VALUE_TOKENS, name)
          ? `${JSON.stringify(name)} is not a colour token; define it under \`tokens\``
          : `${JSON.stringify(name)} is a colour token; define it under \`colorSchemes\``,
      );
    }
    out.set(known, tokenValue(known, kind(known), value, at));
  }
  for (const name of names) {
    if (!out.has(name) && fallbackOf(name) === undefined) {
      problems.push({
        code: "GLINT_TOKENS_MISSING_TOKEN",
        pointer: child(pointer, name),
        message: `${JSON.stringify(name)} must be defined`,
      });
    }
  }
  return out;
}

function colorSchemes(root: JsonObject, problems: TokenError[]): DesignTokens["colors"] {
  const pointer = "/colorSchemes";
  const value = root.entries.get("colorSchemes");
  const schemes = value === undefined ? undefined : asObject(value, pointer);
  if (schemes === undefined || schemes.entries.size === 0) {
    fail("GLINT_TOKENS_INVALID_COLOR_SCHEME", pointer, "`colorSchemes` must define `dark`, `light` or both");
  }
  const out: Record<string, unknown> = {};
  for (const [name, colors] of sortedEntries(schemes)) {
    const at = child(pointer, name);
    const scheme = COLOR_SCHEMES.find((candidate) => candidate === name);
    if (scheme === undefined) {
      fail(
        "GLINT_TOKENS_INVALID_COLOR_SCHEME",
        at,
        `unknown colour scheme ${JSON.stringify(name)}; use \`dark\` or \`light\``,
      );
    }
    const values = section(asObject(colors, at), at, COLOR_TOKENS, () => "color", problems);
    const given = new Set<string>(values.keys());
    for (const [name, other] of Object.entries(COLOR_FALLBACKS)) {
      const value = values.get(other);
      if (value !== undefined && !given.has(name)) values.set(name, value);
    }
    checkContrast(scheme, at, given, values, problems);
    out[scheme] = Object.fromEntries(values);
  }
  return out as DesignTokens["colors"];
}

function valueTokens(root: JsonObject, problems: TokenError[]): DesignTokens["values"] {
  const pointer = "/tokens";
  const value = root.entries.get("tokens");
  if (value === undefined) {
    problems.push({ code: "GLINT_TOKENS_MISSING_TOKEN", pointer, message: "`tokens` is required" });
    return {} as DesignTokens["values"];
  }
  const names = Object.keys(VALUE_TOKENS) as ValueTokenName[];
  const values = section(asObject(value, pointer), pointer, names, (name) => VALUE_TOKENS[name], problems);
  return Object.fromEntries(values) as DesignTokens["values"];
}

function check(text: string, problems: TokenError[]): DesignTokens {
  const size = byteLength(text);
  if (size > MAX_TOKENS_BYTES) {
    fail("GLINT_TOKENS_TOO_LARGE", "", `tokens file is ${size} bytes; the limit is ${MAX_TOKENS_BYTES}`);
  }
  const root = parseStrictJson(text.startsWith("\ufeff") ? text.slice(1) : text);
  if (root.type !== "object") {
    fail("GLINT_TOKENS_NOT_AN_OBJECT", "", "tokens file root must be a JSON object");
  }

  const version = root.entries.get("schemaVersion");
  if (version === undefined) {
    fail("GLINT_TOKENS_MISSING_SCHEMA_VERSION", "/schemaVersion", "`schemaVersion` is required");
  }
  if (version.type !== "number" || version.u64 !== BigInt(SUPPORTED_TOKENS_SCHEMA_VERSION)) {
    fail(
      version.type === "number" ? "GLINT_TOKENS_UNSUPPORTED_SCHEMA_VERSION" : "GLINT_TOKENS_INVALID_TYPE",
      "/schemaVersion",
      `\`schemaVersion\` must be ${SUPPORTED_TOKENS_SCHEMA_VERSION}`,
    );
  }
  const unknown = sortedEntries(root).find(([key]) => !TOP_LEVEL_FIELDS.includes(key))?.[0];
  if (unknown !== undefined) {
    fail(
      "GLINT_TOKENS_UNKNOWN_FIELD",
      child("", unknown),
      `unknown field \`${unknown}\`; allowed fields here are: ${TOP_LEVEL_FIELDS.join(", ")}`,
    );
  }
  for (const key of ["$schema", "$comment"]) {
    const value = root.entries.get(key);
    if (value === undefined) continue;
    if (value.type !== "string") {
      fail("GLINT_TOKENS_INVALID_TYPE", child("", key), `expected a string, found ${value.type}`);
    }
    if ([...value.value].length > MAX_COMMENT_LEN) {
      fail("GLINT_TOKENS_INVALID_VALUE", child("", key), `\`${key}\` is longer than ${MAX_COMMENT_LEN} characters`);
    }
  }

  return { colors: colorSchemes(root, problems), values: valueTokens(root, problems) };
}

/** The strict JSON reader reports manifest codes; name them like Rust does. */
function jsonCode(code: ErrorCode): TokenErrorCode {
  return code === "GLINT_MANIFEST_DUPLICATE_KEY" ? "GLINT_TOKENS_DUPLICATE_KEY" : "GLINT_TOKENS_INVALID_JSON";
}

/**
 * Validate the text of a theme's tokens file exactly like
 * `glint_schema::validate_tokens`: the same verdict and the same problems, in
 * the same order. Every missing token and every contrast problem is reported;
 * any other problem ends the check and is reported last.
 */
export function validateTokens(text: string): TokensValidationResult {
  const problems: TokenError[] = [];
  try {
    const tokens = check(text, problems);
    if (problems.length === 0) return { ok: true, tokens };
  } catch (error) {
    if (error instanceof TokenRejection) problems.push(error.problem);
    else if (error instanceof ManifestRejection) {
      problems.push({ ...error.diagnostic, code: jsonCode(error.diagnostic.code) });
    } else throw error;
  }
  return { ok: false, problems };
}
