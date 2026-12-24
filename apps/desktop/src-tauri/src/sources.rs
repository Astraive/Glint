//! Themes from an address the user gives, and newer versions of installed ones
//! (MGR-006): what is there, the download as a file on offer, and a new
//! registry. The code that asks the sources is `glint_registry::Fetcher`, the
//! same as for `glint theme install` and `glint theme update`; the core
//! compares, installs and moves the profiles.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glint_ipc::{
    GlintRequest, ImportOrigin, ResponseBody, ThemeReviewReply, ThemeUpdateReply, UpdateApproval,
    UpdatePackage,
};
use glint_registry::{
    FetchError, Fetched, Fetcher, InstalledRelease, Newer, RegistryConfig, RegistryEdit,
    RegistryErrorCode, Repository, RepositoryKind, newest,
};
use glint_schema::PackageOrigin;
use glint_sources::git::Credentials;
use glint_sources::http::HttpClient;
use glint_sources::{RemoteOrigin, SourceUrlError, ThemeSource, parse_theme_source};
use semver::Version;
use serde::Serialize;

use crate::bridge::{Bridge, Problem, unexpected};
use crate::discover::{registry_problem, source_problem};
use crate::files::Offer;

/// The code when the configuration allows themes from registries only.
pub const GIT_NOT_ALLOWED: &str = "GLINT_DESKTOP_GIT_NOT_ALLOWED";
/// The code for an address that names something on this computer.
pub const NOT_AN_ADDRESS: &str = "GLINT_DESKTOP_NOT_AN_ADDRESS";

/// A downloaded theme in a private folder, and where it came from.
#[derive(Debug, Clone)]
pub struct Download {
    /// The archive.
    pub path: PathBuf,
    /// Where it came from.
    pub origin: RemoteOrigin,
    /// That is the registry that comes with Glint, by its address.
    pub official: bool,
}

impl Download {
    /// Give the download in `folder` the ending that the core expects. The
    /// folder removes it, not `fetched`.
    pub(crate) fn keep(
        fetched: Fetched,
        config: &RegistryConfig,
        folder: &Path,
    ) -> Result<Self, Problem> {
        let path = folder.join("theme.glint");
        std::fs::rename(fetched.archive.path(), &path).map_err(|error| {
            Problem::bridge_failed(format!("the download could not be kept: {error}"))
        })?;
        let official = match &fetched.origin {
            RemoteOrigin::Registry { name, .. } => {
                config.get(name).is_ok_and(RegistryConfig::is_bundled)
            }
            _ => false,
        };
        Ok(Self {
            path,
            origin: fetched.origin,
            official,
        })
    }
}

/// What is at an address. Only the small files that say so were read, and
/// nothing they say was checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceFound {
    /// `theme` or `registry`.
    pub kind: &'static str,
    /// The whole address, as Glint understood it.
    pub address: String,
    /// The server that is asked.
    pub host: String,
    /// `registry`, `git` or `artifact-url`.
    pub source_kind: &'static str,
    /// The branch, tag or commit that the address names.
    pub reference: Option<String>,
    /// The directory of the repository that the address names.
    pub directory: Option<String>,
    /// The theme's ID, when that is known before the download.
    pub id: Option<String>,
    /// The theme's version, likewise.
    pub version: Option<String>,
    /// What a registry calls itself.
    pub name: Option<String>,
    /// How many themes a registry lists.
    pub themes: Option<usize>,
}

/// What the source of an installed theme has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum UpdateLook {
    /// It came from a file: there is nowhere to look.
    NoSource,
    /// The installed version is the newest.
    Current,
    /// Its source has something else under the same version.
    Changed,
    /// A newer version. It is on offer and not installed.
    Available {
        /// The downloaded file.
        offer: Offer,
        /// What the update would change, from the core.
        update: Box<ThemeUpdateReply>,
    },
}

/// A newer version that was downloaded, and what the core says about it.
pub type Available = (Download, Box<ThemeUpdateReply>);

/// [`UpdateLook`] before a newer version is on offer.
#[derive(Debug)]
pub enum Looked {
    /// There is nothing newer.
    Nothing(UpdateLook),
    /// There is.
    Newer(Available),
}

impl Bridge {
    /// The client for the configured registries and any other source.
    pub(crate) fn fetcher(&self) -> Result<Fetcher, Problem> {
        let paths = self.paths()?;
        let config = RegistryConfig::load(paths).map_err(|error| registry_problem(&error))?;
        let http = self.http_for(&config);
        // The manager's window exists on Windows only (ADR 0002); elsewhere
        // this finds nothing.
        let credentials = Arc::new(|host: &str| {
            let (username, password) = glint_windows::git_credentials(host)?;
            Some(Credentials { username, password })
        });
        Ok(Fetcher::new(paths, config, http, credentials))
    }

