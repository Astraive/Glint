//! Local archive and local directory resolver (SRC-001).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use glint_package::{PackageCandidate, PackageLimits, inspect_archive_in, inspect_directory_in};

use crate::{
    PackageSource, SigningStatus, SourceError, SourceKind, SourceOrigin, StagedPackage, ThemeSource,
};

/// Why the other kinds are refused, quoted in `Unsupported` errors.
const REMOTE_BACKENDS: &str = "only files and directories are read here";

/// Resolver for [`ThemeSource::LocalArchive`] and
/// [`ThemeSource::LocalDirectory`].
///
/// - A **local archive** is handed to `glint-package`'s
///   [`inspect_archive_in`], which copies it into private staging while
///   hashing it; the caller's file is never modified.
/// - A **local directory** is packed deterministically by
///   [`inspect_directory_in`] into a temporary archive inside the staging
///   root, which is then inspected the same way and removed. The
///   packer's exclusion rules apply (hidden files, `node_modules`, build-tool
///   files), links and executables are refused, and nothing is ever written
///   into the source directory. No build step, package script or other
///   program is run, in any mode.
///
/// Every other kind returns [`SourceError::Unsupported`].
#[derive(Debug, Clone, Default)]
pub struct LocalSource {
    limits: PackageLimits,
}

impl LocalSource {
    /// A resolver using the default [`PackageLimits`].
    pub fn new() -> Self {
        Self::default()
    }

    /// A resolver using explicit package limits.
    pub fn with_limits(limits: PackageLimits) -> Self {
        Self { limits }
    }

    /// The package limits this resolver applies.
    pub fn limits(&self) -> &PackageLimits {
        &self.limits
    }

    fn stage_archive(
        &self,
        path: &Path,
        staging_root: &Path,
    ) -> Result<StagedPackage, SourceError> {
        let meta = fs::metadata(path).map_err(|error| SourceError::from_lookup(path, error))?;
        if !meta.is_file() {
            return Err(SourceError::NotAFile(path.to_path_buf()));
        }
        let local_path = canonical(path)?;
        let candidate = inspect_archive_in(path, &self.limits, staging_root)?;
        Ok(staged_local(
            SourceKind::LocalArchive,
            local_path,
            candidate,
        ))
    }

    fn stage_directory(
        &self,
        path: &Path,
        staging_root: &Path,
    ) -> Result<StagedPackage, SourceError> {
        let meta = fs::metadata(path).map_err(|error| SourceError::from_lookup(path, error))?;
        if !meta.is_dir() {
            return Err(SourceError::NotADirectory(path.to_path_buf()));
        }
        let local_path = canonical(path)?;
        let candidate = inspect_directory_in(path, &self.limits, staging_root)?;
        Ok(staged_local(
            SourceKind::LocalDirectory,
            local_path,
            candidate,
        ))
    }
}

impl PackageSource for LocalSource {
    fn supports(&self, kind: SourceKind) -> bool {
        kind.is_local()
    }

    fn stage(
        &self,
        source: &ThemeSource,
        staging_root: &Path,
    ) -> Result<StagedPackage, SourceError> {
        match source {
            ThemeSource::LocalArchive { path } => self.stage_archive(path, staging_root),
            ThemeSource::LocalDirectory { path } => self.stage_directory(path, staging_root),
            other => Err(SourceError::Unsupported {
                kind: other.kind(),
                note: REMOTE_BACKENDS,
            }),
        }
    }
}

fn staged_local(
    kind: SourceKind,
    local_path: PathBuf,
    candidate: PackageCandidate,
) -> StagedPackage {
    let locator = local_path.display().to_string();
    staged(kind, locator, Some(local_path), candidate)
}

/// `candidate` with its provenance record.
pub(crate) fn staged(
    kind: SourceKind,
    locator: String,
    local_path: Option<PathBuf>,
    candidate: PackageCandidate,
) -> StagedPackage {
    let origin = SourceOrigin {
        kind,
        locator,
        local_path,
        registry: None,
        git_commit: None,
        archive_sha256: candidate.sha256,
        package_id: candidate.manifest.id.clone(),
        package_version: candidate.manifest.version.to_string(),
        retrieved_at: SystemTime::now(),
        signing: SigningStatus::Unsigned,
    };
    StagedPackage { candidate, origin }
}

/// Absolute, link-resolved form of `path` for provenance, without the
/// Windows `\\?\` prefix when the path is an ordinary drive path.
fn canonical(path: &Path) -> Result<PathBuf, SourceError> {
    let resolved = fs::canonicalize(path).map_err(|error| SourceError::from_lookup(path, error))?;
    Ok(simplify_verbatim(resolved))
}

fn simplify_verbatim(path: PathBuf) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path;
    };
    match text.strip_prefix(r"\\?\") {
        Some(rest)
            if rest.len() >= 3
                && rest.as_bytes()[0].is_ascii_alphabetic()
                && &rest[1..3] == r":\" =>
        {
            PathBuf::from(rest)
        }
        _ => path,
    }
}

#[cfg(test)]
mod tests {
    use super::simplify_verbatim;
    use std::path::PathBuf;

    #[test]
    fn verbatim_drive_prefix_is_removed() {
        assert_eq!(
            simplify_verbatim(PathBuf::from(r"\\?\C:\themes\a.glint")),
            PathBuf::from(r"C:\themes\a.glint")
        );
        assert_eq!(
            simplify_verbatim(PathBuf::from(r"\\?\UNC\server\share")),
            PathBuf::from(r"\\?\UNC\server\share")
        );
        assert_eq!(
            simplify_verbatim(PathBuf::from("/home/a")),
            PathBuf::from("/home/a")
        );
    }
}
