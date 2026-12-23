//! The configured registries (REG-002): the bundled defaults and the user's
//! `config.toml` over them, merged by `glint-schema`.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use glint_schema::{
    AppConfig, ConfigSource, MAX_CONFIG_BYTES, Registry, bundled_defaults, parse_config_layer,
    resolve_config,
};
use glint_sources::http::HttpClient;
use glint_storage::GlintPaths;

use crate::client::{Listing, RegistryClient};
use crate::error::{RegistryError, RegistryErrorCode};
use crate::repository::{Repository, RepositoryKind};

/// The registries themes can be discovered in, and how their indexes are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct RegistryConfig {
    /// The default registry: a key of [`entries`](Self::entries).
    pub default: String,
    /// Every registry by its name on this computer.
    pub entries: BTreeMap<String, Registry>,
    /// Whether an outdated index is refreshed when it is read.
    pub auto_sync: bool,
    /// How long an index counts as current.
    pub cache_ttl: Duration,
    /// `network.offline`: nobody is asked for anything.
    pub offline: bool,
    /// `packages.allow_external_git`: themes may come from a Git repository
    /// that no registry names.
    pub allow_external_git: bool,
}

impl From<AppConfig> for RegistryConfig {
    fn from(config: AppConfig) -> Self {
        Self {
            default: config.registry.default,
            entries: config.registries,
            auto_sync: config.registry.auto_sync,
            cache_ttl: config.registry.cache_ttl,
            offline: config.network.offline,
            allow_external_git: config.packages.allow_external_git,
        }
    }
}

impl RegistryConfig {
    /// The client for every request of Glint, which in the offline mode makes
    /// none.
    pub fn http(&self) -> HttpClient {
        if self.offline {
            HttpClient::offline()
        } else {
            HttpClient::new()
        }
    }

    /// The bundled defaults with the user's `config.toml` over them, if there
    /// is one.
    ///
    /// # Errors
    ///
    /// [`RegistryErrorCode::InvalidConfig`] for a `config.toml` with a
    /// mistake: a registry must not vanish without a word.
    /// [`RegistryErrorCode::Io`].
    pub fn load(paths: &GlintPaths) -> Result<Self, RegistryError> {
        Self::from_user_text(&user_text(&paths.config_file())?)
    }

    fn from_user_text(text: &str) -> Result<Self, RegistryError> {
        let user = parse_config_layer(text, ConfigSource::User)?;
        Ok(resolve_config(&bundled_defaults(), Some(&user), &[])?
            .config
            .into())
    }

    /// Whether `registry` is the one that comes with Glint: its address decides,
    /// never a name, which anybody can take.
    pub fn is_bundled(registry: &Registry) -> bool {
        resolve_config(&bundled_defaults(), None, &[]).is_ok_and(|defaults| {
            defaults
                .config
                .registries
                .values()
                .any(|known| Repository::from(known) == Repository::from(registry))
        })
    }

    /// The registry `name`.
    ///
    /// # Errors
    ///
    /// [`RegistryErrorCode::UnknownRegistry`].
    pub fn get(&self, name: &str) -> Result<&Registry, RegistryError> {
        self.entries.get(name).ok_or_else(|| {
            RegistryError::new(
                RegistryErrorCode::UnknownRegistry,
                format!("no registry is called {name:?}; `glint registry list` shows them"),
            )
        })
    }
}

/// A registry that is about to be added to the user's `config.toml`. Nothing
/// is written before [`save`](Self::save), so its index can be tried first.
#[derive(Debug)]
pub struct RegistryEdit {
    file: PathBuf,
    text: String,
    /// The configuration with the new registry.
    pub config: RegistryConfig,
}

