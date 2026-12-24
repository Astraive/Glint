//! Variants, dependencies and integration intents of a theme manifest
//! (SCH-005, ADR 0023): three sections that describe a theme and let it do
//! nothing new.
//!
//! - A [`Variant`] is a set of selective overrides under one of the names in
//!   [`VariantName`]: token values, other files for assets the theme has, and
//!   other sizes and places for surfaces it has. It can hold nothing that needs a
//!   permission, so choosing one never changes what a theme may do.
//! - `dependencies` names asset packages with a version range.
//!   [`resolve_dependencies`] finds the ones to use among those that are there, or
//!   says what is missing, does not fit or goes in a circle. There is no import of
//!   code from another package.
//! - An integration intent says what a theme would like a system setting to be.
//!   It is data for the user to look at and for a host adapter to offer. Glint
//!   never hands it to a shell, and what it does not know is dropped with a
//!   warning, so nothing further down ever sees it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use semver::{Version, VersionReq};
use serde_json::{Map, Value};

use crate::error::{ErrorCode, ManifestWarning, WarningCode};
use crate::manifest::{Platform, Surface};
use crate::parse::{
    Obj, Result, as_object, as_str, invalid, is_valid_id, package_path, version_req,
};
use crate::tokens::validate_token_value;

/// Asset packages one theme may name.
const MAX_DEPENDENCIES: usize = 64;

/// The placement keys a variant may set. `kind` is not one of them: a surface
/// above other windows needs the user's consent (SRF-005).
const PLACEMENT_KEYS: &[&str] = &[
    "anchor",
    "monitor",
    "width",
    "height",
    "minWidth",
    "maxWidth",
    "minHeight",
    "maxHeight",
    "margin",
];

/// The variants a theme can have, in the order they are laid over each other:
/// what the user needs to read and use the desktop comes last and wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum VariantName {
    /// `windows`: on Windows.
    Windows,
    /// `linux`: on Linux.
    Linux,
    /// `macos`: on macOS.
    Macos,
    /// `light`: with the light colour scheme.
    Light,
    /// `dark`: with the dark colour scheme.
    Dark,
    /// `compact`: when the user wants less space around things.
    Compact,
    /// `high-contrast`: when the user or the system asks for more contrast.
    HighContrast,
    /// `reduce-motion`: when the user or the system asks for less motion.
    ReduceMotion,
}

impl VariantName {
    /// Every name, in the order the variants apply.
    pub const ALL: &'static [VariantName] = &[
        VariantName::Windows,
        VariantName::Linux,
        VariantName::Macos,
        VariantName::Light,
        VariantName::Dark,
        VariantName::Compact,
        VariantName::HighContrast,
        VariantName::ReduceMotion,
    ];

    /// The JSON spelling, e.g. `high-contrast`.
    pub const fn as_str(self) -> &'static str {
        match self {
            VariantName::Windows => "windows",
            VariantName::Linux => "linux",
            VariantName::Macos => "macos",
            VariantName::Light => "light",
            VariantName::Dark => "dark",
            VariantName::Compact => "compact",
            VariantName::HighContrast => "high-contrast",
            VariantName::ReduceMotion => "reduce-motion",
        }
    }
}

impl fmt::Display for VariantName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What one variant changes. Everything else stays the theme's.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct Variant {
    /// Token values by name, as normalised CSS text. A colour applies to the
    /// scheme that is shown.
    pub tokens: BTreeMap<String, String>,
    /// Another file for an asset the theme has, by the asset's name.
    pub assets: BTreeMap<String, String>,
    /// Placement keys to lay over those of a surface the theme has, by surface
    /// ID. Raw JSON without `kind`; `glint-surfaces` validates the result.
    pub placements: BTreeMap<String, Map<String, Value>>,
}

/// What a theme would like the systems to look like, by system and setting. Only
/// settings in [`INTEGRATION_KEYS`] are here.
pub type Integrations = BTreeMap<Platform, BTreeMap<String, String>>;

/// The settings an integration intent can name on each system.
pub const INTEGRATION_KEYS: &[(Platform, &[&str])] = &[
    (Platform::Windows, &["wallpaper"]),
    (
        Platform::Linux,
        &["gtkColorScheme", "kdeColorScheme", "wallpaper"],
    ),
    (Platform::Macos, &["wallpaper"]),
];

/// What of the manifest the three sections may refer to.
pub(crate) struct Declared<'a> {
    pub(crate) id: &'a str,
    pub(crate) tokens: bool,
    pub(crate) assets: &'a BTreeMap<String, String>,
    pub(crate) surfaces: &'a BTreeMap<String, Surface>,
}

fn escalates(pointer: String, message: String) -> crate::ManifestError {
    invalid(ErrorCode::VariantEscalates, pointer, message)
}

