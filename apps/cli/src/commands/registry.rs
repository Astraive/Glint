//! `glint registry list/add/sync`, `glint theme browse/search` and `glint theme
//! install` (CLI-005): discovering themes and installing one from a registry,
//! a link or a Git repository.
//!
//! The CLI itself talks to the network; the core never does. A downloaded
//! archive goes to the core, or to the installer when no core runs, like an
//! imported one, with where it came from.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{env, fs};

use glint_installer::InstallerFailure;
use glint_registry::{
    Listing, Registry, RegistryClient, RegistryConfig, RegistryEdit, RegistryEntry, RegistryError,
    RegistryErrorCode as C, Repository, RepositoryKind, find, newest, search,
};
use glint_sources::git::Credentials;
use glint_sources::http::HttpClient;
use glint_sources::{
    ArtifactSource, Download, GitSource, RemoteOrigin, SourceError, ThemeSource,
    parse_theme_source, stage_download,
};
use glint_storage::GlintPaths;
use serde_json::{Value, json};

use super::{io_error, source_error, source_url_error, theme};
use crate::error::{CliError, ErrorKind, codes};
use crate::ipc;
use crate::output::Success;

/// A download that a killed `glint` left behind is removed after this time.
const STALE_DOWNLOAD: Duration = Duration::from_secs(24 * 3600);

/// Everything a registry command starts from.
pub(super) struct Registries {
    paths: GlintPaths,
    pub(super) config: RegistryConfig,
    pub(super) client: RegistryClient,
    http: HttpClient,
}

impl Registries {
    pub(super) fn open() -> Result<Self, CliError> {
        let paths = theme::paths()?;
        let config = RegistryConfig::load(&paths).map_err(|error| registry_error(&error))?;
        let http = config.http();
        let client = RegistryClient::new(http.clone(), &paths, &config);
        Ok(Self {
            paths,
            config,
            client,
            http,
        })
    }

    /// The registry `name`, or all of them, the default one first.
    fn select(&self, name: Option<&str>) -> Result<Vec<(&str, &Registry)>, CliError> {
        if let Some(name) = name {
            let registry = self
                .config
                .get(name)
                .map_err(|error| registry_error(&error))?;
            let (name, _) = self
                .config
                .entries
                .get_key_value(name)
                .expect("`get` found it");
            return Ok(vec![(name, registry)]);
        }
        let mut all: Vec<(&str, &Registry)> = self
            .config
            .entries
            .iter()
            .map(|(name, registry)| (name.as_str(), registry))
            .collect();
        all.sort_by_key(|(name, _)| *name != self.config.default);
        Ok(all)
    }
}

/// `glint registry list`: what is configured and what is cached. Uses no
/// network.
pub fn list() -> Result<Success, CliError> {
    let registries = Registries::open()?;
    let mut data = Vec::new();
    let mut text = String::new();
    for (name, registry) in registries.select(None)? {
        let cached = registries.client.cached(name, registry);
        let default = name == registries.config.default;
        text.push_str(&format!(
            "{} {name}  {}\n    {}\n",
            if default { "*" } else { " " },
            Repository::from(registry),
            cached.as_ref().map_or_else(
                || "never synced".to_owned(),
                |listing| format!(
                    "{}, synced {}",
                    themes(newest(&listing.index).len()),
                    age(listing.synced_at)
                ),
            ),
        ));
        data.push(json!({
            "name": name,
            "url": registry.url,
            "branch": registry.branch,
            "path": registry.path,
            "default": default,
            "index": cached.as_ref().map(|listing| json!({
                "name": listing.index.name,
                "themes": newest(&listing.index).len(),
                "syncedAt": seconds(listing.synced_at),
            })),
        }));
    }
    Ok(Success {
        data: json!({ "registries": data }),
        text,
    })
}

