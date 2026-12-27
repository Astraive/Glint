//! Types and strict parsers for the **proposed** `glint.json` v1 theme
//! manifest (SCH-001), package identity (SCH-004), profiles (SCH-006) and
//! the application config (SCH-007), plus the semantic design token contract
//! and its `tokens.json` parser (THM-004, [`parse_tokens`]).
//!
//! The format is labelled [`FORMAT_STATUS`] = `"proposed"`: it follows the
//! example root manifest in `docs/plan/04-themes/manifest-and-glint-package-spec.md`
//! and may change until it is stabilized by tests and an ADR. The matching
//! JSON Schema is published at `schemas/glint-theme-v1.schema.json`; the
//! parser in this crate is the authority when the two disagree, and tests
//! keep their field sets aligned.
//!
//! # Usage
//!
//! ```
//! let manifest = glint_schema::parse_theme_manifest(r#"{
//!     "schemaVersion": 1,
//!     "kind": "theme",
//!     "id": "dev.example.minimal",
//!     "name": "Minimal",
//!     "version": "0.1.0",
//!     "author": { "name": "Example Developer" },
//!     "license": "MIT",
//!     "compatibility": { "glint": ">=0.1.0", "platforms": ["windows"] }
//! }"#)?;
//! assert_eq!(manifest.id, "dev.example.minimal");
//! # Ok::<(), glint_schema::ManifestError>(())
//! ```
//!
//! # Diagnostics
//!
//! Every rejection is a [`ManifestError`] carrying a stable [`ErrorCode`]
//! (string form `GLINT_MANIFEST_*`) and an RFC 6901 JSON Pointer to the
//! offending value. The parser stops at the first problem. Checks run in a
//! fixed order: size, JSON syntax and duplicate keys, root type,
//! `schemaVersion`, `kind`, unknown top-level fields, `id`, then the
//! remaining fields.
//!
//! # Decisions where the plan is ambiguous
//!
//! These are conservative choices, recorded here until an ADR settles them:
//!
//! - **Capabilities** are the plan's two top-level arrays
//!   `requiredCapabilities` and `optionalCapabilities` (there is no
//!   `capabilities` object). IDs must be `<namespace>.<name>[.<name>...]` with
//!   namespace `surface`, `system`, `desktop`, `native` or `host`, lowercase
//!   segments, no duplicates, and an ID may not be both required and optional.
//! - **Unknown fields are rejected in every security-sensitive section**
//!   (root, `compatibility`, `renderer`, each surface): an older reader that
//!   ignored them could silently drop something a newer reader enforces or
//!   grants. `integrations`, `variants`, `dependencies`, `scripts` and
//!   `migrations` are therefore *not* accepted in v1. Unknown keys inside
//!   `author` (display metadata Glint never acts on) are ignored and reported
//!   as [`WarningCode::UnknownField`] by
//!   [`parse_theme_manifest_with_diagnostics`] (SCH-003). `$schema` is
//!   accepted as an editor hint and is never dereferenced. Surface
//!   `placement` and `behavior` are the open objects here: their shape is
//!   owned by the surface engine (`crates/glint-surfaces`, SRF-001), which
//!   rejects unknown keys in them; this crate keeps them as raw JSON. The
//!   full table is in `docs/architecture/manifest-compatibility.md`.
//! - **Version negotiation** ([`negotiate_theme_manifest`],
//!   [`check_compatibility`]) compares `schemaVersion`,
//!   `compatibility.glint`, `compatibility.sdk` and
//!   `renderer.entrypointVersion` independently and reports every failing
//!   axis as `theme-incompatible` with a stable [`IncompatibilityCode`].
//!   Packages are never migrated and package-supplied scripts never run.
//! - **Required fields**: `schemaVersion`, `kind`, `id`, `name`, `version`,
//!   `author` (object with `name`), `license` and `compatibility` (with
//!   `glint` and a non-empty `platforms` list). Everything else is optional,
//!   so a declarative theme needs no renderer or surfaces. `renderer` becomes
//!   required as soon as any surface is declared.
//! - **Only `kind: "theme"`**, `renderer.kind: "glint-web"` and
//!   `renderer.entrypointVersion: 1` are accepted; future kinds are rejected
//!   with [`ErrorCode::WrongKind`] by this theme parser.
//! - **`id`** is at least two dot-separated segments of `a-z`, `0-9` and inner
//!   hyphens, at most 128 characters (e.g. `dev.example.midnight`,
//!   `official.mono`).
//! - **`version`** is strict SemVer 2.0 (`1.0`, `v1.0.0` are rejected);
//!   `compatibility.glint`/`sdk` are Cargo-style semver requirements
//!   (`>=0.1.0`, `^0.1.0`).
//! - **`variants`**, **`dependencies`** and **`integrations`** describe and let
//!   a theme do nothing new; see [`Variant`], [`resolve_dependencies`] and
//!   [`Integrations`] (SCH-005, ADR 0023).
//! - **Paths** (`tokens`, `assets.*`, `layouts.*`, `surfaces.*.entry`) must be
//!   relative, `/`-separated, with no empty, `.` or `..` segments, no `\`, no
//!   `:` (drive letters, URL schemes, NTFS streams), no Windows-reserved
//!   characters or device names, and no segment ending in `.` or space.
//!   Surface entries must be `.html`/`.htm` documents. Existence of the
//!   referenced files is the package reader's job (PKG).
//! - **Names** used as `assets`/`layouts`/`surfaces` keys are lowercase
//!   `a-z0-9` with inner hyphens; custom surfaces use `custom:<package-id>`.
//! - **Package identity** ([`PackageKey`], [`PackageOrigin`],
//!   [`PackageRelease`], [`classify_install`]) follows the *proposed*
//!   ADR 0006: one origin per (`kind`, `id`), immutable versions per origin,
//!   and the same `id` from another origin is a collision, never a trusted
//!   duplicate (SCH-004).
//! - **Profiles** ([`parse_profile`], [`parse_profile_lock`],
//!   [`verify_profile_lock`]) follow the *proposed* `profile.json` and
//!   `profile.lock` v1 formats (SCH-006) with stable `GLINT_PROFILE_*` codes;
//!   every lock entry pins an exact release including its digest, and private
//!   user assets are reported by [`Profile::local_only_refs`] for stripping
//!   on export.
//! - **Registry indexes** ([`parse_registry_index`]) follow the *draft*
//!   `registry.json` v1 schema of `glint-library` (REG-001).
//! - **Application config** ([`parse_config_layer`], [`resolve_config`],
//!   [`bundled_defaults`]) follows the *proposed* `config.toml` v1 format and
//!   merge policy (SCH-007): bundled defaults < user config, registries
//!   merged by name, package requests never applied (ignored with a
//!   diagnostic), stable `GLINT_CONFIG_*` codes.
//! - **Package integrity** ([`parse_package_integrity`]) follows the
//!   *proposed* `package-integrity.json` v1 format (PKG-006): the digest of
//!   every file of a package. It is not a signature.
//! - **Limits**: documents over [`MAX_MANIFEST_BYTES`] are refused; duplicate
//!   object keys are refused; a single leading UTF-8 byte-order mark is
//!   tolerated.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod accessibility;
mod compat;
mod config;
mod error;
mod identity;
mod integrity;
mod license;
mod manifest;
mod parse;
mod profile;
mod registry;
mod strict_json;
mod tokens;
mod variants;

