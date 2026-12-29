//! What the manager's commands return: the core's state read over local
//! IPC, or an honest reason why it could not be read.
//!
//! Portable on purpose (no Tauri types), so it compiles and is tested on
//! every OS even though the window host is Windows-only for now. Each call
//! opens a fresh connection with a short deadline and never retries, so a
//! stopped or hung core shows up as `unreachable` within the deadline
//! instead of a stale value. The wire types are forwarded as they are:
//! `glint-ipc` already leaves paths out of them.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use glint_diagnostics::{Findings, support_bundle};
use glint_ipc::{
    ApplyRecoveryReply, Client, ClientOptions, CoreSnapshot, Endpoint, GlintRequest, ImportOrigin,
    IpcError, PackageInfo, ProfileChangeReply, ProfileInspectReply, ProfileListReply, ResponseBody,
    ReviewTarget, StatusReply, ThemeActivationReply, ThemeExportReply, ThemeImportReply,
    ThemeListReply, ThemeRemoveReply, ThemeReviewReply,
};
use glint_preview::{CapabilityFixture, PlatformProfile, Preview, PreviewError, ThemeRuntime};
use glint_sources::http::HttpClient;
use glint_sources::stage_download;
use glint_storage::{GlintPaths, StorageError};
use serde::Serialize;
use serde_json::Value;

use crate::discover::source_problem;
use crate::sources::Download;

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

/// What the Integrations, Settings and welcome pages show about this
/// computer (MGR-009, MGR-011).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SystemReport {
    /// The `data` of `glint doctor --json`, always redacted.
    pub report: Value,
    /// What Glint's cache directory holds; `null` when it cannot be read.
    pub cache: Option<CacheUse>,
    /// The connected monitors; `null` when the system does not tell.
    pub monitors: Option<Vec<Monitor>>,
}

/// The files in Glint's cache directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct CacheUse {
    /// How many.
    pub files: u64,
    /// Their size together, in bytes.
    pub bytes: u64,
}

/// One connected monitor.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Monitor {
    /// Width in physical pixels.
    pub width: u32,
    /// Height in physical pixels.
    pub height: u32,
    /// Scale factor (1.5 for 150%).
    pub scale: f64,
    /// The part that taskbars and docks leave free, in physical pixels from the
    /// monitor's corner: x, y, width and height (MGR-008).
    pub work: [u32; 4],
    /// It is the primary one.
    pub primary: bool,
    /// Its own key in a profile, the same at another socket and after a restart
    /// (PRF-005); `null` where the system does not say which monitor it is.
    pub key: Option<String>,
}

impl From<PreviewError> for Problem {
    fn from(error: PreviewError) -> Self {
        Self::own(error.code(), error.to_string())
    }
}

/// Where a report was saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SavedReport {
    /// The new file.
    pub path: String,
}

/// Where the manager looks for the core: `GLINT_HOME` or the OS
/// directories, exactly like the daemon.
#[derive(Debug, Clone)]
pub struct Bridge {
    paths: Result<GlintPaths, Problem>,
    timeout: Duration,
    /// For the registries (MGR-005). The core has no network code.
    http: HttpClient,
}

impl Bridge {
    /// Resolve the core's paths from the environment.
    pub fn from_env() -> Self {
        Self {
            paths: GlintPaths::resolve().map_err(|error| Problem::from(&error)),
            timeout: DEFAULT_TIMEOUT,
            http: HttpClient::new(),
        }
    }

    /// Talk to the core serving `paths`.
    pub fn new(paths: GlintPaths) -> Self {
        Self {
            paths: Ok(paths),
            timeout: DEFAULT_TIMEOUT,
            http: HttpClient::new(),
        }
    }

    /// With this per-answer deadline.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Read the registries with this client.
    #[must_use]
    pub fn with_http(mut self, http: HttpClient) -> Self {
        self.http = http;
        self
    }

    pub(crate) fn http(&self) -> &HttpClient {
        &self.http
    }

    pub(crate) fn paths(&self) -> Result<&GlintPaths, Problem> {
        self.paths.as_ref().map_err(Clone::clone)
    }

    /// Fails as fast as a read does when no core answers.
    pub(crate) fn reachable(&self) -> Result<(), Problem> {
        self.connect().map(drop)
    }

    fn connect(&self) -> Result<Client, Problem> {
        self.connect_for(self.timeout)
    }

