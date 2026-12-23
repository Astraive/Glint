//! Single files of a Git repository, over `https` (REG-003).

use std::fmt;
use std::time::Duration;

use glint_schema::{
    MAX_MANIFEST_BYTES, MAX_REGISTRY_INDEX_BYTES, Registry, RegistryIndex, parse_registry_index,
    parse_theme_manifest,
};
use glint_sources::ThemeSource;
use glint_sources::http::{Answer, HttpClient, HttpErrorKind};

use crate::error::{RegistryError, RegistryErrorCode};

/// How long reading an index, a manifest or a preview may take.
pub(crate) const FILE_TIMEOUT: Duration = Duration::from_secs(60);

const INDEX: &str = "registry.json";
const MANIFEST: &str = "glint.json";

/// A directory of a Git repository at a branch, tag or commit.
///
/// Its files are read one by one from where the host publishes them, so no Git
/// client and no clone is needed. GitHub and GitLab.com are known; other hosts
/// have no common way to do this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    /// The repository's `https` URL.
    pub url: String,
    /// Branch, tag or commit; `None` is the default branch.
    pub reference: Option<String>,
    /// The directory; `None` is the root.
    pub subpath: Option<String>,
}

/// What a repository is ([`Repository::classify`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepositoryKind {
    /// A registry: it has a `registry.json`.
    Registry(RegistryIndex),
    /// One theme: it has a `glint.json` and no `registry.json`.
    Theme {
        /// The theme's ID.
        id: String,
        /// The theme's version there.
        version: String,
    },
}

impl From<&Registry> for Repository {
    fn from(registry: &Registry) -> Self {
        Self {
            url: registry.url.clone(),
            reference: registry.branch.clone(),
            subpath: registry.path.clone(),
        }
    }
}

impl Repository {
    /// The repository a Git theme source names; `None` for another kind.
    pub fn of_source(source: &ThemeSource) -> Option<Self> {
        match source {
            ThemeSource::Git {
                url,
                reference,
                subpath,
            } => Some(Self {
                url: url.clone(),
                reference: reference.clone(),
                subpath: subpath.clone(),
            }),
            _ => None,
        }
    }

    /// Where the host publishes the file `path` of this directory.
    ///
    /// # Errors
    ///
    /// [`RegistryErrorCode::HostUnsupported`] for a host with no known place.
    pub fn file_url(&self, path: &str) -> Result<String, RegistryError> {
        let unsupported = || {
            RegistryError::new(
                RegistryErrorCode::HostUnsupported,
                format!(
                    "Glint cannot read {} without a Git client yet; repositories on github.com \
                     and gitlab.com work",
                    self.url
                ),
            )
        };
        let (host, repository) = self
            .url
            .strip_prefix("https://")
            .and_then(|rest| rest.split_once('/'))
            .ok_or_else(unsupported)?;
        let repository = repository.trim_end_matches('/');
        let repository = repository.strip_suffix(".git").unwrap_or(repository);
        let parts = repository.split('/').count();
        let reference = self.reference.as_deref().unwrap_or("HEAD");
        let base = match host.to_ascii_lowercase().as_str() {
            "github.com" if parts == 2 => {
                format!("https://raw.githubusercontent.com/{repository}/{reference}")
            }
            "gitlab.com" if parts >= 2 => {
                format!("https://gitlab.com/{repository}/-/raw/{reference}")
            }
            _ => return Err(unsupported()),
        };
        let file = match &self.subpath {
            Some(subpath) => format!("{subpath}/{path}"),
            None => path.to_owned(),
        };
        Ok(format!("{base}/{}", escape_path(&file)))
    }

    /// The address of this directory's `registry.json`.
    ///
    /// # Errors
    ///
    /// Those of [`file_url`](Self::file_url).
    pub fn index_url(&self) -> Result<String, RegistryError> {
        self.file_url(INDEX)
    }

