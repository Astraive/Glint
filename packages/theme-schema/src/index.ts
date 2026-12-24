// @glint/theme-schema: TypeScript types generated from
// schemas/glint-theme-v1.schema.json and a validator kept in parity with the
// Rust parser in crates/glint-schema (SCH-002). The format is PROPOSED.

export {
  ERROR_CODES,
  WARNING_CODES,
  type Diagnostic,
  type ErrorCode,
  type ManifestError,
  type ManifestWarning,
  type WarningCode,
} from "./codes.ts";
export type {
  Author,
  Compatibility,
  Renderer,
  Surface,
  ThemeManifest,
  Variant,
  VariantSurface,
} from "./generated/manifest.ts";
export { isValidVersion, isValidVersionRequirement } from "./semver.ts";
export type { SurfaceError } from "./surfaces.ts";
export {
  MAX_MANIFEST_BYTES,
  SUPPORTED_ENTRYPOINT_VERSION,
  SUPPORTED_SCHEMA_VERSION,
  validateThemeManifest,
  validateThemeManifestWithSurfaces,
  type SurfaceValidationResult,
  type ValidationResult,
} from "./validate.ts";
export {
  COLOR_SCHEMES,
  COLOR_TOKENS,
  VALUE_TOKENS,
  type ColorScheme,
  type ColorTokenName,
  type ColorTokens,
  type TokenName,
  type TokensFile,
  type ValueTokenName,
  type ValueTokens,
} from "./generated/tokens.ts";
export {
  CONTRAST_REQUIREMENTS,
  MAX_TOKENS_BYTES,
  SUPPORTED_TOKENS_SCHEMA_VERSION,
  TOKEN_ERROR_CODES,
  contrastRatio,
  validateTokens,
  type DesignTokens,
  type TokenError,
  type TokenErrorCode,
  type TokensValidationResult,
} from "./tokens.ts";
