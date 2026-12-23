//! Why there is no preview.

use std::fmt;
use std::io;

use glint_renderer::OriginError;
use glint_sources::SourceError;

/// Every way a preview can fail to start.
#[derive(Debug)]
#[non_exhaustive]
pub enum PreviewError {
    /// The release cannot be read, or is not what was installed.
    Release(OriginError),
    /// The package has a manifest, surfaces or tokens that cannot be shown. The
    /// reader refuses such a package, so this is a damaged one.
    Content(String),
    /// The bundled default theme cannot be unpacked.
    DefaultTheme(SourceError),
    /// The address on this computer cannot be opened, or a temporary file.
    Io(io::Error),
    /// A name that is no platform profile or no monitor.
    Fixture(String),
}

impl PreviewError {
    /// The stable code.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Release(_) => "GLINT_PREVIEW_RELEASE",
            Self::Content(_) => "GLINT_PREVIEW_CONTENT",
            Self::DefaultTheme(_) => "GLINT_PREVIEW_DEFAULT_THEME",
            Self::Io(_) => "GLINT_PREVIEW_IO",
            Self::Fixture(_) => "GLINT_PREVIEW_FIXTURE",
        }
    }
}

impl fmt::Display for PreviewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Release(error) => write!(f, "the theme cannot be shown: {error}"),
            Self::Content(message) | Self::Fixture(message) => f.write_str(message),
            Self::DefaultTheme(error) => write!(f, "the default theme cannot be read: {error}"),
            Self::Io(error) => write!(f, "the preview cannot be opened: {error}"),
        }
    }
}

impl std::error::Error for PreviewError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Release(error) => Some(error),
            Self::DefaultTheme(error) => Some(error),
            Self::Io(error) => Some(error),
            Self::Content(_) | Self::Fixture(_) => None,
        }
    }
}

impl From<io::Error> for PreviewError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