pub(crate) fn variants(
    root: &Obj<'_>,
    declared: &Declared<'_>,
) -> Result<BTreeMap<VariantName, Variant>> {
    let Some(obj) = root.optional_object("variants")? else {
        return Ok(BTreeMap::new());
    };
    let names: Vec<&str> = VariantName::ALL.iter().map(|name| name.as_str()).collect();
    obj.deny_unknown(&names)?;
    let mut out = BTreeMap::new();
    for (key, value) in obj.map {
        if let Some(name) = VariantName::ALL.iter().find(|name| name.as_str() == key) {
            out.insert(
                *name,
                variant(&as_object(value, obj.child(key))?, declared)?,
            );
        }
    }
    Ok(out)
}

fn variant(obj: &Obj<'_>, declared: &Declared<'_>) -> Result<Variant> {
    for key in ["optionalCapabilities", "requiredCapabilities"] {
        if obj.get(key).is_some() {
            return Err(escalates(
                obj.child(key),
                format!(
                    "a variant cannot ask for capabilities; declare them in the theme's own `{key}`"
                ),
            ));
        }
    }
    obj.deny_unknown(&["tokens", "assets", "surfaces"])?;
    let mut out = Variant::default();
    if let Some(tokens) = obj.optional_object("tokens")? {
        if !declared.tokens {
            return Err(invalid(
                ErrorCode::InvalidValue,
                obj.child("tokens"),
                "the theme has no `tokens` file whose values could change",
            ));
        }
        for (name, value) in tokens.map {
            let pointer = tokens.child(name);
            let value = validate_token_value(name, value, &pointer).map_err(|error| {
                invalid(ErrorCode::InvalidValue, pointer.clone(), error.message())
            })?;
            out.tokens.insert(name.clone(), value);
        }
    }
    if let Some(assets) = obj.optional_object("assets")? {
        for (name, value) in assets.map {
            let pointer = assets.child(name);
            if !declared.assets.contains_key(name) {
                return Err(invalid(
                    ErrorCode::InvalidValue,
                    pointer,
                    format!("the theme has no asset {name:?} to replace"),
                ));
            }
            let path = package_path(value, &pointer)?;
            out.assets.insert(name.clone(), path);
        }
    }
    if let Some(surfaces) = obj.optional_object("surfaces")? {
        for (id, value) in surfaces.map {
            let pointer = surfaces.child(id);
            if !declared.surfaces.contains_key(id) {
                return Err(escalates(
                    pointer,
                    format!(
                        "a variant cannot add the surface {id:?}: a surface needs a capability"
                    ),
                ));
            }
            let surface = as_object(value, pointer)?;
            surface.deny_unknown(&["placement"])?;
            let placement = surface.required_object("placement")?;
            if placement.get("kind").is_some() {
                return Err(escalates(
                    placement.child("kind"),
                    "a variant cannot change the kind of a surface: some need the user's consent"
                        .to_owned(),
                ));
            }
            placement.deny_unknown(PLACEMENT_KEYS)?;
            out.placements.insert(id.clone(), placement.map.clone());
        }
    }
    Ok(out)
}

pub(crate) fn dependencies(
    root: &Obj<'_>,
    declared: &Declared<'_>,
) -> Result<BTreeMap<String, VersionReq>> {
    let Some(obj) = root.optional_object("dependencies")? else {
        return Ok(BTreeMap::new());
    };
    if obj.map.len() > MAX_DEPENDENCIES {
        return Err(invalid(
            ErrorCode::InvalidValue,
            root.child("dependencies"),
            format!("at most {MAX_DEPENDENCIES} dependencies are allowed"),
        ));
    }
    let mut out = BTreeMap::new();
    for (id, value) in obj.map {
        let pointer = obj.child(id);
        if !is_valid_id(id) {
            return Err(invalid(
                ErrorCode::InvalidId,
                pointer,
                format!("{id:?} is not a package id"),
            ));
        }
        if id == declared.id {
            return Err(invalid(
                ErrorCode::InvalidValue,
                pointer,
                "a package cannot depend on itself",
            ));
        }
        out.insert(id.clone(), version_req(value, &pointer)?);
    }
    Ok(out)
}

pub(crate) fn integrations(
    root: &Obj<'_>,
    declared: &Declared<'_>,
    warnings: &mut Vec<ManifestWarning>,
) -> Result<Integrations> {
    let Some(obj) = root.optional_object("integrations")? else {
        return Ok(Integrations::new());
    };
    let mut out = Integrations::new();
    let mut unknown = |pointer: String, what: String| {
        warnings.push(ManifestWarning::new(
            WarningCode::UnknownIntegration,
            pointer,
            format!("{what} was ignored: this Glint has no such integration"),
        ));
    };
    for (system, value) in obj.map {
        let known = INTEGRATION_KEYS
            .iter()
            .find(|(platform, _)| platform.as_str() == system);
        let Some((platform, keys)) = known else {
            unknown(obj.child(system), format!("the system {system:?}"));
            continue;
        };
        let intents = as_object(value, obj.child(system))?;
        let mut wanted = BTreeMap::new();
        for (key, value) in intents.map {
            let pointer = intents.child(key);
            if !keys.contains(&key.as_str()) {
                unknown(pointer, format!("the setting {key:?}"));
                continue;
            }
            let text = as_str(value, &pointer)?;
            let problem = match key.as_str() {
                "wallpaper" if !declared.assets.contains_key(text) => {
                    Some("must be the name of one of the theme's `assets`")
                }
                "gtkColorScheme" if !matches!(text, "default" | "light" | "dark") => {
                    Some("must be default, light or dark")
                }
                "kdeColorScheme" if !is_scheme_name(text) => {
                    Some("must be 1 to 64 letters, digits, spaces, dots, hyphens or underscores")
                }
                _ => None,
            };
            if let Some(problem) = problem {
                return Err(invalid(ErrorCode::InvalidValue, pointer, problem));
            }
            wanted.insert(key.clone(), text.to_owned());
        }
        out.insert(*platform, wanted);
    }
    Ok(out)
}

