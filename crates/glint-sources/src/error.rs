//! Typed source errors with stable codes.

use std::fmt;
use std::io;
use std::path::PathBuf;

use glint_package::PackageError;

use crate::SourceKind;
use crate::http::{HttpError, HttpErrorKind};

/// Stable, machine-readable source error codes.
///
/// The string form returned by [`SourceErrorCode::as_str`]
/// (`GLINT_SOURCE_*`) is the stable contract. Codes are only ever added,
/// never renamed or reused for a different meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum SourceErrorCode {
    /// The local path does not exist.
    NotFound,
    /// A local archive source is not a regular file.
    NotAFile,
    /// A local directory source is not a directory.
    NotADirectory,
    /// The operating system refused access to the source.
    PermissionDenied,
    /// This source kind is not implemented by the resolver. Never a fake
    /// success.
    Unsupported,
    /// The package layer refused or failed on the source content; see
    /// [`SourceError::package_error`] for the `GLINT_PACKAGE_*` code.
    PackageRejected,
    /// The caller's staging root is missing, not a directory or a link.
    StagingRootInvalid,
    /// Another I/O failure that is not a verdict about the source.
    Io,
    /// The address of a remote source, or one it redirects to, is not a public
    /// `https` address.
    AddressRefused,
    /// The environment names a proxy that Glint cannot use; nothing was sent.
    ProxyUnusable,
    /// The server of a remote source could not be reached.
    Offline,
    /// The server of a remote source did not answer in time.
    Timeout,
    /// The server has nothing at the address of a remote source.
    RemoteNotFound,
    /// The server asks for a sign-in.
    AuthRequired,
    /// The download is larger than a package may be.
    TooLarge,
    /// The download failed in another way.
    DownloadFailed,
    /// The downloaded archive does not have the expected SHA-256.
    HashMismatch,
    /// The Git repository has no such branch, tag or commit.
    GitRefNotFound,
    /// The commit has no such directory.
    GitPathNotFound,
    /// The directory in Git is a registry, not a theme.
    GitRegistry,
    /// The theme in Git has a submodule.
    GitSubmodule,
    /// The theme in Git has a symbolic link.
    GitSymlink,
    /// The theme in Git has a file that is only a Git LFS pointer.
    GitLfsPointer,
    /// The server does not speak the Git protocol that Glint needs, or what it
    /// sent is damaged.
    GitProtocol,
}