    fn connect_for(&self, timeout: Duration) -> Result<Client, Problem> {
        let paths = self.paths()?;
        let endpoint = Endpoint::read(paths).map_err(|error| Problem::from(&error))?;
        Client::connect_with(&endpoint, options(timeout)).map_err(|error| Problem::from(&error))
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
    pub(crate) fn operate(&self, request: GlintRequest) -> Result<ResponseBody, Problem> {
        self.reachable()?;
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

    /// `theme-import` of exactly the package that was reviewed, with where it
    /// was downloaded from if it was.
    ///
    /// # Errors
    ///
    /// Why the core did not answer or refused; nothing changed then.
    pub fn import(
        &self,
        path: &Path,
        reviewed: String,
        origin: Option<ImportOrigin>,
    ) -> Result<ThemeImportReply, Problem> {
        let request = GlintRequest::ThemeImport {
            path: text(path),
            reviewed: Some(reviewed),
            origin,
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
        self.activate(GlintRequest::ThemeUse { theme: digest })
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
        let destination = free_path(folder, &stem, "glint")?;
        let request = GlintRequest::ThemeExport {
            theme: digest,
            destination: text(&destination),
        };
        match self.operate(request)? {
            ResponseBody::ThemeExported(reply) => Ok(reply),
            _ => Err(unexpected()),
        }
    }

    /// `safe-mode`: the bundled default theme in a profile of its own.
    ///
    /// # Errors
    ///
    /// Why the core did not answer or refused.
    pub fn safe_mode(&self) -> Result<ThemeActivationReply, Problem> {
        self.activate(GlintRequest::SafeMode)
    }

    /// `theme-revert`: the theme that was active before, in its profile.
    ///
    /// # Errors
    ///
    /// Why the core did not answer, or that there is nothing to go back to.
    pub fn revert(&self) -> Result<ThemeActivationReply, Problem> {
        self.activate(GlintRequest::ThemeRevert)
    }

    /// Show one or two themes on a simulated desktop of `platform` (MGR-003):
    /// installed releases, by digest, and a downloaded one that is not
    /// installed. The core only says where they came from: the files are read
    /// from the store, or unpacked in private, and checked. Nothing is changed.
    ///
    /// # Errors
    ///
    /// Why the core did not answer, or why a release cannot be shown.
    pub fn preview(
        &self,
        themes: &[String],
        offered: Option<&Download>,
        platform: &str,
    ) -> Result<Preview, Problem> {
        if !(1..=2).contains(&(themes.len() + usize::from(offered.is_some()))) {
            return Err(Problem::bridge_failed("preview one theme or two"));
        }
        let fixture = CapabilityFixture {
            platform: PlatformProfile::find(platform)?,
            ..CapabilityFixture::default()
        };
        let installed = self.themes()?.packages;
        let releases = themes
            .iter()
            .map(|digest| {
                installed
                    .iter()
                    .find(|package| package.digest == *digest)
                    .map(|package| (package.digest.as_str(), package.origin.as_str()))
                    .ok_or_else(|| {
                        Problem::own("GLINT_INSTALL_NOT_INSTALLED", "the theme is not installed")
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let staged = offered
            .map(|Download { path, origin, .. }| {
                let folder = path.parent().unwrap_or(path);
                stage_download(path, origin, folder).map_err(|error| source_problem(&error))
            })
            .transpose()?;
        let runtime = ThemeRuntime::new(self.paths()?.clone());
        Ok(runtime.preview(&releases, staged, fixture)?)
    }

    /// `recover-apply`: undo a change that was interrupted.
    ///
    /// # Errors
    ///
    /// Why the core did not answer, or what could not be restored.
    pub fn recover(&self) -> Result<ApplyRecoveryReply, Problem> {
        match self.operate(GlintRequest::RecoverApply)? {
            ResponseBody::ApplyRecovered(reply) => Ok(reply),
            _ => Err(unexpected()),
        }
    }

    /// `profile-list` (PRF-004).
    ///
    /// # Errors
    ///
    /// Why the core did not answer.
    pub fn profiles(&self) -> Result<ProfileListReply, Problem> {
        match self.operate(GlintRequest::ProfileList)? {
            ResponseBody::ProfileList(reply) => Ok(reply),
            _ => Err(unexpected()),
        }
    }

    /// `profile-create` with an installed theme as its base.
    ///
    /// # Errors
    ///
    /// Why the core did not answer or refused.
    pub fn create_profile(
        &self,
        profile: String,
        theme: String,
    ) -> Result<ProfileChangeReply, Problem> {
        self.change_profile(GlintRequest::ProfileCreate {
            profile,
            theme: Some(theme),
        })
    }

    /// `profile-set-surface`; without a theme the surface goes back to the
    /// profile's base theme.
    ///
    /// # Errors
    ///
    /// Why the core did not answer or refused; nothing changed then.
    pub fn set_surface(
        &self,
        profile: String,
        surface: String,
        theme: Option<String>,
    ) -> Result<ProfileChangeReply, Problem> {
        self.change_profile(GlintRequest::ProfileSetSurface {
            profile,
            surface,
            theme,
        })
    }

    fn change_profile(&self, request: GlintRequest) -> Result<ProfileChangeReply, Problem> {
        match self.operate(request)? {
            ResponseBody::ProfileChanged(reply) => Ok(reply),
            _ => Err(unexpected()),
        }
    }

    /// `profile-inspect`: what a profile gives, as it is stored or as
    /// `document` says (MGR-007). Changes nothing.
    ///
    /// # Errors
    ///
    /// Why the core did not answer, or what is wrong with the document.
    pub fn inspect_profile(
        &self,
        profile: String,
        document: Option<Value>,
    ) -> Result<ProfileInspectReply, Problem> {
        match self.operate(GlintRequest::ProfileInspect { profile, document })? {
            ResponseBody::ProfileInspected(reply) => Ok(*reply),
            _ => Err(unexpected()),
        }
    }

    /// `profile-save`: replace a profile that still has `revision`.
    ///
    /// # Errors
    ///
    /// Why the core did not answer or refused; nothing changed then.
    pub fn save_profile(
        &self,
        revision: u64,
        document: Value,
    ) -> Result<ProfileChangeReply, Problem> {
        self.change_profile(GlintRequest::ProfileSave { revision, document })
    }

    /// `profile-use`.
    ///
    /// # Errors
    ///
    /// Why the core did not answer or refused; the profile before stays then.
    pub fn use_profile(&self, profile: String) -> Result<ThemeActivationReply, Problem> {
        self.activate(GlintRequest::ProfileUse { profile })
    }

    fn activate(&self, request: GlintRequest) -> Result<ThemeActivationReply, Problem> {
        match self.operate(request)? {
            ResponseBody::ThemeActivated(reply) => Ok(*reply),
            _ => Err(unexpected()),
        }
    }

    /// Ask the core to shut down, as `glint-daemon` does when it is stopped.
    ///
    /// # Errors
    ///
    /// Why the core did not answer.
    pub fn stop_core(&self) -> Result<bool, Problem> {
        self.connect()?
            .shutdown()
            .map_err(|error| Problem::from(&error))
    }

    fn findings(&self) -> Findings {
        glint_diagnostics::doctor(
            self.paths.as_ref().map_err(|problem| &problem.message),
            options(self.timeout),
            // The manager's window runs on Windows only (ADR 0011).
            None,
            // It names no adapter; the core's warnings say when it is too old.
            None,
            false,
        )
    }

    /// What `glint doctor --json` reports, redacted, and the cache's size.
    /// Works without a core and sends nothing anywhere.
    pub fn system_report(&self, monitors: Option<Vec<Monitor>>) -> SystemReport {
        SystemReport {
            report: self.findings().finish().0,
            cache: self
                .paths
                .as_ref()
                .ok()
                .and_then(|paths| cache_use(paths.cache_dir()).ok()),
            monitors,
        }
    }

    /// Write the support bundle of `glint doctor -o` into `folder`, under a
    /// name that is free there. It is always redacted.
    ///
    /// # Errors
    ///
    /// A failure when the file cannot be written.
    pub fn save_report(&self, folder: &Path) -> Result<SavedReport, Problem> {
        let findings = self.findings();
        let redactor = findings.redactor().clone();
        let bundle = support_bundle(&findings.finish().0, &redactor);
        let path = free_path(folder, "glint-diagnostics", "json")?;
        File::create_new(&path)
            .and_then(|mut file| file.write_all(&bundle))
            .map_err(|error| {
                Problem::bridge_failed(format!("the report could not be saved: {error}"))
            })?;
        Ok(SavedReport { path: text(&path) })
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

fn options(timeout: Duration) -> ClientOptions {
    ClientOptions::default()
        .with_timeout(timeout)
        .with_name(CLIENT_NAME)
}

/// A name in `folder` that nothing has yet.
fn free_path(folder: &Path, stem: &str, extension: &str) -> Result<PathBuf, Problem> {
    (1u32..)
        .map(|n| match n {
            1 => folder.join(format!("{stem}.{extension}")),
            n => folder.join(format!("{stem} ({n}).{extension}")),
        })
        .find(|path| !path.exists())
        .ok_or_else(unexpected)
}

/// Count the files under `dir`; links are not followed.
fn cache_use(dir: &Path) -> io::Result<CacheUse> {
    let mut found = CacheUse::default();
    let entries = match fs::read_dir(dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(found),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            let below = cache_use(&entry.path())?;
            found.files += below.files;
            found.bytes += below.bytes;
        } else if kind.is_file() {
            found.files += 1;
            found.bytes += entry.metadata()?.len();
        }
    }
    Ok(found)
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub(crate) fn unexpected() -> Problem {
    Problem::bridge_failed("the core sent an answer to another question")
}