/// `glint registry add NAME URL`: add the registry in a Git repository, after
/// its index was read. `URL` is `https://host/repository.git`, with
/// `#branch[:directory]` when the index is not at the root of the default
/// branch.
pub fn add(name: &str, url: &str) -> Result<Success, CliError> {
    let source = parse_theme_source(url).map_err(|error| source_url_error(&error))?;
    let repository = Repository::of_source(&source).ok_or_else(|| {
        CliError::usage(
            "a registry is a Git repository: give its address, like \
             https://github.com/me/themes.git",
        )
    })?;
    let paths = theme::paths()?;
    let edit =
        RegistryEdit::add(&paths, name, &repository).map_err(|error| registry_error(&error))?;
    let http = edit.config.http();
    let client = RegistryClient::new(http.clone(), &paths, &edit.config);
    let registry = edit
        .config
        .get(name)
        .map_err(|error| registry_error(&error))?;
    let listing = client
        .refresh(name, registry)
        .map_err(|error| registry_error(&not_a_registry(error, &repository, &http)))?;
    edit.save().map_err(|error| registry_error(&error))?;
    let count = newest(&listing.index).len();
    Ok(Success {
        data: json!({
            "name": name,
            "url": repository.url,
            "branch": repository.reference,
            "path": repository.subpath,
            "index": {
                "name": listing.index.name,
                "themes": count,
                "syncedAt": seconds(listing.synced_at),
            },
        }),
        text: format!(
            "added: {name}, {:?}, with {}\n  Nobody but its owner checks what it offers.",
            listing.index.name,
            themes(count)
        ),
    })
}

/// A repository without an index may be a theme: then say so.
fn not_a_registry(
    error: RegistryError,
    repository: &Repository,
    http: &HttpClient,
) -> RegistryError {
    if error.code() != C::NoIndex {
        return error;
    }
    match repository.classify(http) {
        Ok(RepositoryKind::Theme { id, version }) => RegistryError::new(
            C::ThemeSource,
            format!(
                "{repository} is the theme {id} {version}, not a registry: it has a glint.json \
                 and no registry.json"
            ),
        ),
        _ => error,
    }
}

/// `glint registry sync [NAME]`: ask for the current index of one registry, or
/// of all. One that fails keeps its cached index and makes the command fail,
/// after the others were synced.
pub fn sync(name: Option<&str>) -> Result<Success, CliError> {
    let registries = Registries::open()?;
    let mut data = Vec::new();
    let mut text = String::new();
    let mut failed: Option<CliError> = None;
    for (name, registry) in registries.select(name)? {
        match registries.client.refresh(name, registry) {
            Ok(listing) => {
                let count = newest(&listing.index).len();
                text.push_str(&format!(
                    "{name}: {}, {}\n",
                    listing.state.as_str(),
                    themes(count)
                ));
                data.push(json!({
                    "name": name, "state": listing.state.as_str(), "themes": count,
                }));
            }
            Err(error) => {
                data.push(json!({
                    "name": name,
                    "state": "failed",
                    "code": error.code().as_str(),
                    "message": error.to_string(),
                }));
                failed.get_or_insert_with(|| {
                    let mut failure = registry_error(&error);
                    failure.message = format!("{name}: {}", failure.message);
                    failure
                });
            }
        }
    }
    match failed {
        Some(error) => Err(error.with_detail("registries", Value::from(data))),
        None => Ok(Success {
            data: json!({ "registries": data }),
            text,
        }),
    }
}

/// `glint theme browse` and, with a `query`, `glint theme search`: what the
/// registries offer. Reads indexes only, from the cache while they are
/// current.
pub fn browse(query: Option<&str>, registry: Option<&str>) -> Result<Success, CliError> {
    let registries = Registries::open()?;
    let mut sources = Vec::new();
    let mut found = Vec::new();
    let mut problems = Vec::new();
    let mut text = String::new();
    let mut failed = None;
    for (name, registry) in registries.select(registry)? {
        let listing = match registries.client.list(name, registry) {
            Ok(listing) => listing,
            Err(error) => {
                problems.push(problem(name, &error));
                text.push_str(&format!("{name}: {error}\n"));
                failed.get_or_insert(error);
                continue;
            }
        };
        if let Some(error) = &listing.problem {
            problems.push(problem(name, error));
            text.push_str(&format!(
                "{name}: {error}; this is its list of {}\n",
                age(listing.synced_at)
            ));
        }
        sources.push(source_json(name, &listing));
        let entries = match query {
            Some(query) => search(&listing.index, query),
            None => newest(&listing.index),
        };
        for entry in entries {
            text.push_str(&format!(
                "{name}/{}  {} {}{}\n",
                entry.id,
                entry.name,
                entry.version,
                if is_for_this_system(entry) {
                    ""
                } else {
                    "  (not for this system)"
                },
            ));
            found.push(entry_json(name, entry));
        }
    }
    // Nothing could be listed at all: that is no empty result.
    if let (Some(error), true) = (failed, sources.is_empty()) {
        return Err(registry_error(&error).with_detail("problems", Value::from(problems)));
    }
    if found.is_empty() {
        text.push_str(&query.map_or_else(
            || "No themes are listed.".to_owned(),
            |query| format!("No theme matches {query:?}."),
        ));
    } else {
        text.push_str("\n`glint theme install REGISTRY/ID` installs one.");
    }
    Ok(Success {
        data: json!({
            "query": query,
            "registries": sources,
            "problems": problems,
            "themes": found,
        }),
        text,
    })
}