impl SourceErrorCode {
    /// Every code, in declaration order.
    pub const ALL: &'static [SourceErrorCode] = &[
        SourceErrorCode::NotFound,
        SourceErrorCode::NotAFile,
        SourceErrorCode::NotADirectory,
        SourceErrorCode::PermissionDenied,
        SourceErrorCode::Unsupported,
        SourceErrorCode::PackageRejected,
        SourceErrorCode::StagingRootInvalid,
        SourceErrorCode::Io,
        SourceErrorCode::AddressRefused,
        SourceErrorCode::ProxyUnusable,
        SourceErrorCode::Offline,
        SourceErrorCode::Timeout,
        SourceErrorCode::RemoteNotFound,
        SourceErrorCode::AuthRequired,
        SourceErrorCode::TooLarge,
        SourceErrorCode::DownloadFailed,
        SourceErrorCode::HashMismatch,
        SourceErrorCode::GitRefNotFound,
        SourceErrorCode::GitPathNotFound,
        SourceErrorCode::GitRegistry,
        SourceErrorCode::GitSubmodule,
        SourceErrorCode::GitSymlink,
        SourceErrorCode::GitLfsPointer,
        SourceErrorCode::GitProtocol,
    ];

    /// The stable string form, e.g. `GLINT_SOURCE_NOT_FOUND`.
    pub const fn as_str(self) -> &'static str {
        match self {
            SourceErrorCode::NotFound => "GLINT_SOURCE_NOT_FOUND",
            SourceErrorCode::NotAFile => "GLINT_SOURCE_NOT_A_FILE",
            SourceErrorCode::NotADirectory => "GLINT_SOURCE_NOT_A_DIRECTORY",
            SourceErrorCode::PermissionDenied => "GLINT_SOURCE_PERMISSION_DENIED",
            SourceErrorCode::Unsupported => "GLINT_SOURCE_UNSUPPORTED",
            SourceErrorCode::PackageRejected => "GLINT_SOURCE_PACKAGE_REJECTED",
            SourceErrorCode::StagingRootInvalid => "GLINT_SOURCE_STAGING_ROOT_INVALID",
            SourceErrorCode::Io => "GLINT_SOURCE_IO",
            SourceErrorCode::AddressRefused => "GLINT_SOURCE_ADDRESS_REFUSED",
            SourceErrorCode::ProxyUnusable => "GLINT_SOURCE_PROXY_UNUSABLE",
            SourceErrorCode::Offline => "GLINT_SOURCE_OFFLINE",
            SourceErrorCode::Timeout => "GLINT_SOURCE_TIMEOUT",
            SourceErrorCode::RemoteNotFound => "GLINT_SOURCE_REMOTE_NOT_FOUND",
            SourceErrorCode::AuthRequired => "GLINT_SOURCE_AUTH_REQUIRED",
            SourceErrorCode::TooLarge => "GLINT_SOURCE_TOO_LARGE",
            SourceErrorCode::DownloadFailed => "GLINT_SOURCE_DOWNLOAD_FAILED",
            SourceErrorCode::HashMismatch => "GLINT_SOURCE_HASH_MISMATCH",
            SourceErrorCode::GitRefNotFound => "GLINT_SOURCE_GIT_REF_NOT_FOUND",
            SourceErrorCode::GitPathNotFound => "GLINT_SOURCE_GIT_PATH_NOT_FOUND",
            SourceErrorCode::GitRegistry => "GLINT_SOURCE_GIT_REGISTRY",
            SourceErrorCode::GitSubmodule => "GLINT_SOURCE_GIT_SUBMODULE",
            SourceErrorCode::GitSymlink => "GLINT_SOURCE_GIT_SYMLINK",
            SourceErrorCode::GitLfsPointer => "GLINT_SOURCE_GIT_LFS_POINTER",
            SourceErrorCode::GitProtocol => "GLINT_SOURCE_GIT_PROTOCOL",
        }
    }
}

impl fmt::Display for SourceErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Every way staging a source can fail.
///
/// Each variant maps to exactly one [`SourceErrorCode`] through
/// [`SourceError::code`]. Match on the code, never on the display text.
#[derive(Debug)]
#[non_exhaustive]
pub enum SourceError {
    /// The local path does not exist.
    NotFound(PathBuf),
    /// A local archive source is not a regular file.
    NotAFile(PathBuf),
    /// A local directory source is not a directory.
    NotADirectory(PathBuf),
    /// Access to the source was denied.
    PermissionDenied(PathBuf),
    /// The resolver does not implement this source kind.
    Unsupported {
        /// The requested kind.
        kind: SourceKind,
        /// What this resolver does instead, for the message.
        note: &'static str,
    },
    /// The package layer refused or failed.
    PackageRejected(PackageError),
    /// The staging root is unusable.
    StagingRootInvalid(PathBuf),
    /// Another I/O failure.
    Io {
        /// The step that failed.
        context: &'static str,
        /// The underlying error.
        source: io::Error,
    },
    /// Downloading a remote source failed.
    Download(HttpError),
    /// The downloaded archive is not the expected one. It was not unpacked.
    HashMismatch {
        /// Lowercase hexadecimal SHA-256 that was expected.
        expected: String,
        /// The one the download has.
        found: String,
    },
    /// A Git repository cannot be used.
    Git {
        /// One of the `GLINT_SOURCE_GIT_*` codes.
        code: SourceErrorCode,
        /// What is wrong with it.
        detail: String,
    },
}