pub use accessibility::{Accessibility, MAX_TEXT_PERCENT};
pub use compat::{
    HostVersions, Incompatibility, IncompatibilityCode, IncompatibilityReport, ManifestVersions,
    NegotiationError, THEME_INCOMPATIBLE, check_compatibility, check_versions,
    negotiate_theme_manifest, probe_manifest_versions,
};
pub use config::{
    AppConfig, AppSettings, BUNDLED_DEFAULT_CONFIG, ConfigDiagnostic, ConfigError, ConfigErrorCode,
    ConfigLayer, ConfigSource, ConfigWarningCode, MAX_CONFIG_BYTES, NetworkDefault,
    NetworkSettings, PackagePolicy, Registry, RegistryKind, RegistrySettings, ResolvedConfig,
    SUPPORTED_CONFIG_SCHEMA_VERSION, SecurityPolicy, ShellSettings, Startup, ThemeSettings,
    bundled_defaults, parse_config_layer, resolve_config, security_setting_pointers,
    setting_pointers,
};
pub use error::{ErrorCode, ManifestError, ManifestWarning, WarningCode};
pub use identity::{
    IdentityError, IdentityErrorKind, InstallOutcome, OriginKind, PackageKey, PackageOrigin,
    PackageRelease, Sha256Digest, classify_install,
};
pub use integrity::{
    IntegrityError, MAX_PACKAGE_INTEGRITY_BYTES, PackageIntegrity,
    SUPPORTED_PACKAGE_INTEGRITY_SCHEMA_VERSION, parse_package_integrity,
};
pub use license::{REDISTRIBUTABLE_LICENSES, is_redistributable};
pub use manifest::{
    Author, Compatibility, PackageKind, ParsedManifest, Platform, Renderer, RendererKind, Surface,
    ThemeManifest,
};
pub use profile::{
    LocalOnlyReason, LocalOnlyRef, LockProblem, LockProblemCode, MAX_PROFILE_BYTES, MAX_WORKSPACE,
    PORTABLE_MONITOR_KEYS, Profile, ProfileError, ProfileErrorCode, ProfileLock, ProfilePackage,
    SUPPORTED_PROFILE_SCHEMA_VERSION, ThemeRef, TokenValue, Wallpaper, parse_profile,
    parse_profile_lock, parse_profile_package, verify_profile_lock,
};
pub use registry::{
    MAX_REGISTRY_INDEX_BYTES, RegistryEntry, RegistryIndex, RegistryIndexError,
    SUPPORTED_REGISTRY_SCHEMA_VERSION, parse_registry_index,
};
pub use tokens::{
    BRAND_NAMES, CONTRAST_REQUIREMENTS, CSS_PREFIX, ColorScheme, ContrastRequirement,
    MAX_TOKENS_BYTES, Rgba, SUPPORTED_TOKENS_SCHEMA_VERSION, TOKEN_REGISTRY, TokenError,
    TokenErrorCode, TokenFile, TokenKind, TokenSpec, color_pointer, contrast_ratio,
    css_variable_name, fallback_token, is_brand_name, is_token_name, parse_tokens, token_spec,
    validate_token_value, validate_tokens,
};
pub use variants::{
    DependencyCode, DependencyError, DependencyNode, INTEGRATION_KEYS, Integrations, Variant,
    VariantName, resolve_dependencies,
};

