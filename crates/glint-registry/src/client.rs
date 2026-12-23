//! The index of a registry, from its cache or the network (REG-001), and one
//! preview image at a time (REG-004).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use glint_schema::{
    MAX_REGISTRY_INDEX_BYTES, Registry, RegistryEntry, RegistryIndex, parse_registry_index,
};
use glint_sources::http::{Answer, HttpClient};
use glint_storage::GlintPaths;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::config::{RegistryConfig, replace_file};
use crate::error::{RegistryError, RegistryErrorCode};
use crate::repository::{FILE_TIMEOUT, Repository};

/// Largest accepted preview image, in bytes (8 MiB).
pub const PREVIEW_MAX_BYTES: u64 = 8 * 1024 * 1024;

const CACHE_VERSION: u64 = 1;
const PREVIEW_EXTENSIONS: [&str; 3] = ["png", "jpg", "webp"];

/// Where a [`Listing`] comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ListingState {
    /// Downloaded now.
    Updated,
    /// The server confirmed that the cached index is the current one.
    Unchanged,
    /// The cached index, which is younger than `registry.cache_ttl` or is not
    /// refreshed because `registry.auto_sync` is off. Nobody was asked.
    Cached,
    /// The cached index, because refreshing it failed
    /// ([`Listing::problem`]), for example without a network.
    Stale,
}

impl ListingState {
    /// The stable name, e.g. `stale`.
    pub const fn as_str(self) -> &'static str {
        match self {
            ListingState::Updated => "updated",
            ListingState::Unchanged => "unchanged",
            ListingState::Cached => "cached",
            ListingState::Stale => "stale",
        }
    }
}

/// The index of a registry and how current it is.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Listing {
    /// The index.
    pub index: RegistryIndex,
    /// Where it comes from.
    pub state: ListingState,
    /// When the server last sent or confirmed it.
    pub synced_at: SystemTime,
    /// Why it could not be refreshed, for [`ListingState::Stale`].
    pub problem: Option<RegistryError>,
}

/// Reads registries. Every index is cached under the cache directory of
/// Glint, one directory per registry name.
#[derive(Debug, Clone)]
pub struct RegistryClient {
    http: HttpClient,
    cache: PathBuf,
    ttl: Duration,
    auto_sync: bool,
}

/// A cached index and what is needed to ask whether it changed.
struct Cached {
    listing: Listing,
    text: String,
    etag: Option<String>,
}

impl RegistryClient {
    /// A client that downloads with `http` and keeps what it read below
    /// `paths`, for as long as `config` says.
    pub fn new(http: HttpClient, paths: &GlintPaths, config: &RegistryConfig) -> Self {
        Self {
            http,
            cache: paths.cache_dir().join("registries"),
            ttl: config.cache_ttl,
            auto_sync: config.auto_sync,
        }
    }

    /// The index of `registry`, called `name` on this computer: the cached one
    /// while it is current, otherwise a refreshed one. When refreshing fails
    /// the cached one is still listed, as [`ListingState::Stale`].
    ///
    /// # Errors
    ///
    /// Without a cached index: why there is none, for example
    /// [`RegistryErrorCode::Offline`], or [`RegistryErrorCode::NotSynced`]
    /// when `registry.auto_sync` is off.
    pub fn list(&self, name: &str, registry: &Registry) -> Result<Listing, RegistryError> {
        let cached = self.cached(name, registry);
        if !self.auto_sync {
            return cached.ok_or_else(|| {
                RegistryError::new(
                    RegistryErrorCode::NotSynced,
                    format!(
                        "the index of {name} was never downloaded and registry.auto_sync is off; \
                         run `glint registry sync {name}`"
                    ),
                )
            });
        }
        match cached {
            // A clock that was set back makes it outdated, not current.
            Some(cached) if cached.synced_at.elapsed().is_ok_and(|age| age < self.ttl) => {
                Ok(cached)
            }
            Some(cached) => Ok(self
                .refresh(name, registry)
                .unwrap_or_else(|problem| Listing {
                    state: ListingState::Stale,
                    problem: Some(problem),
                    ..cached
                })),
            None => self.refresh(name, registry),
        }
    }

    /// Ask the server for the current index of `registry` and cache it. A
    /// failure leaves the cached one as it is.
    ///
    /// # Errors
    ///
    /// Those of the download, [`RegistryErrorCode::NoIndex`],
    /// [`RegistryErrorCode::InvalidIndex`], or [`RegistryErrorCode::Io`] when
    /// the cache cannot be written.
    pub fn refresh(&self, name: &str, registry: &Registry) -> Result<Listing, RegistryError> {
        let repository = Repository::from(registry);
        let url = repository.index_url()?;
        let cached = self.read_cache(name, &url);
        let etag = cached.as_ref().and_then(|cached| cached.etag.as_deref());
        let answer = self.http.get(&url, etag, FILE_TIMEOUT).map_err(|error| {
            let error = RegistryError::from(error);
            if error.code() == RegistryErrorCode::NoIndex {
                let message = format!("{repository} has no registry.json");
                RegistryError::new(RegistryErrorCode::NoIndex, message)
            } else {
                error
            }
        })?;
        let (index, text, etag, state) = match (answer, cached) {
            (Answer::Content(content), _) => {
                let etag = content.etag().map(str::to_owned);
                let bytes = content.read(MAX_REGISTRY_INDEX_BYTES as u64)?;
                let text = String::from_utf8(bytes).map_err(|_| {
                    RegistryError::new(
                        RegistryErrorCode::InvalidIndex,
                        "registry.json is not UTF-8 text",
                    )
                })?;
                let index = parse_registry_index(&text)?;
                (index, text, etag, ListingState::Updated)
            }
            (Answer::NotModified, Some(cached)) => (
                cached.listing.index,
                cached.text,
                cached.etag,
                ListingState::Unchanged,
            ),
            (Answer::NotModified, None) => {
                unreachable!("only a cached index has an ETag to ask with")
            }
        };
        let synced_at = SystemTime::now();
        let seconds = synced_at
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        let cache = json!({
            "cacheVersion": CACHE_VERSION,
            "url": url,
            "etag": etag,
            "syncedAt": seconds,
            "index": text,
        });
        replace_file(&self.cache_file(name), cache.to_string().as_bytes())
            .map_err(|error| RegistryError::io("store the registry's index", &error))?;
        Ok(Listing {
            index,
            state,
            synced_at,
            problem: None,
        })
    }

