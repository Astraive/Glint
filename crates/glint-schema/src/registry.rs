//! The discovery index of a registry, `registry.json` v1 (REG-001).
//!
//! The format belongs to `glint-library`, whose
//! `schemas/registry-v1.schema.json` is a **draft**. This parser accepts what
//! that schema accepts, except what could mislead: a repeated JSON key, the
//! same version of a package twice, and names with control characters, which a
//! terminal would act on. `tests/package-fixtures/registry/` holds the cases
//! both are held to.
//!
//! An index says what a registry offers and where. It is no manifest and no
//! proof: a package it names is still read by the strict package reader, and
//! its `glint.json` decides what it is.

use std::collections::HashSet;
use std::fmt;

use semver::Version;
use serde_json::Value;

use crate::error::ManifestError;
use crate::identity::Sha256Digest;
use crate::manifest::Platform;
use crate::parse::{
    MAX_NAME_LEN, Obj, as_array, as_object, as_str, load_json_object, package_id, text_value,
    version,
};

/// The only index `schemaVersion` this crate understands.
pub const SUPPORTED_REGISTRY_SCHEMA_VERSION: u32 = 1;

/// Largest accepted `registry.json`, in bytes (16 MiB). 10,000 entries are
/// about 3 MiB (SPK-011).
pub const MAX_REGISTRY_INDEX_BYTES: usize = 16 * 1024 * 1024;

const MAX_PATH_LEN: usize = 512;
const INDEX_FIELDS: &[&str] = &["schemaVersion", "registryId", "name", "packages"];
const ENTRY_FIELDS: &[&str] = &[
    "id",
    "kind",
    "name",
    "version",
    "path",
    "preview",
    "platforms",
    "integrity",
];

/// A `registry.json` that passed [`parse_registry_index`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct RegistryIndex {
    /// What the registry calls itself. The name on this computer is the one in
    /// `config.toml`.
    pub registry_id: String,
    /// Display name.
    pub name: String,
    /// Every listed release, in the order of the file.
    pub packages: Vec<RegistryEntry>,
}

/// One release a registry lists.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct RegistryEntry {
    /// Package ID.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Exact version.
    pub version: Version,
    /// Where the package is, relative to the index.
    pub path: String,
    /// Where its preview image is, relative to the index.
    pub preview: String,
    /// The systems it is for.
    pub platforms: Vec<Platform>,
    /// SHA-256 of the package's archive.
    pub integrity: Sha256Digest,
}

/// Why a `registry.json` was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryIndexError {
    pointer: String,
    message: String,
}

impl RegistryIndexError {
    fn new(pointer: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            pointer: pointer.into(),
            message: message.into(),
        }
    }

    /// JSON Pointer (RFC 6901) to the offending value; `""` means the root.
    pub fn pointer(&self) -> &str {
        &self.pointer
    }
}

impl fmt::Display for RegistryIndexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let at = if self.pointer.is_empty() {
            "(root)"
        } else {
            &self.pointer
        };
        write!(f, "{} at {at}", self.message)
    }
}

impl std::error::Error for RegistryIndexError {}

/// The shared helpers report manifest codes, which say nothing here.
impl From<ManifestError> for RegistryIndexError {
    fn from(error: ManifestError) -> Self {
        Self::new(error.pointer(), error.message())
    }
}

type Result<T> = std::result::Result<T, RegistryIndexError>;

/// Parse and validate a `registry.json`.
///
/// # Errors
///
/// [`RegistryIndexError`] for the first problem.
pub fn parse_registry_index(text: &str) -> Result<RegistryIndex> {
    let document = load_json_object(text, MAX_REGISTRY_INDEX_BYTES, "registry.json")?;
    let root = Obj::root(&document);
    let schema_version = root.required("schemaVersion")?;
    if schema_version.as_u64() != Some(u64::from(SUPPORTED_REGISTRY_SCHEMA_VERSION)) {
        return Err(RegistryIndexError::new(
            "/schemaVersion",
            format!(
                "schemaVersion {schema_version} is not supported; this Glint reads version \
                 {SUPPORTED_REGISTRY_SCHEMA_VERSION}"
            ),
        ));
    }
    root.deny_unknown(INDEX_FIELDS)?;
    let packages: Vec<RegistryEntry> = as_array(root.required("packages")?, "/packages")?
        .iter()
        .enumerate()
        .map(|(position, value)| entry(&as_object(value, format!("/packages/{position}"))?))
        .collect::<Result<_>>()?;
    let mut releases = HashSet::new();
    for (position, package) in packages.iter().enumerate() {
        if !releases.insert((&package.id, &package.version)) {
            return Err(RegistryIndexError::new(
                format!("/packages/{position}"),
                format!("{} {} is listed twice", package.id, package.version),
            ));
        }
    }
    Ok(RegistryIndex {
        registry_id: display_text(&root, "registryId")?,
        name: display_text(&root, "name")?,
        packages,
    })
}

