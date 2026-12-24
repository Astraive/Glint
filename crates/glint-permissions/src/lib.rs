//! Portable package consent for trusted Glint host code (CAP-004).
//!
//! Construct a target from the *same verified archive* used for installation,
//! and the canonical origin recorded by the installer. Only a trusted consent
//! controller calls `record_consent`, with the exact selection the user approved.
//! The manifest, renderer and SDK never supply their own approval or select the
//! capability to check for a host operation. The dispatcher owns that mapping.
//! A successful check is for that call only: never cache, serialize, or reuse it.
//! This crate performs no host operation and grants no native OS permission.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod error;
mod store;

use std::collections::BTreeMap;

use glint_package::PackageCandidate;
use glint_platform::registry;
use glint_schema::PackageOrigin;

pub use error::PermissionError;

/// The exact release and declarations from a verified package. Profile is
/// supplied separately by the trusted caller for each operation.
#[derive(Debug, Clone)]
pub struct GrantTarget {
    kind: String,
    id: String,
    origin: PackageOrigin,
    version: String,
    digest: String,
    // true = required, false = optional. IDs come from the frozen registry.
    declared: BTreeMap<&'static str, bool>,
}

/// Result for a trusted updater. No outcome transfers an existing grant.
#[derive(Debug, PartialEq, Eq)]
pub enum UpdateReview {
    /// Not an update of this installation: present it as a different installation.
    DifferentInstallation,
    /// No added or newly mandatory privilege. Exact-release consent still applies.
    NoExpansion,
    /// Obtain explicit consent again for these additions or newly mandatory IDs.
    Reconsent(Vec<&'static str>),
}

impl GrantTarget {
    /// Bind declarations and digest to the same validated archive. The origin
    /// comes from the installer's verified provenance, not package metadata.
    pub fn from_candidate(
        candidate: &PackageCandidate,
        origin: &PackageOrigin,
    ) -> Result<Self, PermissionError> {
        let verified = candidate.verified();
        let m = &verified.manifest;
        let mut declared = BTreeMap::new();
        for (required, ids) in [
            (false, &m.optional_capabilities),
            (true, &m.required_capabilities),
        ] {
            for id in ids {
                let spec = registry::lookup(id).ok_or(PermissionError::UnknownCapability)?;
                declared.insert(spec.id, required);
            }
        }
        Ok(Self {
            kind: m.kind.to_string(),
            id: m.id.clone(),
            origin: origin.clone(),
            version: m.version.to_string(),
            digest: verified.sha256_hex(),
            declared,
        })
    }

    fn require_declaration(&self, id: &str) -> Result<&'static str, PermissionError> {
        let spec = registry::lookup(id).ok_or(PermissionError::UnknownCapability)?;
        if !self.declared.contains_key(spec.id) {
            return Err(PermissionError::Undeclared);
        }
        Ok(spec.id)
    }

    /// Compare the old and proposed declarations. Optional-to-required promotion
    /// also changes what must be approved. This never writes a grant or runs an update.
    pub fn review_update(&self, next: &Self) -> UpdateReview {
        if self.kind != next.kind || self.id != next.id || self.origin != next.origin {
            return UpdateReview::DifferentInstallation;
        }
        let added: Vec<_> = next
            .declared
            .iter()
            .filter_map(|(&id, &required)| match self.declared.get(id) {
                None => Some(id),
                Some(false) if required => Some(id),
                _ => None,
            })
            .collect();
        if added.is_empty() {
            UpdateReview::NoExpansion
        } else {
            UpdateReview::Reconsent(added)
        }
    }
}
