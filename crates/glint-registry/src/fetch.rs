//! Downloading a theme from wherever it is, and asking the source of an
//! installed one for a newer version (SRC-005, SRC-003, INS-008). The CLI and the
//! manager use the same code, so both refuse the same things.
//!
//! Nothing here installs anything. A source is looked for only where a theme
//! came from (ADR 0006), and only asked about that theme.

use std::fmt;
use std::path::Path;

use glint_schema::{PackageOrigin, Registry, RegistryEntry};
use glint_sources::git::CredentialLookup;
use glint_sources::http::HttpClient;
use glint_sources::{
    ArtifactSource, Download, GitSource, RemoteOrigin, SourceError, SourceUrlError, ThemeSource,
    parse_theme_source, stage_download,
};
use glint_storage::GlintPaths;
use semver::Version;

use crate::{RegistryClient, RegistryConfig, RegistryError, RegistryErrorCode, Repository, find};

/// A downloaded theme, not installed.
#[derive(Debug)]
pub struct Fetched {
    /// The archive, in a private file that is removed with this.
    pub archive: Download,
    /// Where it came from.
    pub origin: RemoteOrigin,
}

/// Why a theme could not be downloaded.
#[derive(Debug)]
#[non_exhaustive]
pub enum FetchError {
    /// The registry, its index or what it lists.
    Registry(RegistryError),
    /// The server, the archive or the repository.
    Source(SourceError),
    /// The address that an installed theme was recorded with.
    Address(SourceUrlError),
    /// `packages.allow_external_git` is off.
    GitNotAllowed,
    /// The source is on this computer: nothing to download.
    Local,
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Registry(error) => error.fmt(f),
            Self::Source(error) => error.fmt(f),
            Self::Address(error) => error.fmt(f),
            Self::GitNotAllowed => f.write_str(
                "packages.allow_external_git is off in config.toml: themes come from \
                 registries only; nothing was downloaded",
            ),
            Self::Local => f.write_str("this is a file on this computer"),
        }
    }
}

impl std::error::Error for FetchError {}

impl From<RegistryError> for FetchError {
    fn from(error: RegistryError) -> Self {
        Self::Registry(error)
    }
}

impl From<SourceError> for FetchError {
    fn from(error: SourceError) -> Self {
        Self::Source(error)
    }
}

/// An installed release, as far as its source is concerned.
#[derive(Debug, Clone, Copy)]
pub struct InstalledRelease<'a> {
    /// Its package ID.
    pub id: &'a str,
    /// Its version.
    pub version: &'a Version,
    /// Lowercase hexadecimal SHA-256 of its archive.
    pub digest: &'a str,
    /// Its package origin (ADR 0006).
    pub origin: &'a str,
    /// Its source string.
    pub locator: &'a str,
    /// The Git commit it is from.
    pub commit: Option<&'a str>,
}

/// What the source of an installed theme has.
#[derive(Debug)]
pub enum Newer {
    /// It is a file that was imported: there is nowhere to look.
    NoSource,
    /// The installed version is the newest.
    Current,
    /// The same version has another content now, or it is another theme. Glint
    /// never replaces an installed version (ADR 0006).
    Changed,
    /// A newer version, downloaded and not installed.
    Available {
        /// The download.
        fetched: Box<Fetched>,
        /// What `glint theme install` takes to install it.
        source: String,
    },
}

/// Downloads themes from registries, links and Git repositories.
#[derive(Debug)]
pub struct Fetcher {
    /// The configured registries.
    pub config: RegistryConfig,
    /// Their indexes.
    pub client: RegistryClient,
    http: HttpClient,
    git: GitSource,
}

impl Fetcher {
    /// With the caches of `paths`. `credentials` signs in to a Git server that
    /// asks for it.
    pub fn new(
        paths: &GlintPaths,
        config: RegistryConfig,
        http: HttpClient,
        credentials: CredentialLookup,
    ) -> Self {
        Self {
            client: RegistryClient::new(http.clone(), paths, &config),
            git: GitSource::new(http.clone(), paths.cache_dir().join("git"))
                .with_credentials(credentials),
            config,
            http,
        }
    }

    /// The registry `name` and the entry that `package` names in it; the newest
    /// version without one.
    ///
    /// # Errors
    ///
    /// Those of [`RegistryClient::list`] and [`find`].
    pub fn listed(
        &self,
        name: &str,
        package: &str,
        version: Option<&str>,
    ) -> Result<(&Registry, RegistryEntry), RegistryError> {
        let registry = self.config.get(name)?;
        let listing = self.client.list(name, registry)?;
        let entry = find(&listing.index, package, version)?;
        Ok((registry, entry.clone()))
    }

    /// Download the theme at `source` into the private directory `dir`.
    ///
    /// # Errors
    ///
    /// [`FetchError`]. Nothing is left in `dir` then.
    pub fn fetch(&self, source: &ThemeSource, dir: &Path) -> Result<Fetched, FetchError> {
        match source {
            ThemeSource::ArtifactUrl { url, sha256 } => Ok(Fetched {
                archive: self.download(url, sha256.as_deref(), dir)?,
                origin: RemoteOrigin::of_link(url),
            }),
            ThemeSource::Registry {
                registry,
                package,
                version,
            } => {
                let (configured, entry) = self.listed(registry, package, version.as_deref())?;
                self.fetch_entry(registry, configured, &entry, dir)
            }
            ThemeSource::Git {
                url,
                reference,
                subpath,
            } => {
                self.allow_git()?;
                let found =
                    self.git
                        .download(url, reference.as_deref(), subpath.as_deref(), dir)?;
                Ok(Fetched {
                    archive: found.archive,
                    origin: found.origin,
                })
            }
            ThemeSource::LocalArchive { .. } | ThemeSource::LocalDirectory { .. } => {
                Err(FetchError::Local)
            }
        }
    }

