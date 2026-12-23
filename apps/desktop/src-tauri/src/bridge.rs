//! What the manager's commands return: the core's state read over local
//! IPC, or an honest reason why it could not be read.
//!
//! Portable on purpose (no Tauri types), so it compiles and is tested on
//! every OS even though the window host is Windows-only for now. Each call
//! opens a fresh connection with a short deadline and never retries, so a
//! stopped or hung core shows up as `unreachable` within the deadline
//! instead of a stale value. The wire types are forwarded as they are:
//! `glint-ipc` already leaves paths out of them.

use std::path::Path;
use std::time::{Duration, Instant};

use glint_ipc::{
    Client, ClientOptions, CoreSnapshot, Endpoint, GlintRequest, IpcError, PackageInfo,
    ResponseBody, ReviewTarget, StatusReply, ThemeActivationReply, ThemeExportReply,
    ThemeImportReply, ThemeListReply, ThemeRemoveReply, ThemeReviewReply,
};
use glint_storage::{GlintPaths, StorageError};
use serde::Serialize;

/// How long the manager waits for the handshake and for each answer.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(2);

/// How long the manager waits for a theme operation, which may have to unpack
/// and check a large package. As long as the CLI waits.
pub const OPERATION_TIMEOUT: Duration = Duration::from_secs(90);

/// The client name the manager sends in its `hello`.
pub const CLIENT_NAME: &str = concat!("glint-desktop/", env!("CARGO_PKG_VERSION"));

/// Why the core could not be read or refused an operation. `code` is the
/// stable code: the component's own one for an operation (`GLINT_INSTALL_*`,
/// `GLINT_PACKAGE_*`), else `GLINT_IPC_*` or `GLINT_STORAGE_*`; `category` keeps unsupported, permission-denied,
/// unavailable, timeout and failure apart so the UI never shows one as
/// another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// The stable code.
    pub code: String,
    /// `unsupported`, `permission-denied`, `unavailable`, `timeout` or
    /// `failure`.
    pub category: &'static str,
    /// Human-readable detail (not stable).
    pub message: String,
    /// The class in the installer error taxonomy (INS-006), if it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
    /// The profiles that use a release that was not removed.
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    pub profiles: Box<[String]>,
    /// The profiles that no longer use a release whose removal then failed.
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    pub moved_profiles: Box<[String]>,
}

/// The code for a failure inside the manager itself (a worker thread that
/// did not finish), never a core state.
pub const BRIDGE_FAILED: &str = "GLINT_DESKTOP_BRIDGE_FAILED";

impl Problem {
    /// A failure inside the manager's own bridge.
    pub fn bridge_failed(message: impl Into<String>) -> Self {
        Self::own(BRIDGE_FAILED, message)
    }

    /// A failure of the manager with its own `code`.
    pub(crate) fn own(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            category: "failure",
            message: message.into(),
            failure: None,
            profiles: Box::default(),
            moved_profiles: Box::default(),
        }
    }
}

impl From<&IpcError> for Problem {
    fn from(error: &IpcError) -> Self {
        let operation = error.operation();
        let detail = |name: &str| operation.and_then(|failure| failure.details.get(name));
        let names = |name: &str| {
            detail(name)
                .and_then(|names| names.as_array())
                .into_iter()
                .flatten()
                .filter_map(|name| name.as_str())
                .map(str::to_owned)
                .collect()
        };
        Self {
            code: operation.map_or_else(
                || error.code().as_str().to_owned(),
                |failure| failure.code.clone(),
            ),
            category: error.category().as_str(),
            message: error.message().to_owned(),
            failure: detail("taxonomy")
                .and_then(|class| class.as_str())
                .map(str::to_owned),
            profiles: names("profiles"),
            moved_profiles: names("movedProfiles"),
        }
    }
}

