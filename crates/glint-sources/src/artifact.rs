//! Remote `.glint` archives (SRC-005): a direct `https` link, or the archive a
//! registry entry names.
//!
//! A download goes to a private file first, hashed on the way and never larger
//! than a package may be. Only when it has the expected SHA-256, if one is
//! known, does the strict package reader open it. The reader takes its own
//! copy and hashes it again, so the bytes that are installed are the bytes
//! that were checked.

use std::path::Path;
use std::time::Duration;

use glint_package::{PackageLimits, inspect_archive_in};
use tempfile::TempPath;

use crate::http::{Answer, HttpClient};
use crate::local::staged;
use crate::{PackageSource, SourceError, SourceKind, StagedPackage, ThemeSource, to_hex};

/// How long a whole download may take.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// Where a downloaded archive came from, for its provenance record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteOrigin {
    /// A direct link.
    Artifact {
        /// The canonical `https` URL the user gave, without its query.
        url: String,
    },
    /// An entry of a registry.
    Registry {
        /// The registry's name on this computer.
        name: String,
        /// The registry's configured URL, which identifies it (ADR 0006).
        url: String,
    },
    /// A directory of a Git repository.
    Git {
        /// The canonical `https` URL of the repository.
        url: String,
        /// The branch, tag or commit the user named.
        reference: Option<String>,
        /// The directory; `None` is the root.
        subpath: Option<String>,
        /// The commit that was read, in lowercase hexadecimal.
        commit: String,
    },
}

impl RemoteOrigin {
    /// The origin of what the canonical `https` link `url` leads to. A query
    /// is left out: it says how to get the file this time, often with a token,
    /// and neither identifies the theme nor belongs in a record.
    pub fn of_link(url: &str) -> Self {
        let url = url.split_once('?').map_or(url, |(address, _)| address);
        Self::Artifact { url: url.into() }
    }

    /// The kind that is recorded for it.
    pub fn kind(&self) -> SourceKind {
        match self {
            Self::Artifact { .. } => SourceKind::ArtifactUrl,
            Self::Registry { .. } => SourceKind::Registry,
            Self::Git { .. } => SourceKind::Git,
        }
    }

    /// The source string that is recorded for it, which says where to look for
    /// an update.
    pub fn locator(&self) -> String {
        match self {
            Self::Artifact { url } | Self::Registry { url, .. } => url.clone(),
            Self::Git {
                url,
                reference,
                subpath,
                ..
            } => match (reference.as_deref(), subpath) {
                (None, None) => url.clone(),
                (reference, None) => format!("{url}#{}", reference.unwrap_or("HEAD")),
                (reference, Some(subpath)) => {
                    format!("{url}#{}:{subpath}", reference.unwrap_or("HEAD"))
                }
            },
        }
    }
}

/// A downloaded archive in a private temporary file, removed on drop.
#[derive(Debug)]
pub struct Download {
    path: TempPath,
    sha256: String,
}

impl Download {
    pub(crate) fn new(path: TempPath, sha256: String) -> Self {
        Self { path, sha256 }
    }

    /// Where the file is.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Its lowercase hexadecimal SHA-256.
    pub fn sha256(&self) -> &str {
        &self.sha256
    }
}

/// Resolver for [`ThemeSource::ArtifactUrl`].
#[derive(Debug, Clone, Default)]
pub struct ArtifactSource {
    http: HttpClient,
    limits: PackageLimits,
}

impl ArtifactSource {
    /// A resolver that downloads with `http`, with the default limits.
    pub fn new(http: HttpClient) -> Self {
        Self {
            http,
            limits: PackageLimits::default(),
        }
    }

    /// A resolver using explicit package limits.
    pub fn with_limits(http: HttpClient, limits: PackageLimits) -> Self {
        Self { http, limits }
    }

    /// Download the archive at `url` into a new private file in `dir`, and
    /// check it against `sha256` (lowercase hexadecimal) when given.
    ///
    /// # Errors
    ///
    /// [`SourceError::Download`], [`SourceError::HashMismatch`], or
    /// [`SourceError::Io`]. Nothing is left in `dir` then.
    pub fn download(
        &self,
        url: &str,
        sha256: Option<&str>,
        dir: &Path,
    ) -> Result<Download, SourceError> {
        let mut file = tempfile::Builder::new()
            .prefix("download-")
            .suffix(".glint")
            .tempfile_in(dir)
            .map_err(|source| SourceError::Io {
                context: "create a file for the download",
                source,
            })?;
        let Answer::Content(content) = self.http.get(url, None, DOWNLOAD_TIMEOUT)? else {
            unreachable!("only a request with an ETag is answered with \"not modified\"");
        };
        let copied = content.copy_to(&mut file, self.limits.max_archive_bytes)?;
        let found = to_hex(&copied.sha256);
        match sha256 {
            Some(expected) if expected != found => Err(SourceError::HashMismatch {
                expected: expected.to_owned(),
                found,
            }),
            // Closed, so that any other process can open it.
            _ => Ok(Download::new(file.into_temp_path(), found)),
        }
    }
}

impl PackageSource for ArtifactSource {
    fn supports(&self, kind: SourceKind) -> bool {
        kind == SourceKind::ArtifactUrl
    }

    fn stage(
        &self,
        source: &ThemeSource,
        staging_root: &Path,
    ) -> Result<StagedPackage, SourceError> {
        let ThemeSource::ArtifactUrl { url, sha256 } = source else {
            return Err(SourceError::Unsupported {
                kind: source.kind(),
                note: "this resolver downloads .glint links only",
            });
        };
        let download = self.download(url, sha256.as_deref(), staging_root)?;
        let origin = RemoteOrigin::of_link(url);
        stage_with(download.path(), &origin, &self.limits, staging_root)
    }
}

/// Stage the downloaded archive `path` as a package from `origin`, through the
/// same strict reader as every other package.
///
/// # Errors
///
/// Those of [`PackageSource::stage`].
pub fn stage_download(
    path: &Path,
    origin: &RemoteOrigin,
    staging_root: &Path,
) -> Result<StagedPackage, SourceError> {
    stage_with(path, origin, &PackageLimits::default(), staging_root)
}

pub(crate) fn stage_with(
    path: &Path,
    origin: &RemoteOrigin,
    limits: &PackageLimits,
    staging_root: &Path,
) -> Result<StagedPackage, SourceError> {
    let candidate = inspect_archive_in(path, limits, staging_root)?;
    let mut staged = staged(origin.kind(), origin.locator(), None, candidate);
    match origin {
        RemoteOrigin::Artifact { .. } => {}
        RemoteOrigin::Registry { name, .. } => staged.origin.registry = Some(name.clone()),
        RemoteOrigin::Git { commit, .. } => staged.origin.git_commit = Some(commit.clone()),
    }
    Ok(staged)
}