    /// Whether this is a registry or a theme. A registry needs a
    /// `registry.json`; a directory with only a `glint.json` is a theme, never
    /// a registry with one entry.
    ///
    /// # Errors
    ///
    /// [`RegistryErrorCode::NoIndex`] when it has neither,
    /// [`RegistryErrorCode::InvalidIndex`], and those of the download.
    pub fn classify(&self, http: &HttpClient) -> Result<RepositoryKind, RegistryError> {
        if let Some(text) = self.text(http, INDEX, MAX_REGISTRY_INDEX_BYTES)? {
            return Ok(RepositoryKind::Registry(parse_registry_index(&text)?));
        }
        let manifest = self
            .text(http, MANIFEST, MAX_MANIFEST_BYTES)?
            .and_then(|text| parse_theme_manifest(&text).ok());
        match manifest {
            Some(manifest) => Ok(RepositoryKind::Theme {
                id: manifest.id.clone(),
                version: manifest.version.to_string(),
            }),
            None => Err(RegistryError::new(
                RegistryErrorCode::NoIndex,
                format!("{self} has neither a {INDEX} nor a valid theme {MANIFEST}"),
            )),
        }
    }

    /// The text file `name`, or `None` when there is none.
    fn text(
        &self,
        http: &HttpClient,
        name: &str,
        max: usize,
    ) -> Result<Option<String>, RegistryError> {
        match http.get(&self.file_url(name)?, None, FILE_TIMEOUT) {
            Ok(Answer::Content(content)) => {
                let bytes = content.read(max as u64)?;
                String::from_utf8(bytes).map(Some).map_err(|_| {
                    RegistryError::new(
                        RegistryErrorCode::InvalidIndex,
                        format!("{name} of {self} is not UTF-8 text"),
                    )
                })
            }
            Ok(Answer::NotModified) => Ok(None),
            Err(error) if error.kind() == HttpErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
}

/// `url[#reference[:subpath]]`, the form of a Git theme source.
impl fmt::Display for Repository {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.url)?;
        match (&self.reference, &self.subpath) {
            (None, None) => Ok(()),
            (reference, subpath) => {
                write!(f, "#{}", reference.as_deref().unwrap_or("HEAD"))?;
                subpath
                    .as_ref()
                    .map_or(Ok(()), |subpath| write!(f, ":{subpath}"))
            }
        }
    }
}

/// Percent-encode everything but unreserved characters and `/`.
fn escape_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::Repository;

    fn repository(url: &str, reference: Option<&str>, subpath: Option<&str>) -> Repository {
        Repository {
            url: url.to_owned(),
            reference: reference.map(str::to_owned),
            subpath: subpath.map(str::to_owned),
        }
    }

    #[test]
    fn files_are_read_from_where_the_host_publishes_them() {
        for (url, reference, subpath, expected) in [
            (
                "https://github.com/Astraive/glint-library.git",
                Some("main"),
                None,
                "https://raw.githubusercontent.com/Astraive/glint-library/main/registry.json",
            ),
            (
                "https://GitHub.com/me/themes/",
                None,
                Some("catalog/v1"),
                "https://raw.githubusercontent.com/me/themes/HEAD/catalog/v1/registry.json",
            ),
            (
                "https://gitlab.com/group/sub/themes.git",
                Some("v1.0"),
                None,
                "https://gitlab.com/group/sub/themes/-/raw/v1.0/registry.json",
            ),
        ] {
            let repository = repository(url, reference, subpath);
            assert_eq!(repository.index_url().unwrap(), expected);
        }
        let library = repository("https://github.com/me/themes.git", None, None);
        assert_eq!(
            library.file_url("images/Lantern #1é.png").unwrap(),
            "https://raw.githubusercontent.com/me/themes/HEAD/images/Lantern%20%231%C3%A9.png"
        );
        for other in [
            "https://git.example.org/me/themes.git",
            "https://github.com/me",
            "https://github.com/me/themes/tree",
            "https://github.com:8443/me/themes",
            "https://raw.githubusercontent.com/me/themes",
        ] {
            let error = repository(other, None, None).index_url().unwrap_err();
            assert_eq!(error.code().as_str(), "GLINT_REGISTRY_HOST_UNSUPPORTED");
        }
    }
}
