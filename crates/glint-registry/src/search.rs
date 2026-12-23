//! Looking things up in an index in memory (REG-004). Nothing here touches the
//! network or a preview.

use std::collections::BTreeMap;

use glint_schema::{RegistryEntry, RegistryIndex};

use crate::error::{RegistryError, RegistryErrorCode};

/// The newest version of every package, by display name and then ID.
pub fn newest(index: &RegistryIndex) -> Vec<&RegistryEntry> {
    let mut packages: BTreeMap<&str, &RegistryEntry> = BTreeMap::new();
    for entry in &index.packages {
        let kept = packages.entry(&entry.id).or_insert(entry);
        if entry.version > kept.version {
            *kept = entry;
        }
    }
    let mut entries: Vec<&RegistryEntry> = packages.into_values().collect();
    entries.sort_by_cached_key(|entry| (entry.name.to_lowercase(), &entry.id));
    entries
}

/// The [`newest`] packages whose name or ID has every word of `query`,
/// whatever its case. Those that are called exactly that come first, then
/// those whose name starts with it, then the others.
pub fn search<'a>(index: &'a RegistryIndex, query: &str) -> Vec<&'a RegistryEntry> {
    let query = query.trim().to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut found: Vec<(u8, &RegistryEntry)> = newest(index)
        .into_iter()
        .filter_map(|entry| {
            let name = entry.name.to_lowercase();
            words
                .iter()
                .all(|word| name.contains(word) || entry.id.contains(word))
                .then(|| {
                    let rank = if name == query || entry.id == query || short_name(entry) == query {
                        0
                    } else if name.starts_with(&query) || short_name(entry).starts_with(&query) {
                        1
                    } else {
                        2
                    };
                    (rank, entry)
                })
        })
        .collect();
    // Stable, so `newest`'s order holds within a rank.
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, entry)| entry).collect()
}

/// The release that `package`, as in `official/package@version`, names: a
/// package ID, or the last part of one when only one package ends like that.
/// Without a `version` it is the newest.
///
/// # Errors
///
/// [`RegistryErrorCode::PackageNotFound`],
/// [`RegistryErrorCode::AmbiguousPackage`].
pub fn find<'a>(
    index: &'a RegistryIndex,
    package: &str,
    version: Option<&str>,
) -> Result<&'a RegistryEntry, RegistryError> {
    let packages = newest(index);
    let matches: Vec<&RegistryEntry> = match packages.iter().find(|entry| entry.id == package) {
        Some(exact) => vec![*exact],
        None => packages
            .into_iter()
            .filter(|entry| short_name(entry) == package)
            .collect(),
    };
    let entry = match matches.as_slice() {
        [entry] => *entry,
        [] => {
            return Err(RegistryError::new(
                RegistryErrorCode::PackageNotFound,
                format!("{} lists no package {package:?}", index.name),
            ));
        }
        several => {
            let ids: Vec<&str> = several.iter().map(|entry| entry.id.as_str()).collect();
            return Err(RegistryError::new(
                RegistryErrorCode::AmbiguousPackage,
                format!("{package:?} could be any of: {}", ids.join(", ")),
            ));
        }
    };
    let Some(version) = version else {
        return Ok(entry);
    };
    index
        .packages
        .iter()
        .find(|listed| listed.id == entry.id && listed.version.to_string() == version)
        .ok_or_else(|| {
            RegistryError::new(
                RegistryErrorCode::PackageNotFound,
                format!(
                    "{} does not list {} {version}; the newest is {}",
                    index.name, entry.id, entry.version
                ),
            )
        })
}

fn short_name(entry: &RegistryEntry) -> &str {
    entry.id.rsplit('.').next().unwrap_or(&entry.id)
}