impl SourceError {
    /// The stable error code for this error.
    pub fn code(&self) -> SourceErrorCode {
        match self {
            SourceError::NotFound(_) => SourceErrorCode::NotFound,
            SourceError::NotAFile(_) => SourceErrorCode::NotAFile,
            SourceError::NotADirectory(_) => SourceErrorCode::NotADirectory,
            SourceError::PermissionDenied(_) => SourceErrorCode::PermissionDenied,
            SourceError::Unsupported { .. } => SourceErrorCode::Unsupported,
            SourceError::PackageRejected(_) => SourceErrorCode::PackageRejected,
            SourceError::StagingRootInvalid(_) => SourceErrorCode::StagingRootInvalid,
            SourceError::Io { .. } => SourceErrorCode::Io,
            SourceError::Download(error) => match error.kind() {
                HttpErrorKind::Refused => SourceErrorCode::AddressRefused,
                HttpErrorKind::Proxy => SourceErrorCode::ProxyUnusable,
                HttpErrorKind::Offline => SourceErrorCode::Offline,
                HttpErrorKind::Timeout => SourceErrorCode::Timeout,
                HttpErrorKind::NotFound => SourceErrorCode::RemoteNotFound,
                HttpErrorKind::AuthRequired => SourceErrorCode::AuthRequired,
                HttpErrorKind::TooLarge => SourceErrorCode::TooLarge,
                HttpErrorKind::Failed => SourceErrorCode::DownloadFailed,
                HttpErrorKind::Local => SourceErrorCode::Io,
            },
            SourceError::HashMismatch { .. } => SourceErrorCode::HashMismatch,
            SourceError::Git { code, .. } => *code,
        }
    }

    /// The `glint-package` error behind [`SourceErrorCode::PackageRejected`].
    pub fn package_error(&self) -> Option<&PackageError> {
        match self {
            SourceError::PackageRejected(error) => Some(error),
            _ => None,
        }
    }

    /// The kind behind [`SourceErrorCode::Unsupported`].
    pub fn unsupported_kind(&self) -> Option<SourceKind> {
        match self {
            SourceError::Unsupported { kind, .. } => Some(*kind),
            _ => None,
        }
    }

    /// Map a metadata lookup failure on `path` to a typed error.
    pub(crate) fn from_lookup(path: &std::path::Path, error: io::Error) -> SourceError {
        match error.kind() {
            io::ErrorKind::NotFound => SourceError::NotFound(path.to_path_buf()),
            io::ErrorKind::PermissionDenied => SourceError::PermissionDenied(path.to_path_buf()),
            _ => SourceError::Io {
                context: "inspect source path",
                source: error,
            },
        }
    }
}

impl From<PackageError> for SourceError {
    fn from(error: PackageError) -> Self {
        match error {
            PackageError::StagingRootInvalid(path) => SourceError::StagingRootInvalid(path),
            other => SourceError::PackageRejected(other),
        }
    }
}

impl From<HttpError> for SourceError {
    fn from(error: HttpError) -> Self {
        SourceError::Download(error)
    }
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: ", self.code())?;
        match self {
            SourceError::NotFound(path) => write!(f, "{} does not exist", path.display()),
            SourceError::NotAFile(path) => {
                write!(f, "{} is not a regular file", path.display())
            }
            SourceError::NotADirectory(path) => {
                write!(f, "{} is not a directory", path.display())
            }
            SourceError::PermissionDenied(path) => {
                write!(f, "access to {} was denied", path.display())
            }
            SourceError::Unsupported { kind, note } => {
                write!(
                    f,
                    "{} sources are not supported here: {note}",
                    kind.as_str()
                )
            }
            SourceError::PackageRejected(error) => write!(f, "{error}"),
            SourceError::StagingRootInvalid(path) => {
                write!(f, "staging root {} is unusable", path.display())
            }
            SourceError::Io { context, source } => write!(f, "{context}: {source}"),
            SourceError::Download(error) => write!(f, "{error}"),
            SourceError::HashMismatch { expected, found } => write!(
                f,
                "the download is not the expected archive: its SHA-256 is {found}, not {expected}; \
                 it was not unpacked"
            ),
            SourceError::Git { detail, .. } => f.write_str(detail),
        }
    }
}

impl std::error::Error for SourceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            SourceError::PackageRejected(error) => Some(error),
            SourceError::Io { source, .. } => Some(source),
            SourceError::Download(error) => Some(error),
            _ => None,
        }
    }
}
