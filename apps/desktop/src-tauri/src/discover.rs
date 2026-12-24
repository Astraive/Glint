//! What the Discover page shows (MGR-005): the configured registries with the
//! themes they list, one preview at a time, and the theme the user picked as
//! a file on offer.
//!
//! The manager talks to the network, the core never does, exactly like the
//! CLI (`glint theme browse` and `glint theme install`). Nothing here installs
//! anything: a download becomes an offer, which is reviewed and imported like
//! a file that was dropped on the window.

use std::path::Path;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use glint_installer::InstallerFailure;
use glint_ipc::{ImportOrigin, ThemeReviewReply};
use glint_registry::{
    Listing, ListingState, Registry, RegistryClient, RegistryConfig, RegistryEntry, RegistryError,
    RegistryErrorCode as C, Repository, find, newest,
};
use glint_schema::PackageOrigin;
use glint_sources::http::HttpClient;
use glint_sources::{ArtifactSource, SourceError, SourceErrorCode, SourceKind};
use serde::{Deserialize, Serialize};

use crate::bridge::{Bridge, Problem};

/// How to read the registries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiscoverMode {
    /// What is on this computer. Uses no network.
    Cached,
    /// Ask the registries whose list is older than `registry.cache_ttl`.
    Current,
    /// Ask every registry.
    Refresh,
}

/// The answer to the `discover_list` command.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Discovered {
    /// The system the manager runs on: `windows`, `linux` or `macos`.
    pub host: &'static str,
    /// Every configured registry, the default one first.
    pub registries: Vec<RegistryList>,
}

/// One registry and what it lists.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RegistryList {
    /// Its name on this computer.
    pub name: String,
    /// Its configured URL.
    pub url: String,
    /// It is the default registry.
    pub default: bool,
    /// What it calls itself; `null` without a list.
    pub title: Option<String>,
    /// `updated`, `unchanged`, `cached` or `stale`; `null` without a list.
    pub state: Option<&'static str>,
    /// When the server last sent or confirmed the list, in Unix seconds.
    pub synced_at: Option<u64>,
    /// Why there is no list, or why it is not current.
    pub problem: Option<Problem>,
    /// The newest version of every theme.
    pub themes: Vec<ListedTheme>,
}

/// One theme as its registry lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListedTheme {
    /// Package ID.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Version.
    pub version: String,
    /// The systems it is for.
    pub platforms: Vec<&'static str>,
    /// It is published as a `.glint`, the only form that can be installed.
    pub archive: bool,
}

/// What a registry says about a file that was downloaded from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// The registry's name on this computer.
    pub registry: String,
    /// Its configured URL.
    pub url: String,
    /// The package ID it lists.
    pub id: String,
    /// The version it lists.
    pub version: String,
}

impl Listed {
    /// The provenance to record.
    pub fn origin(&self) -> ImportOrigin {
        ImportOrigin::Registry {
            name: self.registry.clone(),
            url: self.url.clone(),
        }
    }

    /// The core's review of the downloaded file, with where it really came
    /// from.
    ///
    /// # Errors
    ///
    /// `GLINT_REGISTRY_NOT_AS_LISTED` when the file is another package than the
    /// registry says. Its digest is right, so the registry is wrong.
    pub fn check(&self, mut review: ThemeReviewReply) -> Result<ThemeReviewReply, Problem> {
        if review.id != self.id || review.version != self.version {
            return Err(registry_problem(&RegistryError::new(
                C::NotAsListed,
                format!(
                    "the registry lists {} {}, but the archive is {} {}",
                    self.id, self.version, review.id, review.version
                ),
            )));
        }
        SourceKind::Registry
            .as_str()
            .clone_into(&mut review.source_kind);
        review.source_locator.clone_from(&self.url);
        if let Ok(origin) = PackageOrigin::registry(&self.url) {
            review.origin = origin.to_string();
        }
        Ok(review)
    }
}

/// The registries of one bridge.
struct Registries {
    config: RegistryConfig,
    client: RegistryClient,
    http: HttpClient,
}

