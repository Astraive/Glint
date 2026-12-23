//! Typed registry errors with stable codes.

use std::fmt;
use std::io;

use glint_schema::{ConfigError, RegistryIndexError};
use glint_sources::http::{HttpError, HttpErrorKind};

/// Stable, machine-readable registry error codes. The string form
/// (`GLINT_REGISTRY_*`) is the contract; codes are only ever added.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum RegistryErrorCode {
    /// The registry's server could not be reached.
    Offline,
    /// The server did not answer in time.
    Timeout,
    /// The repository has no `registry.json` where it should be.
    NoIndex,
    /// The server asks for a sign-in.
    AuthRequired,
    /// `registry.json`, or a preview, is larger than allowed.
    TooLarge,
    /// The download failed in another way.
    DownloadFailed,
    /// An address is not a public `https` address.
    AddressRefused,
    /// The environment names a proxy that Glint cannot use; nothing was sent.
    ProxyUnusable,
    /// `registry.json` is not a valid index.
    InvalidIndex,
    /// The repository is a theme, not a registry.
    ThemeSource,
    /// Glint cannot read single files from this Git host.
    HostUnsupported,
    /// The registry's index was never downloaded and `registry.auto_sync` is
    /// off.
    NotSynced,
    /// No registry of that name is configured.
    UnknownRegistry,
    /// A registry of that name is configured already.
    AlreadyExists,
    /// The name or address of a registry is malformed.
    InvalidRegistry,
    /// The registry does not list that package or version.
    PackageNotFound,
    /// More than one package of the registry goes by that short name.
    AmbiguousPackage,
    /// The archive a registry names is not the package it lists.
    NotAsListed,
    /// A preview is not an image Glint shows.
    InvalidPreview,
    /// `config.toml` is invalid.
    InvalidConfig,
    /// Reading or writing the config or the cache failed.
    Io,
}

impl RegistryErrorCode {
    /// Every code, in declaration order.
    pub const ALL: &'static [RegistryErrorCode] = &[
        RegistryErrorCode::Offline,
        RegistryErrorCode::Timeout,
        RegistryErrorCode::NoIndex,
        RegistryErrorCode::AuthRequired,
        RegistryErrorCode::TooLarge,
        RegistryErrorCode::DownloadFailed,
        RegistryErrorCode::AddressRefused,
        RegistryErrorCode::ProxyUnusable,
        RegistryErrorCode::InvalidIndex,
        RegistryErrorCode::ThemeSource,
        RegistryErrorCode::HostUnsupported,
        RegistryErrorCode::NotSynced,
        RegistryErrorCode::UnknownRegistry,
        RegistryErrorCode::AlreadyExists,
        RegistryErrorCode::InvalidRegistry,
        RegistryErrorCode::PackageNotFound,
        RegistryErrorCode::AmbiguousPackage,
        RegistryErrorCode::NotAsListed,
        RegistryErrorCode::InvalidPreview,
        RegistryErrorCode::InvalidConfig,
        RegistryErrorCode::Io,
    ];

    /// The stable string form, e.g. `GLINT_REGISTRY_OFFLINE`.
    pub const fn as_str(self) -> &'static str {
        match self {
            RegistryErrorCode::Offline => "GLINT_REGISTRY_OFFLINE",
            RegistryErrorCode::Timeout => "GLINT_REGISTRY_TIMEOUT",
            RegistryErrorCode::NoIndex => "GLINT_REGISTRY_NO_INDEX",
            RegistryErrorCode::AuthRequired => "GLINT_REGISTRY_AUTH_REQUIRED",
            RegistryErrorCode::TooLarge => "GLINT_REGISTRY_TOO_LARGE",
            RegistryErrorCode::DownloadFailed => "GLINT_REGISTRY_DOWNLOAD_FAILED",
            RegistryErrorCode::AddressRefused => "GLINT_REGISTRY_ADDRESS_REFUSED",
            RegistryErrorCode::ProxyUnusable => "GLINT_REGISTRY_PROXY_UNUSABLE",
            RegistryErrorCode::InvalidIndex => "GLINT_REGISTRY_INVALID_INDEX",
            RegistryErrorCode::ThemeSource => "GLINT_REGISTRY_THEME_SOURCE",
            RegistryErrorCode::HostUnsupported => "GLINT_REGISTRY_HOST_UNSUPPORTED",
            RegistryErrorCode::NotSynced => "GLINT_REGISTRY_NOT_SYNCED",
            RegistryErrorCode::UnknownRegistry => "GLINT_REGISTRY_UNKNOWN",
            RegistryErrorCode::AlreadyExists => "GLINT_REGISTRY_ALREADY_EXISTS",
            RegistryErrorCode::InvalidRegistry => "GLINT_REGISTRY_INVALID",
            RegistryErrorCode::PackageNotFound => "GLINT_REGISTRY_PACKAGE_NOT_FOUND",
            RegistryErrorCode::AmbiguousPackage => "GLINT_REGISTRY_AMBIGUOUS_PACKAGE",
            RegistryErrorCode::NotAsListed => "GLINT_REGISTRY_NOT_AS_LISTED",
            RegistryErrorCode::InvalidPreview => "GLINT_REGISTRY_INVALID_PREVIEW",
            RegistryErrorCode::InvalidConfig => "GLINT_REGISTRY_INVALID_CONFIG",
            RegistryErrorCode::Io => "GLINT_REGISTRY_IO",
        }
    }
}

impl fmt::Display for RegistryErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A registry operation that failed. `Display` is the message without the
/// code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryError {
    code: RegistryErrorCode,
    message: String,
}

impl RegistryError {
    /// An error with this code and message.
    pub fn new(code: RegistryErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub(crate) fn io(what: &str, error: &io::Error) -> Self {
        Self::new(RegistryErrorCode::Io, format!("could not {what}: {error}"))
    }

    /// The stable code.
    pub fn code(&self) -> RegistryErrorCode {
        self.code
    }
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for RegistryError {}

impl From<HttpError> for RegistryError {
    fn from(error: HttpError) -> Self {
        let code = match error.kind() {
            HttpErrorKind::Refused => RegistryErrorCode::AddressRefused,
            HttpErrorKind::Proxy => RegistryErrorCode::ProxyUnusable,
            HttpErrorKind::Offline => RegistryErrorCode::Offline,
            HttpErrorKind::Timeout => RegistryErrorCode::Timeout,
            HttpErrorKind::NotFound => RegistryErrorCode::NoIndex,
            HttpErrorKind::AuthRequired => RegistryErrorCode::AuthRequired,
            HttpErrorKind::TooLarge => RegistryErrorCode::TooLarge,
            HttpErrorKind::Local => RegistryErrorCode::Io,
            _ => RegistryErrorCode::DownloadFailed,
        };
        Self::new(code, error.to_string())
    }
}

impl From<RegistryIndexError> for RegistryError {
    fn from(error: RegistryIndexError) -> Self {
        Self::new(
            RegistryErrorCode::InvalidIndex,
            format!("registry.json is not a valid index: {error}"),
        )
    }
}

impl From<ConfigError> for RegistryError {
    fn from(error: ConfigError) -> Self {
        Self::new(RegistryErrorCode::InvalidConfig, error.to_string())
    }
}