    /// The cached index of `registry`, however old. Never uses the network.
    pub fn cached(&self, name: &str, registry: &Registry) -> Option<Listing> {
        let url = Repository::from(registry).index_url().ok()?;
        Some(self.read_cache(name, &url)?.listing)
    }

    /// The preview image of `entry`, as a file in the cache. Downloaded the
    /// first time and once its copy is older than `registry.cache_ttl`; listing
    /// and searching never do.
    ///
    /// # Errors
    ///
    /// [`RegistryErrorCode::InvalidPreview`] when it is no PNG, JPEG or WebP
    /// image, and those of the download.
    pub fn preview(
        &self,
        name: &str,
        registry: &Registry,
        entry: &RegistryEntry,
    ) -> Result<PathBuf, RegistryError> {
        let url = Repository::from(registry).file_url(&entry.preview)?;
        // Another release or another address is another file.
        let key = Sha256::digest(format!("{} {url}", entry.integrity.as_str()));
        let key: String = key.iter().map(|byte| format!("{byte:02x}")).collect();
        let file = |extension| {
            self.cache
                .join(name)
                .join("previews")
                .join(format!("{key}.{extension}"))
        };
        let cached = PREVIEW_EXTENSIONS
            .map(file)
            .into_iter()
            .find(|path| path.is_file());
        if let Some(cached) = &cached
            && self.is_current(cached)
        {
            return Ok(cached.clone());
        }
        match self.download_preview(name, &url, entry, file) {
            Ok(path) => {
                // The picture was replaced by one of another kind.
                if let Some(old) = cached.filter(|old| *old != path) {
                    let _ = fs::remove_file(old);
                }
                Ok(path)
            }
            // An old picture is better than none.
            Err(error) => cached.ok_or(error),
        }
    }

    /// Whether the cached file `path` is younger than `registry.cache_ttl`.
    fn is_current(&self, path: &Path) -> bool {
        fs::metadata(path)
            .and_then(|metadata| metadata.modified())
            .is_ok_and(|stored| stored.elapsed().is_ok_and(|age| age < self.ttl))
    }

    fn download_preview(
        &self,
        name: &str,
        url: &str,
        entry: &RegistryEntry,
        file: impl Fn(&'static str) -> PathBuf,
    ) -> Result<PathBuf, RegistryError> {
        let missing =
            |detail: String| RegistryError::new(RegistryErrorCode::InvalidPreview, detail);
        let bytes = match self.http.get(url, None, FILE_TIMEOUT) {
            Ok(Answer::Content(content)) => content.read(PREVIEW_MAX_BYTES)?,
            Ok(Answer::NotModified) => unreachable!("the request had no ETag"),
            Err(error) => {
                let error = RegistryError::from(error);
                return Err(if error.code() == RegistryErrorCode::NoIndex {
                    missing(format!("{name} has no preview image for {}", entry.id))
                } else {
                    error
                });
            }
        };
        let extension = match bytes.as_slice() {
            [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => "png",
            [0xff, 0xd8, 0xff, ..] => "jpg",
            [
                b'R',
                b'I',
                b'F',
                b'F',
                _,
                _,
                _,
                _,
                b'W',
                b'E',
                b'B',
                b'P',
                ..,
            ] => "webp",
            _ => {
                return Err(missing(format!(
                    "the preview of {} is not a PNG, JPEG or WebP image",
                    entry.id
                )));
            }
        };
        let path = file(extension);
        replace_file(&path, &bytes)
            .map_err(|error| RegistryError::io("store the preview", &error))?;
        Ok(path)
    }

    fn cache_file(&self, name: &str) -> PathBuf {
        self.cache.join(name).join("index.json")
    }

    /// The cached index that came from `url`. One that cannot be read, or came
    /// from elsewhere, is no cached index: the next refresh replaces it.
    fn read_cache(&self, name: &str, url: &str) -> Option<Cached> {
        let cache = read_json(&self.cache_file(name))?;
        if cache["cacheVersion"] != CACHE_VERSION || cache["url"] != url {
            return None;
        }
        let text = cache["index"].as_str()?.to_owned();
        Some(Cached {
            listing: Listing {
                index: parse_registry_index(&text).ok()?,
                state: ListingState::Cached,
                synced_at: UNIX_EPOCH
                    .checked_add(Duration::from_secs(cache["syncedAt"].as_u64()?))?,
                problem: None,
            },
            text,
            etag: cache["etag"].as_str().map(str::to_owned),
        })
    }
}

fn read_json(path: &Path) -> Option<Value> {
    // JSON in a JSON string: every byte may be escaped, most are not.
    if fs::metadata(path).ok()?.len() > 6 * MAX_REGISTRY_INDEX_BYTES as u64 {
        return None;
    }
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}