impl Bridge {
    fn registries(&self) -> Result<Registries, Problem> {
        let paths = self.paths()?;
        let config = RegistryConfig::load(paths).map_err(|error| registry_problem(&error))?;
        // `network.offline` is read each time, like the rest of the file.
        let http = if config.offline {
            config.http()
        } else {
            self.http().clone()
        };
        let client = RegistryClient::new(http.clone(), paths, &config);
        Ok(Registries {
            config,
            client,
            http,
        })
    }

    /// What every registry lists. One that cannot be read says why, next to
    /// its last list if there is one. Needs no core.
    ///
    /// # Errors
    ///
    /// When `config.toml` cannot be read.
    pub fn discover(&self, mode: DiscoverMode) -> Result<Discovered, Problem> {
        let Registries { config, client, .. } = self.registries()?;
        // One registry that does not answer must not hold up the others.
        let mut registries = thread::scope(|scope| {
            let client = &client;
            let readers: Vec<_> = config
                .entries
                .iter()
                .map(|(name, registry)| {
                    let reader = scope.spawn(move || read(client, name, registry, mode));
                    (name, registry, reader)
                })
                .collect();
            readers
                .into_iter()
                .map(|(name, registry, reader)| {
                    let read = reader
                        .join()
                        .map_err(|_| Problem::bridge_failed("reading the registry failed"))?;
                    Ok(list(name, registry, *name == config.default, read))
                })
                .collect::<Result<Vec<_>, Problem>>()
        })?;
        registries.sort_by_key(|registry| !registry.default);
        Ok(Discovered {
            host: std::env::consts::OS,
            registries,
        })
    }

    /// The preview image of one listed theme: a PNG, JPEG or WebP file.
    ///
    /// # Errors
    ///
    /// Why there is none.
    pub fn registry_image(
        &self,
        registry: &str,
        id: &str,
        version: &str,
    ) -> Result<Vec<u8>, Problem> {
        let registries = self.registries()?;
        let (configured, entry) = registries.listed(registry, id, version)?;
        let path = registries
            .client
            .preview(registry, configured, &entry)
            .map_err(|error| registry_problem(&error))?;
        std::fs::read(path).map_err(|error| {
            Problem::bridge_failed(format!("the preview could not be read: {error}"))
        })
    }

    /// Download one listed theme into `folder` as `<id>-<version>.glint` and
    /// check it against the digest in the list.
    ///
    /// # Errors
    ///
    /// Why the core does not answer (a download without it would be for
    /// nothing), or why the theme could not be downloaded. Nothing is left in
    /// `folder` then.
    pub fn download(
        &self,
        registry: &str,
        id: &str,
        version: &str,
        folder: &Path,
    ) -> Result<(std::path::PathBuf, Listed), Problem> {
        self.reachable()?;
        let registries = self.registries()?;
        let (configured, entry) = registries.listed(registry, id, version)?;
        if !is_archive(&entry) {
            return Err(source_problem(&SourceError::Unsupported {
                kind: SourceKind::Git,
                note: "the registry lists a directory of its repository, not a .glint; \
                       `glint theme install` can read one, the manager cannot yet",
            }));
        }
        let url = Repository::from(configured)
            .file_url(&entry.path)
            .map_err(|error| registry_problem(&error))?;
        let digest = entry.integrity.as_str().trim_start_matches("sha256:");
        let download = ArtifactSource::new(registries.http.clone())
            .download(&url, Some(digest), folder)
            .map_err(|error| source_problem(&error))?;
        let path = folder.join(format!("{}-{}.glint", entry.id, entry.version));
        std::fs::rename(download.path(), &path).map_err(|error| {
            Problem::bridge_failed(format!("the download could not be kept: {error}"))
        })?;
        let listed = Listed {
            registry: registry.to_owned(),
            url: configured.url.clone(),
            id: entry.id,
            version: entry.version.to_string(),
        };
        Ok((path, listed))
    }
}

