//! The installer error taxonomy (INS-006).
//!
//! The `GLINT_*` codes say exactly what went wrong and where; there are too
//! many of them to explain one by one. [`InstallerFailure`] is the short list
//! of the plan's error taxonomy: what it means for the user and what to do
//! about it. Each class has a stable name, its own CLI exit code, and a message
//! and hint that every front end shows. `packages/types` gets the same table,
//! generated from this file, for the manager.
//!
//! An error outside the list (another installer holds the lock, a disk error)
//! has no class; its own code and message are all there is to say.

use std::error::Error;
use std::fmt;
use std::io;

use glint_package::{ErrorCode as PackageCode, PackageError};
use glint_sources::{SourceError, SourceErrorCode};
use glint_storage::{ErrorCategory, rusqlite};

use crate::error::{ErrorCode, InstallError};
use crate::rollback::{ApplyError, ApplyErrorCode};

/// What a failed installation, activation or rollback means for the user.
///
/// Classes are only ever added; names and exit codes never change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum InstallerFailure {
    /// The named file, directory or theme does not exist.
    SourceNotFound,
    /// The source needs a sign-in.
    AuthRequired,
    /// The download did not complete.
    DownloadFailed,
    /// Content does not match the digest it is identified by.
    HashMismatch,
    /// The package's archive or files break the package rules.
    InvalidArchive,
    /// `glint.json` is missing or invalid.
    InvalidManifest,
    /// Not possible on this system or in this build.
    UnsupportedPlatform,
    /// The theme requires a capability this system does not offer now.
    MissingCapability,
    /// The operating system refused access.
    PermissionDenied,
    /// The change conflicts with an installed release or a profile's use of
    /// it.
    DependencyConflict,
    /// The disk is full.
    FilesystemFull,
    /// The theme's surfaces did not start; an apply keeps the previous theme.
    RendererStartFailed,
    /// A native preference could not be changed; everything was put back.
    NativeApplyFailed,
    /// Native preferences may still carry the new value, or an interrupted
    /// change waits to be rolled back.
    RollbackIncomplete,
}

