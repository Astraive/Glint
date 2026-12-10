use glint_storage::{ErrorCategory, StorageError, rusqlite};
use std::fmt;

/// Why a package check or consent change could not proceed. Only `Ok` allows
/// continuation; unavailable storage is not the same as a denied permission.
#[derive(Debug)]
#[non_exhaustive]
pub enum PermissionError {
    /// The operation does not correspond to a registered v1 capability.
    UnknownCapability,
    /// The exact release does not declare this capability.
    Undeclared,
    /// No explicit grant for this profile, release and exact capability.
    Ungranted,
    /// The release or profile does not exist with this exact identity.
    MissingScope,
    /// An existing transaction could serve old permissions or delay revocation.
    OpenTransaction,
    /// A storage failure; preserves its timeout/unavailable/denied/failure category.
    Storage(StorageError),
}

impl PermissionError {
    /// Broad failure family shared with storage. Match the variant for policy detail.
    pub fn category(&self) -> ErrorCategory {
        match self {
            Self::UnknownCapability => ErrorCategory::Unsupported,
            Self::Undeclared | Self::Ungranted => ErrorCategory::PermissionDenied,
            Self::MissingScope => ErrorCategory::Unavailable,
            Self::OpenTransaction => ErrorCategory::Failure,
            Self::Storage(e) => e.category(),
        }
    }
}
impl fmt::Display for PermissionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnknownCapability => "unknown capability",
            Self::Undeclared => "capability not declared by this release",
            Self::Ungranted => "no consent for this release, profile and capability",
            Self::MissingScope => "profile or installed release is absent",
            Self::OpenTransaction => "permission operations require a fresh transaction",
            Self::Storage(e) => return write!(f, "permission store: {e}"),
        })
    }
}
impl std::error::Error for PermissionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Storage(e) => Some(e),
            _ => None,
        }
    }
}
impl From<rusqlite::Error> for PermissionError {
    fn from(source: rusqlite::Error) -> Self {
        Self::Storage(StorageError::Database {
            context: "access scoped package grants",
            source,
        })
    }
}
