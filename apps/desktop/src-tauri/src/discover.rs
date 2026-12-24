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
use glint_registry::{
    Fetcher, Listing, ListingState, Registry, RegistryClient, RegistryConfig, RegistryEntry,
    RegistryError, RegistryErrorCode as C, find, newest,
};
use glint_sources::{SourceError, SourceErrorCode};
use serde::{Deserialize, Serialize};

use crate::bridge::{Bridge, Problem};
use crate::picture;
use crate::sources::{Download, fetch_problem};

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
    /// It is the registry that comes with Glint, at its own address. What a
    /// registry or a theme calls itself has no say in this (MGR-013).
    pub official: bool,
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
}

impl Bridge {
    /// What every registry lists. One that cannot be read says why, next to
    /// its last list if there is one. Needs no core.
    ///
    /// # Errors
    ///
    /// When `config.toml` cannot be read.
    pub fn discover(&self, mode: DiscoverMode) -> Result<Discovered, Problem> {
        let Fetcher { config, client, .. } = self.fetcher()?;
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
        let fetcher = self.fetcher()?;
        let (configured, entry) = listed(&fetcher, registry, id, version)?;
        let path = fetcher
            .client
            .preview(registry, configured, &entry)
            .map_err(|error| registry_problem(&error))?;
        let image = std::fs::read(path).map_err(|error| {
            Problem::bridge_failed(format!("the preview could not be read: {error}"))
        })?;
        picture::redraw(&image)
    }

    /// Download one listed theme into `folder` and check it against what the
    /// list says.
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
    ) -> Result<Download, Problem> {
        self.reachable()?;
        let fetcher = self.fetcher()?;
        let (configured, entry) = listed(&fetcher, registry, id, version)?;
        let fetched = fetcher
            .fetch_entry(registry, configured, &entry, folder)
            .map_err(|error| fetch_problem(&error))?;
        Download::keep(fetched, &fetcher.config, folder)
    }
}

/// The entry the page was shown.
fn listed<'a>(
    fetcher: &'a Fetcher,
    registry: &str,
    id: &str,
    version: &str,
) -> Result<(&'a Registry, RegistryEntry), Problem> {
    let configured = fetcher
        .config
        .get(registry)
        .map_err(|error| registry_problem(&error))?;
    let listing = fetcher
        .client
        .cached(registry, configured)
        .map_or_else(|| fetcher.client.list(registry, configured), Ok)
        .map_err(|error| registry_problem(&error))?;
    let entry =
        find(&listing.index, id, Some(version)).map_err(|error| registry_problem(&error))?;
    Ok((configured, entry.clone()))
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
        official: RegistryConfig::is_bundled(registry),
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
            })
            .collect(),
    }
}

fn seconds(time: SystemTime) -> Option<u64> {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .map(|elapsed| elapsed.as_secs())
}

pub(crate) fn registry_problem(error: &RegistryError) -> Problem {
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

pub(crate) fn source_problem(error: &SourceError) -> Problem {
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