impl InstallerFailure {
    /// Every class, in the order of the plan.
    pub const ALL: &'static [InstallerFailure] = &[
        InstallerFailure::SourceNotFound,
        InstallerFailure::AuthRequired,
        InstallerFailure::DownloadFailed,
        InstallerFailure::HashMismatch,
        InstallerFailure::InvalidArchive,
        InstallerFailure::InvalidManifest,
        InstallerFailure::UnsupportedPlatform,
        InstallerFailure::MissingCapability,
        InstallerFailure::PermissionDenied,
        InstallerFailure::DependencyConflict,
        InstallerFailure::FilesystemFull,
        InstallerFailure::RendererStartFailed,
        InstallerFailure::NativeApplyFailed,
        InstallerFailure::RollbackIncomplete,
    ];

    /// The stable name, e.g. `hash-mismatch`.
    pub const fn as_str(self) -> &'static str {
        match self {
            InstallerFailure::SourceNotFound => "source-not-found",
            InstallerFailure::AuthRequired => "auth-required",
            InstallerFailure::DownloadFailed => "download-failed",
            InstallerFailure::HashMismatch => "hash-mismatch",
            InstallerFailure::InvalidArchive => "invalid-archive",
            InstallerFailure::InvalidManifest => "invalid-manifest",
            InstallerFailure::UnsupportedPlatform => "unsupported-platform",
            InstallerFailure::MissingCapability => "missing-capability",
            InstallerFailure::PermissionDenied => "permission-denied",
            InstallerFailure::DependencyConflict => "dependency-conflict",
            InstallerFailure::FilesystemFull => "filesystem-full",
            InstallerFailure::RendererStartFailed => "renderer-start-failed",
            InstallerFailure::NativeApplyFailed => "native-apply-failed",
            InstallerFailure::RollbackIncomplete => "rollback-incomplete",
        }
    }

    /// The class with this [name](Self::as_str).
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|f| f.as_str() == name)
    }

    /// The CLI's exit code. Four classes are the CLI's older `not-found` (7),
    /// `invalid-package` (4), `unsupported` (3) and `permission-denied` (5).
    pub const fn exit_code(self) -> u8 {
        match self {
            InstallerFailure::UnsupportedPlatform => 3,
            InstallerFailure::InvalidArchive => 4,
            InstallerFailure::PermissionDenied => 5,
            InstallerFailure::SourceNotFound => 7,
            InstallerFailure::AuthRequired => 9,
            InstallerFailure::DownloadFailed => 10,
            InstallerFailure::HashMismatch => 11,
            InstallerFailure::InvalidManifest => 12,
            InstallerFailure::MissingCapability => 13,
            InstallerFailure::DependencyConflict => 14,
            InstallerFailure::FilesystemFull => 15,
            InstallerFailure::RendererStartFailed => 16,
            InstallerFailure::NativeApplyFailed => 17,
            InstallerFailure::RollbackIncomplete => 18,
        }
    }

    /// What happened, in one sentence for a person.
    pub const fn message(self) -> &'static str {
        match self {
            InstallerFailure::SourceNotFound => "The theme or file could not be found.",
            InstallerFailure::AuthRequired => "The theme's source asks for a sign-in.",
            InstallerFailure::DownloadFailed => "The theme could not be downloaded.",
            InstallerFailure::HashMismatch => {
                "The theme's files are not the ones that were installed or published."
            }
            InstallerFailure::InvalidArchive => "The package is damaged or not allowed.",
            InstallerFailure::InvalidManifest => {
                "The theme's description (glint.json) is missing or invalid."
            }
            InstallerFailure::UnsupportedPlatform => "This does not work on this system.",
            InstallerFailure::MissingCapability => {
                "The theme needs something this system does not offer right now."
            }
            InstallerFailure::PermissionDenied => "The operating system refused access.",
            InstallerFailure::DependencyConflict => {
                "This conflicts with what is installed or in use, or needs a package that is not."
            }
            InstallerFailure::FilesystemFull => "The disk is full.",
            InstallerFailure::RendererStartFailed => "The theme's surfaces could not be opened.",
            InstallerFailure::NativeApplyFailed => {
                "A desktop setting could not be changed, so everything was put back."
            }
            InstallerFailure::RollbackIncomplete => {
                "Some desktop settings may not be back to their previous values."
            }
        }
    }

    /// What to do about it.
    pub const fn hint(self) -> &'static str {
        match self {
            InstallerFailure::SourceNotFound => {
                "Check the spelling and the path; `glint theme list` shows the installed themes."
            }
            InstallerFailure::AuthRequired => {
                "Sign in to the source with your system's credential manager, then try again."
            }
            InstallerFailure::DownloadFailed => {
                "Check the network connection and try again; installed themes keep working offline."
            }
            InstallerFailure::HashMismatch => {
                "Import the theme again from a source you trust; that replaces the damaged files. \
                 `glint safe-mode` always works."
            }
            InstallerFailure::InvalidArchive => {
                "Get the package again. If it still fails, its author has to fix what the error names."
            }
            InstallerFailure::InvalidManifest => {
                "Theme authors: `glint theme validate` names the field. Otherwise, get a newer \
                 version of the theme."
            }
            InstallerFailure::UnsupportedPlatform => {
                "Choose a theme or source that supports this system; nothing was changed."
            }
            InstallerFailure::MissingCapability => {
                "`glint doctor` lists what is available. Choose another theme or make the listed \
                 capability available, then try again."
            }
            InstallerFailure::PermissionDenied => {
                "Check who may access the path or setting named above; do not run Glint as an \
                 administrator to get around it."
            }
            InstallerFailure::DependencyConflict => {
                "Switch the profiles named above to another theme, or remove the installed release \
                 first. `glint theme remove --fallback` gives them the default theme. A theme that \
                 needs another package cannot be installed without it."
            }
            InstallerFailure::FilesystemFull => {
                "Free some disk space and try again; nothing was changed."
            }
            InstallerFailure::RendererStartFailed => {
                "Try again; `glint status` lists the surfaces and why any of them is missing."
            }
            InstallerFailure::NativeApplyFailed => {
                "Change the setting named above in your system's own settings to see whether it is \
                 locked, then try again."
            }
            InstallerFailure::RollbackIncomplete => {
                "Check the settings named above in your system's own settings. If an interrupted \
                 change still waits to be undone, run `glint recover`."
            }
        }
    }

    /// The class of an I/O error: a full disk or a refused access.
    pub fn of_io(error: &io::Error) -> Option<Self> {
        match error.kind() {
            io::ErrorKind::StorageFull => Some(InstallerFailure::FilesystemFull),
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
                Some(InstallerFailure::PermissionDenied)
            }
            _ => None,
        }
    }

    /// The class of a staging error.
    pub fn of_source(error: &SourceError) -> Option<Self> {
        if let Some(package) = error.package_error() {
            return Self::of_package(package);
        }
        match error.code() {
            SourceErrorCode::NotFound
            | SourceErrorCode::RemoteNotFound
            | SourceErrorCode::GitRefNotFound
            | SourceErrorCode::GitPathNotFound => Some(InstallerFailure::SourceNotFound),
            SourceErrorCode::AuthRequired => Some(InstallerFailure::AuthRequired),
            SourceErrorCode::AddressRefused
            | SourceErrorCode::ProxyUnusable
            | SourceErrorCode::Offline
            | SourceErrorCode::Timeout
            | SourceErrorCode::TooLarge
            | SourceErrorCode::DownloadFailed
            | SourceErrorCode::GitProtocol => Some(InstallerFailure::DownloadFailed),
            SourceErrorCode::HashMismatch => Some(InstallerFailure::HashMismatch),
            SourceErrorCode::PermissionDenied | SourceErrorCode::StagingRootInvalid => {
                Some(InstallerFailure::PermissionDenied)
            }
            SourceErrorCode::Unsupported => Some(InstallerFailure::UnsupportedPlatform),
            SourceErrorCode::NotAFile
            | SourceErrorCode::NotADirectory
            | SourceErrorCode::GitRegistry
            | SourceErrorCode::GitSubmodule
            | SourceErrorCode::GitSymlink
            | SourceErrorCode::GitLfsPointer => Some(InstallerFailure::InvalidArchive),
            _ => of_cause(error),
        }
    }

    /// The class of a package error.
    pub fn of_package(error: &PackageError) -> Option<Self> {
        match error.code() {
            PackageCode::Io => of_cause(error),
            // Something else is, or was put, where Glint's private directory
            // belongs: a matter of who may write there.
            PackageCode::StagingRootInvalid | PackageCode::StagingConflict => {
                Some(InstallerFailure::PermissionDenied)
            }
            // The package is fine; it does not fit where Glint keeps themes.
            PackageCode::PathTooLong => Some(InstallerFailure::UnsupportedPlatform),
            PackageCode::MissingManifest
            | PackageCode::ManifestNotUtf8
            | PackageCode::InvalidManifest
            | PackageCode::UnknownCapability
            | PackageCode::InvalidSurface => Some(InstallerFailure::InvalidManifest),
            PackageCode::HashMismatch | PackageCode::FileSetMismatch => {
                Some(InstallerFailure::HashMismatch)
            }
            PackageCode::PackDestinationInvalid => None,
            _ => Some(InstallerFailure::InvalidArchive),
        }
    }
}

