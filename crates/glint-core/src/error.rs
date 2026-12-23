//! Typed core errors with stable codes.

use std::fmt;

use glint_daemon::DaemonError;
use glint_shell::ShellError;
use glint_storage::{ErrorCategory, StorageError};

use crate::instance::{InstanceError, InstanceOwner};
use crate::lifecycle::BootStage;

/// Stable, machine-readable core error codes.
///
/// The string form returned by [`ErrorCode::as_str`] (`GLINT_CORE_*`) is the
/// stable contract. Codes are only ever added, never renamed or reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum ErrorCode {
    /// Glint's directories could not be resolved or created.
    PathsUnavailable,
    /// A daemon stage failed (see [`CoreError::source_code`]).
    DaemonFailed,
    /// The shell failed to start or to release its surfaces.
    ShellFailed,
    /// The call does not fit the runtime's lifecycle state.
    InvalidState,
    /// Another Glint core already runs for this user (COR-002); see
    /// [`CoreError::owner`]. The database was not opened.
    AlreadyRunning,
    /// The instance lock could not be taken or released for another reason.
    InstanceLockFailed,
    /// The local IPC endpoint could not be served (COR-003); see
    /// [`CoreError::source_code`] for the `GLINT_IPC_*` code.
    IpcFailed,
    /// A launch argument is not an intent Glint accepts (COR-012).
    IntentRejected,
    /// A second launch found no running core to hand its intent to.
    HandoffNoCore,
    /// The running core did not answer a second launch in time.
    HandoffUnreachable,
    /// The core was asked to open a manager it does not have.
    ManagerUnavailable,
}

impl ErrorCode {
    /// Every code, in declaration order.
    pub const ALL: &'static [ErrorCode] = &[
        ErrorCode::PathsUnavailable,
        ErrorCode::DaemonFailed,
        ErrorCode::ShellFailed,
        ErrorCode::InvalidState,
        ErrorCode::AlreadyRunning,
        ErrorCode::InstanceLockFailed,
        ErrorCode::IpcFailed,
        ErrorCode::IntentRejected,
        ErrorCode::HandoffNoCore,
        ErrorCode::HandoffUnreachable,
        ErrorCode::ManagerUnavailable,
    ];

    /// The stable string form, e.g. `GLINT_CORE_PATHS_UNAVAILABLE`.
    pub const fn as_str(self) -> &'static str {
        match self {
            ErrorCode::PathsUnavailable => "GLINT_CORE_PATHS_UNAVAILABLE",
            ErrorCode::DaemonFailed => "GLINT_CORE_DAEMON_FAILED",
            ErrorCode::ShellFailed => "GLINT_CORE_SHELL_FAILED",
            ErrorCode::InvalidState => "GLINT_CORE_INVALID_STATE",
            ErrorCode::AlreadyRunning => "GLINT_CORE_ALREADY_RUNNING",
            ErrorCode::InstanceLockFailed => "GLINT_CORE_INSTANCE_LOCK_FAILED",
            ErrorCode::IpcFailed => "GLINT_CORE_IPC_FAILED",
            ErrorCode::IntentRejected => "GLINT_CORE_INTENT_REJECTED",
            ErrorCode::HandoffNoCore => "GLINT_CORE_HANDOFF_NO_CORE",
            ErrorCode::HandoffUnreachable => "GLINT_CORE_HANDOFF_UNREACHABLE",
            ErrorCode::ManagerUnavailable => "GLINT_CORE_MANAGER_UNAVAILABLE",
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A core failure: a stable [`ErrorCode`], the boot stage it happened in
/// (if any), the underlying component's stable code, a category that keeps
/// unsupported, permission-denied, unavailable, timeout and failure apart,
/// and a message (not stable).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreError {
    code: ErrorCode,
    stage: Option<BootStage>,
    source_code: Option<String>,
    category: ErrorCategory,
    message: String,
    owner: Option<InstanceOwner>,
}

impl CoreError {
    /// A new error.
    pub fn new(
        code: ErrorCode,
        stage: Option<BootStage>,
        category: ErrorCategory,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code,
            stage,
            source_code: None,
            category,
            message: message.into(),
            owner: None,
        }
    }

    pub(crate) fn instance(stage: Option<BootStage>, error: &InstanceError) -> Self {
        match error {
            InstanceError::AlreadyRunning { owner, .. } => {
                let mut core = Self::new(
                    ErrorCode::AlreadyRunning,
                    stage,
                    ErrorCategory::Unavailable,
                    error.to_string(),
                );
                core.owner = owner.clone();
                core
            }
            InstanceError::Io { source, .. } => Self::new(
                ErrorCode::InstanceLockFailed,
                stage,
                match source.kind() {
                    std::io::ErrorKind::PermissionDenied => ErrorCategory::PermissionDenied,
                    std::io::ErrorKind::Unsupported => ErrorCategory::Unsupported,
                    _ => ErrorCategory::Failure,
                },
                error.to_string(),
            ),
        }
    }

    pub(crate) fn with_source_code(mut self, code: impl Into<String>) -> Self {
        self.source_code = Some(code.into());
        self
    }

    pub(crate) fn paths(error: &StorageError) -> Self {
        Self::new(
            ErrorCode::PathsUnavailable,
            Some(BootStage::ResolvePaths),
            error.category(),
            error.to_string(),
        )
        .with_source_code(error.code().as_str())
    }

    pub(crate) fn daemon(stage: Option<BootStage>, error: &DaemonError) -> Self {
        // The most specific stable code: the installer's or storage's code
        // when the daemon only wraps it.
        let source = match error.install_error() {
            Some(install) => match install.storage_error() {
                Some(storage) => storage.code().as_str().to_owned(),
                None => install.code().as_str().to_owned(),
            },
            None => error.code().as_str().to_owned(),
        };
        Self::new(
            ErrorCode::DaemonFailed,
            stage,
            error.category(),
            error.to_string(),
        )
        .with_source_code(source)
    }

    pub(crate) fn shell(stage: Option<BootStage>, error: &ShellError) -> Self {
        Self::new(
            ErrorCode::ShellFailed,
            stage,
            ErrorCategory::Failure,
            error.to_string(),
        )
        .with_source_code(error.code())
    }

    pub(crate) fn invalid_state(message: impl Into<String>) -> Self {
        Self::new(
            ErrorCode::InvalidState,
            None,
            ErrorCategory::Failure,
            message,
        )
    }

    /// The stable code.
    pub fn code(&self) -> ErrorCode {
        self.code
    }

    /// The boot stage that failed, if the error happened during boot.
    pub fn stage(&self) -> Option<BootStage> {
        self.stage
    }

    /// The underlying component's stable code (`GLINT_STORAGE_*`,
    /// `GLINT_INSTALL_*`, `GLINT_DAEMON_*`, `GLINT_SHELL_*`), if any.
    pub fn source_code(&self) -> Option<&str> {
        self.source_code.as_deref()
    }

    /// The broad category.
    pub fn category(&self) -> ErrorCategory {
        self.category
    }

    /// Human-readable detail (not stable).
    pub fn message(&self) -> &str {
        &self.message
    }

    /// The running instance behind [`ErrorCode::AlreadyRunning`], when its
    /// owner record could be read.
    pub fn owner(&self) -> Option<&InstanceOwner> {
        self.owner.as_ref()
    }
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.code)?;
        if let Some(stage) = self.stage {
            write!(f, " at {stage}")?;
        }
        if let Some(source) = &self.source_code {
            write!(f, " ({source})")?;
        }
        write!(f, ": {}", self.message)
    }
}

impl std::error::Error for CoreError {}