impl Registries {
    /// The entry the page was shown.
    fn listed(
        &self,
        registry: &str,
        id: &str,
        version: &str,
    ) -> Result<(&Registry, RegistryEntry), Problem> {
        let configured = self
            .config
            .get(registry)
            .map_err(|error| registry_problem(&error))?;
        let listing = self
            .client
            .cached(registry, configured)
            .map_or_else(|| self.client.list(registry, configured), Ok)
            .map_err(|error| registry_problem(&error))?;
        let entry = find(&listing.index, id, Some(version))
            .map_err(|error| registry_problem(&error))?
            .clone();
        Ok((configured, entry))
    }
}

/// A list and what is wrong with it, or why there is none.
type Read = (Option<Listing>, Option<RegistryError>);

fn read(client: &RegistryClient, name: &str, registry: &Registry, mode: DiscoverMode) -> Read {
    let answer = match mode {
        DiscoverMode::Cached => return (client.cached(name, registry), None),
        DiscoverMode::Current => client.list(name, registry),
        DiscoverMode::Refresh => client.refresh(name, registry),
    };
    match answer {
        Ok(listing) => {
            let problem = listing.problem.clone();
            (Some(listing), problem)
        }
        // What was listed before is still there to look at.
        Err(error) => {
            let cached = client.cached(name, registry).map(|mut listing| {
                listing.state = ListingState::Stale;
                listing
            });
            (cached, Some(error))
        }
    }
}

fn list(name: &str, registry: &Registry, default: bool, (listing, error): Read) -> RegistryList {
    RegistryList {
        name: name.to_owned(),
        url: registry.url.clone(),
        default,
        title: listing.as_ref().map(|listing| listing.index.name.clone()),
        state: listing.as_ref().map(|listing| listing.state.as_str()),
        synced_at: listing
            .as_ref()
            .and_then(|listing| seconds(listing.synced_at)),
        problem: error.as_ref().map(registry_problem),
        themes: listing
            .iter()
            .flat_map(|listing| newest(&listing.index))
            .map(|entry| ListedTheme {
                id: entry.id.clone(),
                name: entry.name.clone(),
                version: entry.version.to_string(),
                platforms: entry.platforms.iter().map(|p| p.as_str()).collect(),
                archive: is_archive(entry),
            })
            .collect(),
    }
}

fn is_archive(entry: &RegistryEntry) -> bool {
    entry.path.ends_with(".glint")
}

fn seconds(time: SystemTime) -> Option<u64> {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .map(|elapsed| elapsed.as_secs())
}

fn registry_problem(error: &RegistryError) -> Problem {
    let (category, failure) = match error.code() {
        C::Timeout => ("timeout", Some(InstallerFailure::DownloadFailed)),
        C::Offline | C::DownloadFailed => ("unavailable", Some(InstallerFailure::DownloadFailed)),
        C::AuthRequired => ("permission-denied", Some(InstallerFailure::AuthRequired)),
        C::HostUnsupported => ("unsupported", None),
        C::NotSynced | C::NoIndex => ("unavailable", None),
        _ => ("failure", None),
    };
    Problem {
        category,
        failure: failure.map(|class| class.as_str().to_owned()),
        ..Problem::own(error.code().as_str(), error.to_string())
    }
}

fn source_problem(error: &SourceError) -> Problem {
    let category = match error.code() {
        SourceErrorCode::Timeout => "timeout",
        SourceErrorCode::Offline
        | SourceErrorCode::DownloadFailed
        | SourceErrorCode::RemoteNotFound => "unavailable",
        SourceErrorCode::AuthRequired | SourceErrorCode::PermissionDenied => "permission-denied",
        SourceErrorCode::Unsupported => "unsupported",
        _ => "failure",
    };
    let code = error.code().as_str();
    let text = error.to_string();
    // The library's text starts with the code, which has its own field here.
    let message = text
        .strip_prefix(code)
        .and_then(|rest| rest.strip_prefix(": "))
        .unwrap_or(&text);
    Problem {
        category,
        failure: InstallerFailure::of_source(error).map(|class| class.as_str().to_owned()),
        ..Problem::own(code, message)
    }
}