impl fmt::Display for InstallerFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A full disk or a refused access anywhere in the chain of causes.
fn of_cause(error: &(dyn Error + 'static)) -> Option<InstallerFailure> {
    let mut next = Some(error);
    while let Some(error) = next {
        if let Some(failure) = error
            .downcast_ref::<io::Error>()
            .and_then(InstallerFailure::of_io)
        {
            return Some(failure);
        }
        if let Some(sqlite) = error.downcast_ref::<rusqlite::Error>()
            && sqlite.sqlite_error_code() == Some(rusqlite::ErrorCode::DiskFull)
        {
            return Some(InstallerFailure::FilesystemFull);
        }
        next = error.source();
    }
    None
}

impl InstallError {
    /// The taxonomy class of this error, if it has one.
    pub fn failure(&self) -> Option<InstallerFailure> {
        if let Some(package) = self.package_error() {
            return InstallerFailure::of_package(package);
        }
        match self.code() {
            ErrorCode::NotInstalled => Some(InstallerFailure::SourceNotFound),
            ErrorCode::StoreCorrupt | ErrorCode::NotAsReviewed => {
                Some(InstallerFailure::HashMismatch)
            }
            ErrorCode::InUse
            | ErrorCode::Pinned
            | ErrorCode::IdentityConflict
            | ErrorCode::ReservedId
            | ErrorCode::DependenciesUnmet => Some(InstallerFailure::DependencyConflict),
            ErrorCode::FilesystemFull => Some(InstallerFailure::FilesystemFull),
            _ if self.category() == ErrorCategory::PermissionDenied => {
                Some(InstallerFailure::PermissionDenied)
            }
            _ => of_cause(self),
        }
    }
}

impl ApplyError {
    /// The taxonomy class of this error, if it has one.
    pub fn failure(&self) -> Option<InstallerFailure> {
        match self.code() {
            ApplyErrorCode::Install => self.install_error().and_then(InstallError::failure),
            ApplyErrorCode::RecoveryRequired | ApplyErrorCode::RollbackIncomplete => {
                Some(InstallerFailure::RollbackIncomplete)
            }
            ApplyErrorCode::UnknownAdapter => Some(InstallerFailure::UnsupportedPlatform),
            ApplyErrorCode::RendererStartFailed => Some(InstallerFailure::RendererStartFailed),
            ApplyErrorCode::SnapshotFailed | ApplyErrorCode::NativeApplyFailed => {
                Some(InstallerFailure::NativeApplyFailed)
            }
            ApplyErrorCode::IrreversibleNotApproved => None,
        }
    }
}