/// Stability label of the v1 manifest format. It stays `"proposed"` until the
/// format is stabilized by tests and an ADR.
pub const FORMAT_STATUS: &str = "proposed";

/// The only `schemaVersion` this crate understands.
pub const SUPPORTED_SCHEMA_VERSION: u32 = 1;

/// The only `renderer.entrypointVersion` this crate understands. It is
/// versioned independently of [`SUPPORTED_SCHEMA_VERSION`].
pub const SUPPORTED_ENTRYPOINT_VERSION: u32 = 1;

/// Largest accepted manifest, in bytes (1 MiB).
pub const MAX_MANIFEST_BYTES: usize = 1024 * 1024;

/// Parse and validate a `glint.json` theme manifest.
///
/// # Errors
///
/// Returns a [`ManifestError`] with a stable [`ErrorCode`] and JSON Pointer
/// for the first problem found, for example
/// [`ErrorCode::MissingId`] (`GLINT_MANIFEST_MISSING_ID`),
/// [`ErrorCode::UnsupportedSchemaVersion`], [`ErrorCode::WrongKind`] or
/// [`ErrorCode::UnknownField`].
///
/// Warnings are discarded; use [`parse_theme_manifest_with_diagnostics`] to
/// see them. Both functions accept and reject exactly the same documents.
pub fn parse_theme_manifest(text: &str) -> Result<ThemeManifest, ManifestError> {
    parse::parse_theme_manifest(text).map(|parsed| parsed.manifest)
}

/// Parse and validate a `glint.json` theme manifest, also returning
/// non-fatal [`ManifestWarning`]s (stable [`WarningCode`]s) for content that
/// was ignored, such as unknown keys inside `author`.
///
/// # Errors
///
/// Exactly as [`parse_theme_manifest`].
pub fn parse_theme_manifest_with_diagnostics(text: &str) -> Result<ParsedManifest, ManifestError> {
    parse::parse_theme_manifest(text)
}