impl From<&StorageError> for Problem {
    fn from(error: &StorageError) -> Self {
        use glint_storage::ErrorCategory as C;
        let category = match error.category() {
            C::Unsupported => "unsupported",
            C::PermissionDenied => "permission-denied",
            C::Unavailable => "unavailable",
            C::Timeout => "timeout",
            _ => "failure",
        };
        Self {
            category,
            ..Self::own(error.code().as_str(), error.to_string())
        }
    }
}

/// The answer to the `daemon_status` command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum DaemonStatus {
    /// The core answered.
    Connected {
        /// The negotiated IPC API version.
        api_version: u32,
        /// The server's name from its `welcome`.
        server: String,
        /// `get-status`.
        status: StatusReply,
        /// The sequence number `snapshot` reflects.
        sequence: u64,
        /// `get-snapshot`.
        snapshot: Box<CoreSnapshot>,
    },
    /// The core could not be read; nothing is shown as if it were.
    Unreachable {
        /// Why.
        problem: Problem,
    },
}

/// The answer to the `daemon_ping` command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum PingResult {
    /// The core answered `pong`.
    Connected {
        /// Connect, handshake and ping, in milliseconds.
        round_trip_ms: u64,
    },
    /// No answer.
    Unreachable {
        /// Why.
        problem: Problem,
    },
}

/// Where the manager looks for the core: `GLINT_HOME` or the OS
/// directories, exactly like the daemon.
#[derive(Debug, Clone)]
pub struct Bridge {
    paths: Result<GlintPaths, Problem>,
    timeout: Duration,
}