impl RegistryEdit {
    /// Prepare to add `repository` as the registry `name`. The rest of the
    /// file, comments included, stays as the user wrote it.
    ///
    /// # Errors
    ///
    /// [`RegistryErrorCode::AlreadyExists`], also for `official`;
    /// [`RegistryErrorCode::InvalidRegistry`] for a name or address the config
    /// format does not allow; those of [`RegistryConfig::load`].
    pub fn add(
        paths: &GlintPaths,
        name: &str,
        repository: &Repository,
    ) -> Result<Self, RegistryError> {
        let file = paths.config_file();
        let mut text = user_text(&file)?;
        let current = RegistryConfig::from_user_text(&text)?;
        if let Some(existing) = current.entries.get(name) {
            return Err(RegistryError::new(
                RegistryErrorCode::AlreadyExists,
                format!("the registry {name:?} exists already: {}", existing.url),
            ));
        }
        if !text.is_empty() {
            if !text.ends_with('\n') {
                text.push('\n');
            }
            text.push('\n');
        }
        text.push_str(&format!("[registries.{name}]\ntype = \"git\"\n"));
        let fields = [
            ("url", Some(&repository.url)),
            ("branch", repository.reference.as_ref()),
            ("path", repository.subpath.as_ref()),
        ];
        for (key, value) in fields {
            if let Some(value) = value {
                text.push_str(&format!("{key} = \"{value}\"\n"));
            }
        }
        // The config parser is the judge of the name and the address, and that
        // nothing else changed.
        let config = RegistryConfig::from_user_text(&text).map_err(|error| {
            RegistryError::new(RegistryErrorCode::InvalidRegistry, error.to_string())
        })?;
        let mut expected = current;
        if let Some(added) = config.entries.get(name) {
            expected.entries.insert(name.to_owned(), added.clone());
        }
        if config != expected || Repository::from(config.get(name)?) != *repository {
            return Err(RegistryError::new(
                RegistryErrorCode::InvalidRegistry,
                format!("{name:?} is not a registry name"),
            ));
        }
        Ok(Self { file, text, config })
    }

    /// Read the index of the registry `name` that is about to be added.
    ///
    /// # Errors
    ///
    /// [`RegistryErrorCode::ThemeSource`] when the repository is one theme and
    /// no registry, and those of [`RegistryClient::refresh`].
    pub fn read_index(
        &self,
        paths: &GlintPaths,
        name: &str,
        http: &HttpClient,
    ) -> Result<Listing, RegistryError> {
        let registry = self.config.get(name)?;
        let client = RegistryClient::new(http.clone(), paths, &self.config);
        let error = match client.refresh(name, registry) {
            Err(error) if error.code() == RegistryErrorCode::NoIndex => error,
            answer => return answer,
        };
        let repository = Repository::from(registry);
        match repository.classify(http) {
            Ok(RepositoryKind::Theme { id, version }) => Err(RegistryError::new(
                RegistryErrorCode::ThemeSource,
                format!(
                    "{repository} is the theme {id} {version}, not a registry: it has a \
                     glint.json and no registry.json"
                ),
            )),
            _ => Err(error),
        }
    }

    /// Write `config.toml`, in one step.
    ///
    /// # Errors
    ///
    /// [`RegistryErrorCode::Io`]; the file is unchanged then.
    pub fn save(self) -> Result<RegistryConfig, RegistryError> {
        replace_file(&self.file, self.text.as_bytes())
            .map_err(|error| RegistryError::io("write config.toml", &error))?;
        Ok(self.config)
    }
}

/// The user's `config.toml`; empty when there is none.
fn user_text(file: &Path) -> Result<String, RegistryError> {
    let too_large = || {
        RegistryError::new(
            RegistryErrorCode::InvalidConfig,
            format!("config.toml is larger than {MAX_CONFIG_BYTES} bytes"),
        )
    };
    match fs::metadata(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(String::new()),
        Ok(meta) if meta.len() > MAX_CONFIG_BYTES as u64 => return Err(too_large()),
        _ => {}
    }
    fs::read_to_string(file).map_err(|error| RegistryError::io("read config.toml", &error))
}

/// Write `bytes` to a new file next to `path`, then move it there. Creates the
/// directory.
pub(crate) fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("no parent directory"))?;
    fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}