    /// `network.offline` is read each time, like the rest of the file.
    fn http_for(&self, config: &RegistryConfig) -> HttpClient {
        if config.offline {
            config.http()
        } else {
            self.http().clone()
        }
    }

    /// What is at `address`: a theme or a registry. Downloads neither.
    ///
    /// # Errors
    ///
    /// Why the address is refused or its server did not answer.
    pub fn look_at(&self, address: &str) -> Result<SourceFound, Problem> {
        let source = parse(address)?;
        let fetcher = self.fetcher()?;
        let found = |url: &str, source_kind| SourceFound {
            kind: "theme",
            address: source.to_string(),
            host: host(url),
            source_kind,
            reference: None,
            directory: None,
            id: None,
            version: None,
            name: None,
            themes: None,
        };
        match &source {
            ThemeSource::ArtifactUrl { url, .. } => Ok(found(url, "artifact-url")),
            ThemeSource::Registry {
                registry,
                package,
                version,
            } => {
                let (configured, entry) = fetcher
                    .listed(registry, package, version.as_deref())
                    .map_err(|error| registry_problem(&error))?;
                Ok(SourceFound {
                    id: Some(entry.id),
                    version: Some(entry.version.to_string()),
                    ..found(&configured.url, "registry")
                })
            }
            ThemeSource::Git {
                url,
                reference,
                subpath,
            } => {
                let mut there = found(url, "git");
                there.reference.clone_from(reference);
                there.directory.clone_from(subpath);
                let repository = Repository {
                    url: url.clone(),
                    reference: reference.clone(),
                    subpath: subpath.clone(),
                };
                match repository.classify(&self.http_for(&fetcher.config)) {
                    Ok(RepositoryKind::Registry(index)) => {
                        there.kind = "registry";
                        there.themes = Some(newest(&index).len());
                        there.name = Some(index.name);
                    }
                    Ok(RepositoryKind::Theme { id, version }) => {
                        there.id = Some(id);
                        there.version = Some(version);
                    }
                    // A server without such files, or a private repository:
                    // only the download tells.
                    Err(error)
                        if matches!(
                            error.code(),
                            RegistryErrorCode::HostUnsupported
                                | RegistryErrorCode::NoIndex
                                | RegistryErrorCode::AuthRequired
                        ) => {}
                    Err(error) => return Err(registry_problem(&error)),
                }
                Ok(there)
            }
            ThemeSource::LocalArchive { .. } | ThemeSource::LocalDirectory { .. } => {
                Err(not_an_address())
            }
        }
    }

    /// Download the theme at `address` into `folder`.
    ///
    /// # Errors
    ///
    /// Why the core does not answer, or why there is no theme. Nothing is left
    /// in `folder` then.
    pub fn download_from(&self, address: &str, folder: &Path) -> Result<Download, Problem> {
        let source = parse(address)?;
        self.reachable()?;
        let fetcher = self.fetcher()?;
        let fetched = fetcher
            .fetch(&source, folder)
            .map_err(|error| fetch_problem(&error))?;
        Download::keep(fetched, &fetcher.config, folder)
    }

    /// Add the registry at `address` as `name` to `config.toml`, after its
    /// index was read.
    ///
    /// # Errors
    ///
    /// Why it was not added; `config.toml` is unchanged then.
    pub fn add_registry(&self, name: &str, address: &str) -> Result<(), Problem> {
        let source = parse(address)?;
        let repository = Repository::of_source(&source).ok_or_else(not_an_address)?;
        let paths = self.paths()?;
        let problem = |error| registry_problem(&error);
        let edit = RegistryEdit::add(paths, name, &repository).map_err(problem)?;
        edit.read_index(paths, name, &self.http_for(&edit.config))
            .map_err(problem)?;
        edit.save().map_err(problem)?;
        Ok(())
    }