/// `glint theme browse --preview THEME`: download one preview image, unless it
/// is cached, and say where it is. `THEME` is `REGISTRY/ID`, or an ID of
/// `--registry`.
pub fn preview(theme: &str, registry: Option<&str>) -> Result<Success, CliError> {
    let reference = match registry {
        Some(registry) if !theme.contains('/') => format!("{registry}/{theme}"),
        _ => theme.to_owned(),
    };
    let source = parse_theme_source(&reference).map_err(|error| source_url_error(&error))?;
    let ThemeSource::Registry {
        registry,
        package,
        version,
    } = source
    else {
        return Err(CliError::usage("name the theme as REGISTRY/ID"));
    };
    let registries = Registries::open()?;
    let (configured, entry) = listed(&registries, &registry, &package, version.as_deref())?;
    let path = registries
        .client
        .preview(&registry, configured, &entry)
        .map_err(|error| registry_error(&error))?;
    let path = path.display().to_string();
    Ok(Success {
        data: json!({
            "registry": registry,
            "id": entry.id,
            "version": entry.version.to_string(),
            "path": path,
        }),
        text: format!("{} {}\n  {path}", entry.name, entry.version),
    })
}

/// `glint theme install [--sha256 DIGEST] SOURCE`: download a theme that a
/// registry lists (`REGISTRY/ID[@VERSION]`), that a link to a `.glint` names,
/// or that is in a Git repository (`URL.git[#REF[:DIRECTORY]]`), and install it
/// without activating it.
pub fn install(input: &str, sha256: Option<&str>) -> Result<Success, CliError> {
    let mut source = parse_theme_source(input).map_err(|error| source_url_error(&error))?;
    if let Some(expected) = sha256 {
        let ThemeSource::ArtifactUrl { sha256, .. } = &mut source else {
            return Err(CliError::usage(
                "`--sha256` goes with an https link to a .glint; a registry names the digest \
                 itself, and a Git repository is pinned by its commit",
            ));
        };
        *sha256 = Some(digest(expected)?.to_owned());
    }
    // A core that must be asked, or cannot be, is found out before the
    // download; its connection would time out during it.
    let registries = Registries::open()?;
    drop(ipc::route(&registries.paths, true)?);
    let theme = registries.fetch(&source)?;
    theme::install(theme.archive.path(), Some((&theme.archive, &theme.origin)))
}

/// A downloaded theme, not installed.
pub(super) struct Fetched {
    pub archive: Download,
    pub origin: RemoteOrigin,
}

impl Registries {
    /// Download the theme at `source`.
    pub(super) fn fetch(&self, source: &ThemeSource) -> Result<Fetched, CliError> {
        match source {
            ThemeSource::ArtifactUrl { url, sha256 } => Ok(Fetched {
                archive: self.download(url, sha256.as_deref())?,
                origin: RemoteOrigin::of_link(url),
            }),
            ThemeSource::Registry {
                registry,
                package,
                version,
            } => {
                let (configured, entry) = listed(self, registry, package, version.as_deref())?;
                self.fetch_entry(registry, configured, &entry)
            }
            ThemeSource::Git {
                url,
                reference,
                subpath,
            } => {
                self.allow_git()?;
                let found = self
                    .git()
                    .download(
                        url,
                        reference.as_deref(),
                        subpath.as_deref(),
                        &downloads(&self.paths)?,
                    )
                    .map_err(|error| source_error(&error))?;
                Ok(Fetched {
                    archive: found.archive,
                    origin: found.origin,
                })
            }
            ThemeSource::LocalArchive { .. } | ThemeSource::LocalDirectory { .. } => Err(
                CliError::usage("this is a file on this computer: use `glint theme import`"),
            ),
        }
    }