    /// Download the theme that `entry` of the registry `name` lists: a
    /// `.glint`, or a directory of the registry's repository, whose `.glint` is
    /// made here and must be the listed one too.
    ///
    /// # Errors
    ///
    /// [`RegistryErrorCode::NotAsListed`] when the archive is another package
    /// than its registry says, and those of [`fetch`](Self::fetch).
    pub fn fetch_entry(
        &self,
        name: &str,
        registry: &Registry,
        entry: &RegistryEntry,
        dir: &Path,
    ) -> Result<Fetched, FetchError> {
        let repository = Repository::from(registry);
        let expected = entry.integrity.as_str().trim_start_matches("sha256:");
        let archive = if entry.path.ends_with(".glint") {
            self.download(&repository.file_url(&entry.path)?, Some(expected), dir)?
        } else {
            let directory = match &repository.subpath {
                Some(base) => format!("{base}/{}", entry.path),
                None => entry.path.clone(),
            };
            let reference = repository.reference.as_deref();
            let found = self
                .git
                .download(&repository.url, reference, Some(&directory), dir)?;
            if found.archive.sha256() != expected {
                return Err(FetchError::Source(SourceError::HashMismatch {
                    expected: expected.to_owned(),
                    found: found.archive.sha256().to_owned(),
                }));
            }
            found.archive
        };
        let origin = RemoteOrigin::Registry {
            name: name.to_owned(),
            url: registry.url.clone(),
        };
        // Its digest is right, so when it is another package the registry is
        // wrong.
        let staged = stage_download(archive.path(), &origin, dir)?;
        let manifest = &staged.candidate.manifest;
        if manifest.id != entry.id || manifest.version != entry.version {
            return Err(FetchError::Registry(RegistryError::new(
                RegistryErrorCode::NotAsListed,
                format!(
                    "the registry lists {} {}, but the archive is {} {}; nothing was installed",
                    entry.id, entry.version, manifest.id, manifest.version
                ),
            )));
        }
        Ok(Fetched { archive, origin })
    }

    /// Ask the source of `installed` for a newer version and download it into
    /// the private directory `dir`.
    ///
    /// # Errors
    ///
    /// [`RegistryErrorCode::UnknownRegistry`] when the registry it came from is
    /// not configured any more, and those of [`fetch`](Self::fetch).
    pub fn newer(&self, installed: InstalledRelease<'_>, dir: &Path) -> Result<Newer, FetchError> {
        let (fetched, source) = if let Some(url) = installed.origin.strip_prefix("registry:") {
            let (name, registry) = self
                .config
                .entries
                .iter()
                .find(|(_, registry)| {
                    PackageOrigin::registry(&registry.url)
                        .is_ok_and(|origin| origin.as_str() == installed.origin)
                })
                .ok_or_else(|| {
                    RegistryError::new(
                        RegistryErrorCode::UnknownRegistry,
                        format!("no configured registry is at {url}, where it came from"),
                    )
                })?;
            let listing = self.client.refresh(name, registry)?;
            let entry = find(&listing.index, installed.id, None)?;
            if entry.version <= *installed.version {
                let listed = entry.integrity.as_str().trim_start_matches("sha256:");
                let same = listed == installed.digest;
                return Ok(if entry.version == *installed.version && !same {
                    Newer::Changed
                } else {
                    Newer::Current
                });
            }
            (
                self.fetch_entry(name, registry, entry, dir)?,
                format!("{name}/{}", installed.id),
            )
        } else if installed.origin == PackageOrigin::local().as_str() {
            return Ok(Newer::NoSource);
        } else {
            let source = parse_theme_source(installed.locator).map_err(FetchError::Address)?;
            if let ThemeSource::Git { url, reference, .. } = &source {
                self.allow_git()?;
                let commit = self.git.resolve(url, reference.as_deref())?;
                if installed.commit == Some(commit.as_str()) {
                    return Ok(Newer::Current);
                }
            }
            (self.fetch(&source, dir)?, installed.locator.to_owned())
        };
        if fetched.archive.sha256() == installed.digest {
            return Ok(Newer::Current);
        }
        let staged = stage_download(fetched.archive.path(), &fetched.origin, dir)?;
        let manifest = &staged.candidate.manifest;
        Ok(if manifest.id != installed.id {
            Newer::Changed
        } else if manifest.version > *installed.version {
            Newer::Available {
                fetched: Box::new(fetched),
                source,
            }
        } else if manifest.version < *installed.version {
            Newer::Current
        } else {
            Newer::Changed
        })
    }

    /// Whether themes may come from a repository that no registry lists; asked
    /// before its server is.
    fn allow_git(&self) -> Result<(), FetchError> {
        if self.config.allow_external_git {
            Ok(())
        } else {
            Err(FetchError::GitNotAllowed)
        }
    }

    fn download(
        &self,
        url: &str,
        sha256: Option<&str>,
        dir: &Path,
    ) -> Result<Download, SourceError> {
        ArtifactSource::new(self.http.clone()).download(url, sha256, dir)
    }
}