/// The name of a Plasma colour scheme: nothing a command line or a path could
/// make something else of.
fn is_scheme_name(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'.' | b'-' | b'_'))
        && !text.starts_with(['-', '.', ' '])
}

// -------------------------------------------------------------- dependencies

/// A package that is there to be used, or asks for others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyNode {
    /// Package ID.
    pub id: String,
    /// Its version.
    pub version: Version,
    /// It holds nothing but files to look at: no theme, no code. Only such a
    /// package can be depended on.
    pub assets_only: bool,
    /// What it depends on.
    pub dependencies: BTreeMap<String, VersionReq>,
}

/// Why the dependencies of a package cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DependencyCode {
    /// A package is not there.
    Missing,
    /// A package is there, but in no version that fits.
    Version,
    /// Packages depend on each other in a circle.
    Cycle,
    /// A package that is no asset package was named.
    NotAssets,
}

impl DependencyCode {
    /// Every code, in declaration order.
    pub const ALL: &'static [DependencyCode] = &[
        DependencyCode::Missing,
        DependencyCode::Version,
        DependencyCode::Cycle,
        DependencyCode::NotAssets,
    ];

    /// The stable string form, e.g. `GLINT_DEPENDENCY_CYCLE`.
    pub const fn as_str(self) -> &'static str {
        match self {
            DependencyCode::Missing => "GLINT_DEPENDENCY_MISSING",
            DependencyCode::Version => "GLINT_DEPENDENCY_VERSION",
            DependencyCode::Cycle => "GLINT_DEPENDENCY_CYCLE",
            DependencyCode::NotAssets => "GLINT_DEPENDENCY_NOT_ASSETS",
        }
    }
}

/// A dependency that cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyError {
    /// The stable code.
    pub code: DependencyCode,
    /// The packages from the one that was asked about to the one at fault.
    pub path: Vec<String>,
    /// The version that was asked for.
    pub requirement: String,
}

impl fmt::Display for DependencyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.path.join(" -> ");
        let wanted = &self.requirement;
        match self.code {
            DependencyCode::Missing => write!(f, "{path} {wanted} is not installed"),
            DependencyCode::Version => {
                write!(f, "no installed version of {path} fits {wanted}")
            }
            DependencyCode::Cycle => write!(f, "{path} depend on each other"),
            DependencyCode::NotAssets => {
                write!(f, "{path} is no asset package; code is never shared")
            }
        }
    }
}

impl std::error::Error for DependencyError {}

/// The asset packages that `root` needs among `available`, each after the ones it
/// needs itself: the newest version that fits. Nothing is loaded or run.
///
/// # Errors
///
/// The first [`DependencyError`], going through the names in order.
pub fn resolve_dependencies<'a>(
    root: &DependencyNode,
    available: &'a [DependencyNode],
) -> std::result::Result<Vec<&'a DependencyNode>, DependencyError> {
    let mut found = Vec::new();
    let mut path = vec![root.id.clone()];
    visit(root, available, &mut path, &mut BTreeSet::new(), &mut found)?;
    Ok(found)
}

fn visit<'a>(
    package: &DependencyNode,
    available: &'a [DependencyNode],
    path: &mut Vec<String>,
    done: &mut BTreeSet<(String, Version)>,
    found: &mut Vec<&'a DependencyNode>,
) -> std::result::Result<(), DependencyError> {
    for (id, requirement) in &package.dependencies {
        let fail = |code, path: &[String]| DependencyError {
            code,
            path: path.iter().chain([id]).cloned().collect(),
            requirement: requirement.to_string(),
        };
        if path.contains(id) {
            return Err(fail(DependencyCode::Cycle, path));
        }
        let mut named = available.iter().filter(|other| other.id == *id).peekable();
        if named.peek().is_none() {
            return Err(fail(DependencyCode::Missing, path));
        }
        let newest = named
            .filter(|other| requirement.matches(&other.version))
            .max_by(|a, b| a.version.cmp(&b.version))
            .ok_or_else(|| fail(DependencyCode::Version, path))?;
        if !newest.assets_only {
            return Err(fail(DependencyCode::NotAssets, path));
        }
        if done.contains(&(newest.id.clone(), newest.version.clone())) {
            continue;
        }
        path.push(id.clone());
        visit(newest, available, path, done, found)?;
        path.pop();
        done.insert((newest.id.clone(), newest.version.clone()));
        found.push(newest);
    }
    Ok(())
}