impl Bridge {
    /// Resolve the core's paths from the environment.
    pub fn from_env() -> Self {
        Self {
            paths: GlintPaths::resolve().map_err(|error| Problem::from(&error)),
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Talk to the core serving `paths`.
    pub fn new(paths: GlintPaths) -> Self {
        Self {
            paths: Ok(paths),
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// With this per-answer deadline.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    fn connect(&self) -> Result<Client, Problem> {
        self.connect_for(self.timeout)
    }

    fn connect_for(&self, timeout: Duration) -> Result<Client, Problem> {
        let paths = self.paths.as_ref().map_err(Clone::clone)?;
        let endpoint = Endpoint::read(paths).map_err(|error| Problem::from(&error))?;
        let options = ClientOptions::default()
            .with_timeout(timeout)
            .with_name(CLIENT_NAME);
        Client::connect_with(&endpoint, options).map_err(|error| Problem::from(&error))
    }

    /// `get-status` and `get-snapshot` on one fresh connection.
    pub fn status(&self) -> DaemonStatus {
        let read = || -> Result<DaemonStatus, Problem> {
            let mut client = self.connect()?;
            let status = client.status().map_err(|error| Problem::from(&error))?;
            let reply = client.snapshot().map_err(|error| Problem::from(&error))?;
            Ok(DaemonStatus::Connected {
                api_version: client.api_version(),
                server: client.welcome().server.clone(),
                status,
                sequence: reply.sequence,
                snapshot: Box::new(reply.snapshot),
            })
        };
        read().unwrap_or_else(|problem| DaemonStatus::Unreachable { problem })
    }

    /// One theme operation on a fresh connection, as `glint theme` sends it:
    /// the core does the work, so both front ends behave the same.
    fn operate(&self, request: GlintRequest) -> Result<ResponseBody, Problem> {
        // Without a core this fails as fast as a read does.
        self.connect()?;
        self.connect_for(OPERATION_TIMEOUT)?
            .request(request)
            .map_err(|error| Problem::from(&error))
    }

    /// `theme-list`: every installed release and the active profile.
    ///
    /// # Errors
    ///
    /// Why the core did not answer or refused.
    pub fn themes(&self) -> Result<ThemeListReply, Problem> {
        match self.operate(GlintRequest::ThemeList)? {
            ResponseBody::ThemeList(reply) => Ok(reply),
            _ => Err(unexpected()),
        }
    }

    /// `theme-review` of a package on disk.
    ///
    /// # Errors
    ///
    /// Why the core did not answer, or why the package is not valid.
    pub fn review_file(&self, path: &Path) -> Result<ThemeReviewReply, Problem> {
        self.review(ReviewTarget::Path(text(path)))
    }

    /// `theme-review` of an installed release.
    ///
    /// # Errors
    ///
    /// Why the core did not answer or refused.
    pub fn review_installed(&self, digest: &str) -> Result<ThemeReviewReply, Problem> {
        self.review(ReviewTarget::Theme(digest.to_owned()))
    }

    fn review(&self, target: ReviewTarget) -> Result<ThemeReviewReply, Problem> {
        match self.operate(GlintRequest::ThemeReview(target))? {
            ResponseBody::ThemeReviewed(reply) => Ok(*reply),
            _ => Err(unexpected()),
        }
    }

    /// `theme-import` of exactly the package that was reviewed.
    ///
    /// # Errors
    ///
    /// Why the core did not answer or refused; nothing changed then.
    pub fn import(&self, path: &Path, reviewed: String) -> Result<ThemeImportReply, Problem> {
        let request = GlintRequest::ThemeImport {
            path: text(path),
            reviewed: Some(reviewed),
        };
        match self.operate(request)? {
            ResponseBody::ThemeImported(reply) => Ok(*reply),
            _ => Err(unexpected()),
        }
    }

    /// `theme-use`.
    ///
    /// # Errors
    ///
    /// Why the core did not answer or refused; the theme before stays then.
    pub fn use_theme(&self, digest: String) -> Result<ThemeActivationReply, Problem> {
        match self.operate(GlintRequest::ThemeUse { theme: digest })? {
            ResponseBody::ThemeActivated(reply) => Ok(*reply),
            _ => Err(unexpected()),
        }
    }

    /// `theme-pin`: the release as it is now.
    ///
    /// # Errors
    ///
    /// Why the core did not answer or refused.
    pub fn pin(&self, digest: String, pinned: bool) -> Result<PackageInfo, Problem> {
        let request = GlintRequest::ThemePin {
            theme: digest,
            pinned,
        };
        match self.operate(request)? {
            ResponseBody::ThemePinned(reply) => Ok(reply.package),
            _ => Err(unexpected()),
        }
    }

    /// `theme-remove`, with the default theme for the profiles that use it
    /// when `fallback` is set.
    ///
    /// # Errors
    ///
    /// Why the core did not answer or refused, with the profiles that use the
    /// release.
    pub fn remove(&self, digest: String, fallback: bool) -> Result<ThemeRemoveReply, Problem> {
        let request = GlintRequest::ThemeRemove {
            theme: digest,
            fallback,
        };
        match self.operate(request)? {
            ResponseBody::ThemeRemoved(reply) => Ok(reply),
            _ => Err(unexpected()),
        }
    }

    /// `theme-export` into `folder`, under a name that is free there.
    ///
    /// # Errors
    ///
    /// Why the core did not answer or refused.
    pub fn export(&self, digest: String, folder: &Path) -> Result<ThemeExportReply, Problem> {
        let package = self.review_installed(&digest)?;
        let stem = format!("{}-{}", package.id, package.version);
        let destination = (1u32..)
            .map(|n| match n {
                1 => folder.join(format!("{stem}.glint")),
                n => folder.join(format!("{stem} ({n}).glint")),
            })
            .find(|path| !path.exists())
            .ok_or_else(unexpected)?;
        let request = GlintRequest::ThemeExport {
            theme: digest,
            destination: text(&destination),
        };
        match self.operate(request)? {
            ResponseBody::ThemeExported(reply) => Ok(reply),
            _ => Err(unexpected()),
        }
    }

    /// `ping` on a fresh connection.
    pub fn ping(&self) -> PingResult {
        let started = Instant::now();
        let ping = || -> Result<(), Problem> {
            self.connect()?
                .ping()
                .map_err(|error| Problem::from(&error))
        };
        match ping() {
            Ok(()) => PingResult::Connected {
                round_trip_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            },
            Err(problem) => PingResult::Unreachable { problem },
        }
    }
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn unexpected() -> Problem {
    Problem::bridge_failed("the core sent an answer to another question")
}
