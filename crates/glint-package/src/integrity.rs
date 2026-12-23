//! The optional `package-integrity.json` (PKG-006).
//!
//! A package may list its own files with their digests. When the list is
//! there, the reader and the packer hold the package to it: the count, the set
//! of files and every digest must match. Without it nothing changes. Either
//! way the package is unsigned: the list comes from the same place as the
//! files, so it finds damage and careless edits, not a forger.

use std::collections::BTreeMap;

use glint_schema::parse_package_integrity;

use crate::error::PackageError;

/// The integrity list's file name at the package root.
pub const INTEGRITY_NAME: &str = "package-integrity.json";

/// What a package's own `package-integrity.json` says about its files. It says
/// nothing about who published them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum IntegrityStatus {
    /// The package has no such list.
    Absent,
    /// Every file matches the list, and there is no other file.
    Verified,
}

impl IntegrityStatus {
    /// `absent` or `verified`.
    pub const fn as_str(self) -> &'static str {
        match self {
            IntegrityStatus::Absent => "absent",
            IntegrityStatus::Verified => "verified",
        }
    }
}

/// Hold `actual`, every file of the package except the list itself, to the
/// list.
pub(crate) fn check_integrity(
    list: &[u8],
    actual: &BTreeMap<&str, [u8; 32]>,
) -> Result<(), PackageError> {
    let expected = parse_package_integrity(list).map_err(PackageError::InvalidIntegrity)?;
    if expected.file_count != actual.len() as u64 {
        return Err(PackageError::FileSetMismatch {
            detail: format!(
                "it expects {} files, the package has {}",
                expected.file_count,
                actual.len()
            ),
        });
    }
    for (path, digest) in &expected.files {
        match actual.get(path.as_str()) {
            None => {
                return Err(PackageError::FileSetMismatch {
                    detail: format!("it lists {path:?}, which is not in the package"),
                });
            }
            Some(found) if found != digest => {
                return Err(PackageError::HashMismatch { name: path.clone() });
            }
            Some(_) => {}
        }
    }
    if let Some(path) = actual
        .keys()
        .find(|path| !expected.files.contains_key(**path))
    {
        return Err(PackageError::FileSetMismatch {
            detail: format!("it does not list {path:?}"),
        });
    }
    Ok(())
}