    /// Download the theme that `entry` of the registry `name` lists: a
    /// `.glint`, or a directory of the registry's repository, whose `.glint`
    /// is made here and must be the listed one too.
    pub(super) fn fetch_entry(
        &self,
        name: &str,
        registry: &Registry,
        entry: &RegistryEntry,
    ) -> Result<Fetched, CliError> {
        let repository = Repository::from(registry);
        let expected = entry.integrity.as_str().trim_start_matches("sha256:");
        let archive = if entry.path.ends_with(".glint") {
            let url = repository
                .file_url(&entry.path)
                .map_err(|error| registry_error(&error))?;
            self.download(&url, Some(expected))?
        } else {
            let directory = match &repository.subpath {
                Some(base) => format!("{base}/{}", entry.path),
                None => entry.path.clone(),
            };
            let found = self
                .git()
                .download(
                    &repository.url,
                    repository.reference.as_deref(),
                    Some(&directory),
                    &downloads(&self.paths)?,
                )
                .map_err(|error| source_error(&error))?;
            if found.archive.sha256() != expected {
                return Err(source_error(&SourceError::HashMismatch {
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
        check_listed(&self.paths, &archive, &origin, entry)?;
        Ok(Fetched { archive, origin })
    }

    /// Whether themes may come from a repository that no registry lists; asked
    /// before its server is.
    pub(super) fn allow_git(&self) -> Result<(), CliError> {
        if self.config.allow_external_git {
            return Ok(());
        }
        Err(CliError::new(
            ErrorKind::PermissionDenied,
            codes::GIT_NOT_ALLOWED,
            "packages.allow_external_git is off in config.toml: themes come from \
             registries only; nothing was downloaded",
        ))
    }

    /// The Git client, with the sign-ins of the system's credential manager.
    pub(super) fn git(&self) -> GitSource {
        let cache = self.paths.cache_dir().join("git");
        GitSource::new(self.http.clone(), cache).with_credentials(Arc::new(|host| {
            let (username, password) = glint_windows::git_credentials(host)
                .or_else(|| glint_macos::git_credentials(host))
                .or_else(|| glint_linux::git_credentials(host))?;
            Some(Credentials { username, password })
        }))
    }

    fn download(&self, url: &str, sha256: Option<&str>) -> Result<Download, CliError> {
        ArtifactSource::new(self.http.clone())
            .download(url, sha256, &downloads(&self.paths)?)
            .map_err(|error| source_error(&error))
    }
}

/// The entry that `package` names in the registry `name`.
fn listed<'a>(
    registries: &'a Registries,
    name: &str,
    package: &str,
    version: Option<&str>,
) -> Result<(&'a Registry, RegistryEntry), CliError> {
    let registry = registries
        .config
        .get(name)
        .map_err(|error| registry_error(&error))?;
    let listing = registries
        .client
        .list(name, registry)
        .map_err(|error| registry_error(&error))?;
    let entry = find(&listing.index, package, version).map_err(|error| registry_error(&error))?;
    Ok((registry, entry.clone()))
}

/// Refuse an archive that is not the package its registry says it is, before
/// it is installed: its digest is right, so the registry is wrong.
fn check_listed(
    paths: &GlintPaths,
    download: &Download,
    origin: &RemoteOrigin,
    entry: &RegistryEntry,
) -> Result<(), CliError> {
    let staged = stage_download(download.path(), origin, &downloads(paths)?)
        .map_err(|error| source_error(&error))?;
    let manifest = &staged.candidate.manifest;
    if manifest.id == entry.id && manifest.version == entry.version {
        return Ok(());
    }
    Err(registry_error(&RegistryError::new(
        C::NotAsListed,
        format!(
            "the registry lists {} {}, but the archive is {} {}; nothing was installed",
            entry.id, entry.version, manifest.id, manifest.version
        ),
    )))
}

/// Where downloads wait for the installer. Not its own staging directory,
/// which a running core empties.
fn downloads(paths: &GlintPaths) -> Result<PathBuf, CliError> {
    let dir = paths.cache_dir().join("downloads");
    fs::create_dir_all(&dir)
        .map_err(|error| io_error(&error, "create the directory for downloads"))?;
    for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .is_ok_and(|time| time.elapsed().is_ok_and(|age| age > STALE_DOWNLOAD));
        if old {
            let _ = fs::remove_file(entry.path()).or_else(|_| fs::remove_dir_all(entry.path()));
        }
    }
    Ok(dir)
}

/// `--sha256`: 64 hexadecimal digits, with or without `sha256:` in front.
fn digest(text: &str) -> Result<&str, CliError> {
    let hex = text.strip_prefix("sha256:").unwrap_or(text);
    let valid = hex.len() == 64
        && hex
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    valid.then_some(hex).ok_or_else(|| {
        CliError::usage("`--sha256` needs the 64 lowercase hexadecimal digits of a SHA-256")
    })
}

fn is_for_this_system(entry: &RegistryEntry) -> bool {
    entry
        .platforms
        .iter()
        .any(|platform| platform.as_str() == env::consts::OS)
}

fn entry_json(registry: &str, entry: &RegistryEntry) -> Value {
    let platforms: Vec<&str> = entry.platforms.iter().map(|p| p.as_str()).collect();
    json!({
        "registry": registry,
        "id": entry.id,
        "name": entry.name,
        "version": entry.version.to_string(),
        "platforms": platforms,
        "forThisSystem": is_for_this_system(entry),
        "integrity": entry.integrity.as_str(),
    })
}

fn source_json(name: &str, listing: &Listing) -> Value {
    json!({
        "name": name,
        "state": listing.state.as_str(),
        "syncedAt": seconds(listing.synced_at),
    })
}

fn problem(registry: &str, error: &RegistryError) -> Value {
    json!({
        "registry": registry,
        "code": error.code().as_str(),
        "message": error.to_string(),
    })
}

fn themes(count: usize) -> String {
    match count {
        1 => "1 theme".to_owned(),
        count => format!("{count} themes"),
    }
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// `just now`, `5 minutes ago`, `3 days ago`.
fn age(time: SystemTime) -> String {
    let seconds = time.elapsed().map_or(0, |age| age.as_secs());
    let (count, unit) = match seconds {
        0..60 => return "just now".to_owned(),
        60..3600 => (seconds / 60, "minute"),
        3600..86400 => (seconds / 3600, "hour"),
        _ => (seconds / 86400, "day"),
    };
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{plural} ago")
}

/// The exit code and advice for a registry's error.
pub(super) fn registry_error(error: &RegistryError) -> CliError {
    let kind = match error.code() {
        C::NoIndex | C::NotSynced | C::UnknownRegistry | C::PackageNotFound => ErrorKind::NotFound,
        C::ThemeSource | C::AlreadyExists | C::InvalidRegistry | C::AmbiguousPackage => {
            ErrorKind::Usage
        }
        C::HostUnsupported => ErrorKind::Unsupported,
        C::NotAsListed => ErrorKind::InvalidPackage,
        _ => ErrorKind::Failure,
    };
    let failure = match error.code() {
        C::Offline
        | C::Timeout
        | C::TooLarge
        | C::DownloadFailed
        | C::AddressRefused
        | C::ProxyUnusable => Some(InstallerFailure::DownloadFailed),
        C::AuthRequired => Some(InstallerFailure::AuthRequired),
        _ => None,
    };
    CliError::new(kind, error.code().as_str(), error.to_string()).with_failure(failure)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use glint_registry::{RegistryError, RegistryErrorCode};

    use super::{age, digest, registry_error};

    #[test]
    fn the_age_of_a_list_is_said_in_words() {
        let ago = |seconds| age(SystemTime::now() - Duration::from_secs(seconds));
        assert_eq!(ago(5), "just now");
        assert_eq!(ago(61), "1 minute ago");
        assert_eq!(ago(2 * 3600 + 5), "2 hours ago");
        assert_eq!(ago(3 * 86400 + 5), "3 days ago");
        assert_eq!(
            age(SystemTime::now() + Duration::from_secs(999)),
            "just now"
        );
    }

    #[test]
    fn a_digest_is_taken_with_or_without_its_kind() {
        let hex = "0123456789abcdef".repeat(4);
        assert_eq!(digest(&hex).unwrap(), hex);
        assert_eq!(digest(&format!("sha256:{hex}")).unwrap(), hex);
        for bad in ["", "sha256:", &hex[1..], &hex.to_uppercase()] {
            assert_eq!(digest(bad).unwrap_err().exit_code(), 2, "{bad}");
        }
    }

    /// Exit 1 is for what nobody can name better.
    #[test]
    fn registry_errors_have_an_exit_code_of_their_kind() {
        for code in RegistryErrorCode::ALL {
            let error = registry_error(&RegistryError::new(*code, "x"));
            assert_eq!(error.code, code.as_str());
            let exit = match code.as_str() {
                "GLINT_REGISTRY_OFFLINE" | "GLINT_REGISTRY_TIMEOUT" => 10,
                "GLINT_REGISTRY_AUTH_REQUIRED" => 9,
                "GLINT_REGISTRY_NO_INDEX" | "GLINT_REGISTRY_UNKNOWN" => 7,
                "GLINT_REGISTRY_THEME_SOURCE" => 2,
                "GLINT_REGISTRY_INVALID_INDEX" => 1,
                _ => continue,
            };
            assert_eq!(error.exit_code(), exit, "{code}");
        }
    }
}