/// A name that an unknown registry gives. Without marks that turn the direction of
/// text, which could reorder the words that Glint puts around it.
fn display_text(obj: &Obj<'_>, field: &str) -> Result<String> {
    let pointer = obj.child(field);
    let text = text_value(obj.required(field)?, &pointer, MAX_NAME_LEN)?;
    let turns = |c: char| {
        matches!(
            c,
            '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
        )
    };
    if text.contains(turns) {
        return Err(RegistryIndexError::new(
            pointer,
            "must not contain marks that change the direction of text",
        ));
    }
    Ok(text)
}

fn entry(obj: &Obj<'_>) -> Result<RegistryEntry> {
    obj.deny_unknown(ENTRY_FIELDS)?;
    let kind = obj.required("kind")?;
    if kind != "theme" {
        return Err(RegistryIndexError::new(
            obj.child("kind"),
            "the kind of a package must be \"theme\"",
        ));
    }
    let integrity = obj.child("integrity");
    Ok(RegistryEntry {
        id: package_id(obj.required("id")?, &obj.child("id"))?,
        name: display_text(obj, "name")?,
        version: version(obj.required("version")?, &obj.child("version"))?,
        path: registry_path(obj, "path")?,
        preview: registry_path(obj, "preview")?,
        platforms: platforms(obj.required("platforms")?, &obj.child("platforms"))?,
        integrity: Sha256Digest::parse(as_str(obj.required("integrity")?, &integrity)?).map_err(
            |_| {
                RegistryIndexError::new(
                    integrity.as_str(),
                    "expected \"sha256:\" and 64 lowercase hexadecimal digits",
                )
            },
        )?,
    })
}

fn platforms(value: &Value, pointer: &str) -> Result<Vec<Platform>> {
    let mut platforms = Vec::new();
    for (position, value) in as_array(value, pointer)?.iter().enumerate() {
        let at = format!("{pointer}/{position}");
        let name = as_str(value, &at)?;
        let platform = Platform::from_name(name).ok_or_else(|| {
            RegistryIndexError::new(at.as_str(), format!("{name:?} is not a platform"))
        })?;
        if platforms.contains(&platform) {
            return Err(RegistryIndexError::new(
                at,
                format!("{name:?} is listed twice"),
            ));
        }
        platforms.push(platform);
    }
    if platforms.is_empty() {
        return Err(RegistryIndexError::new(
            pointer,
            "a package needs at least one platform",
        ));
    }
    Ok(platforms)
}

/// A portable path below the index: `registryPath` of the schema.
fn registry_path(obj: &Obj<'_>, field: &str) -> Result<String> {
    let pointer = obj.child(field);
    let path = as_str(obj.required(field)?, &pointer)?;
    if path.chars().count() <= MAX_PATH_LEN && path.split('/').all(is_portable_segment) {
        return Ok(path.to_owned());
    }
    Err(RegistryIndexError::new(
        pointer,
        format!("{path:?} is not a relative path that works on every system"),
    ))
}

fn is_portable_segment(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or_default();
    let device = stem.to_ascii_lowercase();
    let numbered = device
        .strip_prefix("com")
        .or_else(|| device.strip_prefix("lpt"))
        .is_some_and(|number| {
            let mut digits = number.chars();
            matches!(
                (digits.next(), digits.next()),
                (Some('1'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}'), None)
            )
        });
    !segment.is_empty()
        && !segment.ends_with(['.', ' '])
        && !numbered
        && !matches!(device.as_str(), "con" | "prn" | "aux" | "nul")
        && segment.chars().all(|c| {
            !matches!(
                c,
                '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '%' | '#' | '\0'
                    ..='\u{1f}' | '\u{7f}' | '\u{2028}' | '\u{2029}'
            )
        })
}