    /// Ask the source of the installed release `digest` for a newer version. One
    /// is downloaded into `folder`, and the core says what it would change.
    ///
    /// # Errors
    ///
    /// Why the core or the source did not answer.
    pub fn look_for_update(&self, digest: &str, folder: &Path) -> Result<Looked, Problem> {
        let installed = self.themes()?.packages;
        let package = installed
            .iter()
            .find(|package| package.digest == digest)
            .ok_or_else(|| {
                Problem::own("GLINT_INSTALL_NOT_INSTALLED", "the theme is not installed")
            })?;
        let version = Version::parse(&package.version).map_err(|error| {
            Problem::bridge_failed(format!("the installed version cannot be compared: {error}"))
        })?;
        let fetcher = self.fetcher()?;
        let newer = fetcher
            .newer(
                InstalledRelease {
                    id: &package.id,
                    version: &version,
                    digest: &package.digest,
                    origin: &package.origin,
                    locator: &package.source_locator,
                    commit: package.commit.as_deref(),
                },
                folder,
            )
            .map_err(|error| fetch_problem(&error))?;
        Ok(match newer {
            Newer::NoSource => Looked::Nothing(UpdateLook::NoSource),
            Newer::Current => Looked::Nothing(UpdateLook::Current),
            Newer::Changed => Looked::Nothing(UpdateLook::Changed),
            Newer::Available { fetched, .. } => {
                let download = Download::keep(*fetched, &fetcher.config, folder)?;
                let update = self.update(digest, Some(&download), None)?;
                Looked::Newer((download, Box::new(update)))
            }
        })
    }

    /// `theme-update`: without `approval` what it would change, with it the
    /// change. `to` is the downloaded version; without one it is the version
    /// that the last update replaced.
    ///
    /// # Errors
    ///
    /// Why the core did not answer or refused; nothing changed then.
    pub fn update(
        &self,
        digest: &str,
        to: Option<&Download>,
        approval: Option<UpdateApproval>,
    ) -> Result<ThemeUpdateReply, Problem> {
        let request = GlintRequest::ThemeUpdate {
            theme: digest.to_owned(),
            package: to.map(|download| UpdatePackage {
                path: download.path.to_string_lossy().into_owned(),
                origin: import_origin(&download.origin),
            }),
            approval,
        };
        match self.operate(request)? {
            ResponseBody::ThemeUpdated(reply) => Ok(*reply),
            _ => Err(unexpected()),
        }
    }
}

/// The provenance to record for a download.
pub fn import_origin(origin: &RemoteOrigin) -> ImportOrigin {
    match origin {
        RemoteOrigin::Artifact { url } => ImportOrigin::ArtifactUrl { url: url.clone() },
        RemoteOrigin::Registry { name, url } => ImportOrigin::Registry {
            name: name.clone(),
            url: url.clone(),
        },
        RemoteOrigin::Git {
            url,
            reference,
            subpath,
            commit,
        } => ImportOrigin::Git {
            url: url.clone(),
            reference: reference.clone(),
            subpath: subpath.clone(),
            commit: commit.clone(),
        },
    }
}

/// The core's review of a downloaded file, which it knows only as a file on
/// this computer, with where it really came from.
pub fn disclose(mut review: ThemeReviewReply, origin: &RemoteOrigin) -> ThemeReviewReply {
    origin.kind().as_str().clone_into(&mut review.source_kind);
    review.source_locator = origin.locator();
    let identity = match origin {
        RemoteOrigin::Artifact { url } => PackageOrigin::artifact(url),
        RemoteOrigin::Registry { url, .. } => PackageOrigin::registry(url),
        RemoteOrigin::Git { url, subpath, .. } => PackageOrigin::git(url, subpath.as_deref()),
    };
    if let Ok(identity) = identity {
        review.origin = identity.to_string();
    }
    review
}

fn parse(address: &str) -> Result<ThemeSource, Problem> {
    match parse_theme_source(address.trim()) {
        Ok(ThemeSource::LocalArchive { .. } | ThemeSource::LocalDirectory { .. }) => {
            Err(not_an_address())
        }
        Ok(source) => Ok(source),
        Err(error) => Err(address_problem(&error)),
    }
}

fn not_an_address() -> Problem {
    Problem::own(
        NOT_AN_ADDRESS,
        "give the https address of a Git repository or of a .glint file",
    )
}

fn address_problem(error: &SourceUrlError) -> Problem {
    let code = error.code().as_str();
    let text = error.to_string();
    let message = text
        .strip_prefix(code)
        .and_then(|rest| rest.strip_prefix(": "))
        .unwrap_or(&text);
    Problem::own(code, message)
}

pub(crate) fn fetch_problem(error: &FetchError) -> Problem {
    match error {
        FetchError::Registry(error) => registry_problem(error),
        FetchError::Source(error) => source_problem(error),
        FetchError::Address(error) => address_problem(error),
        FetchError::GitNotAllowed => Problem {
            category: "permission-denied",
            ..Problem::own(GIT_NOT_ALLOWED, error.to_string())
        },
        _ => not_an_address(),
    }
}

/// The server of an `https` URL.
fn host(url: &str) -> String {
    let rest = url.strip_prefix("https://").unwrap_or(url);
    rest.split('/').next().unwrap_or(rest).to_owned()
}
