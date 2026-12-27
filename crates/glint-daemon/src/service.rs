//! The daemon's service contract (COR-001).
//!
//! [`DaemonService`] is the typed interface the core calls, one method per
//! boot stage plus shutdown. In the single-process MVP (ADR 0001) the core
//! holds a [`Daemon`](crate::Daemon) directly; when the daemon moves into
//! its own process (COR-007) an IPC client implements the same trait, so
//! the requests, results and errors stay the same and only the transport
//! changes. Every value crossing the contract is owned data: no handle to
//! the database or the installer ever leaves the daemon.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use glint_installer::{InstallerFailure, RecoveryReport, RollbackReport, SurfaceHost};
use glint_platform::{
    Accessibility, ActivationRefusal, ActivationReport, Capability, CapabilityError, CapabilityId,
};
use glint_schema::{AppConfig, ConfigDiagnostic, ConfigErrorCode};
use glint_storage::{ActiveTheme, GlintPaths};
use glint_surfaces::{SurfaceContent, SurfaceDefinition, SurfaceGrants, SurfacePlaces};

use crate::apply::{ApplyRequest, DesiredState};
use crate::error::{DaemonError, refusal_failure};
use crate::operations::{ThemeOperation, ThemeOutcome};
use crate::resolution::ProfileResolution;

/// The daemon's state authority, driven by the core one boot stage at a
/// time. Stages must run in declaration order; calling one early fails with
/// [`ErrorCode::InvalidState`](crate::ErrorCode::InvalidState).
pub trait DaemonService {
    /// Open the state database and the installer (taking the installer
    /// lock) and run startup recovery.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::StateUnavailable`](crate::ErrorCode::StateUnavailable).
    fn open_state(&mut self, paths: &GlintPaths) -> Result<StateReport, DaemonError>;

    /// Merge the bundled defaults with the user `config.toml`. A rejected
    /// user config is reported and the defaults are used.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::InvalidState`](crate::ErrorCode::InvalidState) before
    /// [`open_state`](Self::open_state).
    fn resolve_config(&mut self) -> Result<ConfigReport, DaemonError>;

    /// Discover host capabilities through the capability adapter. A failed
    /// discovery is reported (every capability is then unusable), not
    /// returned as an error.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::InvalidState`](crate::ErrorCode::InvalidState) before
    /// [`resolve_config`](Self::resolve_config).
    fn discover_capabilities(&mut self) -> Result<CapabilityReport, DaemonError>;

    /// Ask the adapter again while serving. Returns the new report when the
    /// availability of anything changed, `None` when all is as before. A
    /// service without live capabilities keeps the default.
    ///
    /// # Errors
    ///
    /// [`DaemonError::InvalidState`] before discovery.
    fn refresh_capabilities(&mut self) -> Result<Option<CapabilityReport>, DaemonError> {
        Ok(None)
    }

    /// Load the active profile and its lock, verify every release it names
    /// against its content address, and resolve what each surface presents.
    /// Whatever cannot be used falls back per surface to the base theme and
    /// then to the bundled default theme, with a reason; any failure to
    /// resolve at all selects the bundled default theme (COR-005, COR-011).
    ///
    /// # Errors
    ///
    /// [`ErrorCode::FallbackDisabled`](crate::ErrorCode::FallbackDisabled),
    /// [`ErrorCode::DefaultThemeInvalid`](crate::ErrorCode::DefaultThemeInvalid)
    /// or [`ErrorCode::InvalidState`](crate::ErrorCode::InvalidState).
    fn select_theme(&mut self) -> Result<ThemeSelection, DaemonError>;

    /// With a reason, present and activate nothing but the bundled default theme
    /// from now on: the host's engine is too old for other people's code
    /// (RND-010).
    fn set_bundled_only(&mut self, _reason: Option<String>) {}

    /// Where the daemon is in its lifecycle.
    fn status(&self) -> DaemonStatus;

    /// Flush state (mirror the active theme record), close the database and
    /// release the installer lock. Safe to call in any state; a second call
    /// does nothing.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::FlushFailed`](crate::ErrorCode::FlushFailed); the
    /// database and the installer lock are released anyway.
    fn shutdown(&mut self) -> Result<FlushReport, DaemonError>;

    /// Run a theme operation a client asked for (CLI-006) on the daemon's
    /// own installer, once the daemon is serving. The core then re-selects
    /// the theme when [`ThemeOperation::changes_state`].
    ///
    /// The default refuses with
    /// [`ErrorCode::OperationUnsupported`](crate::ErrorCode::OperationUnsupported).
    ///
    /// # Errors
    ///
    /// [`ErrorCode::OperationFailed`](crate::ErrorCode::OperationFailed)
    /// wrapping the installer or staging error (nothing was changed),
    /// [`ErrorCode::InvalidRequest`](crate::ErrorCode::InvalidRequest) or
    /// [`ErrorCode::InvalidState`](crate::ErrorCode::InvalidState) before
    /// boot finished.
    fn theme_operation(&mut self, operation: ThemeOperation) -> Result<ThemeOutcome, DaemonError> {
        Err(DaemonError::OperationUnsupported(operation.name()))
    }

    /// Plan an apply (COR-006): validate the installed releases, run the
    /// capability gate and compare native preferences. Nothing the user
    /// sees changes; the caller shows [`DesiredState::native`] and asks for
    /// approval when it is not empty.
    ///
    /// The default refuses with
    /// [`ErrorCode::OperationUnsupported`](crate::ErrorCode::OperationUnsupported).
    ///
    /// # Errors
    ///
    /// [`ErrorCode::ThemeIncompatible`](crate::ErrorCode::ThemeIncompatible)
    /// for a missing hard capability unless the request chose partial mode,
    /// [`ErrorCode::OperationFailed`](crate::ErrorCode::OperationFailed) for
    /// a missing or damaged release,
    /// [`ErrorCode::ApplyFailed`](crate::ErrorCode::ApplyFailed) when a
    /// native preference cannot be read.
    fn plan_apply(&mut self, request: ApplyRequest) -> Result<DesiredState, DaemonError> {
        let _ = request;
        Err(DaemonError::OperationUnsupported("apply"))
    }

    /// Commit a planned apply as one journalled transaction: stage the new
    /// surfaces beside the current ones, change the approved native
    /// preferences, then activate the profile. A failed step restores the
    /// preferences and keeps the current surfaces.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::NativeNotApproved`](crate::ErrorCode::NativeNotApproved)
    /// when the plan changes native preferences and `approved` is false
    /// (nothing was changed),
    /// [`ErrorCode::ApplyFailed`](crate::ErrorCode::ApplyFailed) with the
    /// rollback report, or
    /// [`ErrorCode::OperationFailed`](crate::ErrorCode::OperationFailed).
    fn apply(
        &mut self,
        desired: DesiredState,
        approved: bool,
        surfaces: &mut dyn SurfaceHost,
    ) -> Result<ThemeOutcome, DaemonError> {
        let _ = (desired, approved, surfaces);
        Err(DaemonError::OperationUnsupported("apply"))
    }
}

/// Where a daemon is in its lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DaemonStatus {
    /// Nothing opened yet.
    Created,
    /// State database and installer are open.
    StateOpen,
    /// Configuration resolved.
    Configured,
    /// Capabilities discovered.
    CapabilitiesKnown,
    /// A theme is selected; the daemon is serving.
    Serving,
    /// Shut down; state is closed.
    Stopped,
}

/// What [`DaemonService::open_state`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct StateReport {
    /// The data directory holding the database and the store.
    pub data_dir: PathBuf,
    /// The database schema version after migrations.
    pub schema_version: u32,
    /// Why the database was quarantined and recreated, if it was.
    pub database_recovered: Option<String>,
    /// What installer recovery did (rolled-back installs, cleaned staging,
    /// an interrupted apply, ...).
    pub recovery: RecoveryReport,
    /// An interrupted apply that was rolled back now, because every native
    /// preference it may have changed has its adapter.
    pub rolled_back_apply: Option<RollbackReport>,
    /// Installed packages after recovery.
    pub installed_packages: usize,
    /// The active theme recorded in the database.
    pub active: Option<ActiveTheme>,
}

/// What happened to the user `config.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum UserConfig {
    /// No user config file; the bundled defaults apply.
    Absent,
    /// The user config was merged over the defaults.
    Applied,
    /// The user config was refused; the bundled defaults apply instead.
    Rejected {
        /// The stable `GLINT_CONFIG_*` code, or `None` when the file could
        /// not be read.
        code: Option<ConfigErrorCode>,
        /// Human-readable detail.
        message: String,
    },
}

/// What [`DaemonService::resolve_config`] produced.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ConfigReport {
    /// The user config file's path.
    pub path: PathBuf,
    /// Whether it was applied.
    pub user_config: UserConfig,
    /// Merge diagnostics (ignored keys, weakened security settings).
    pub diagnostics: Vec<ConfigDiagnostic>,
    /// `shell.use_default_fallback`.
    pub use_default_fallback: bool,
    /// The settings in effect.
    pub settings: AppConfig,
}

/// What [`DaemonService::discover_capabilities`] or
/// [`refresh_capabilities`](DaemonService::refresh_capabilities) found.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct CapabilityReport {
    /// The adapter's name (`headless` for the built-in empty adapter).
    pub adapter: String,
    /// Snapshot generation after discovery.
    pub generation: u64,
    /// Capabilities the adapter advertises.
    pub advertised: usize,
    /// Of those, the ones usable now.
    pub usable: usize,
    /// What it advertises.
    pub capabilities: Vec<Capability>,
    /// The user's accessibility settings, as the adapter read them.
    pub accessibility: Accessibility,
    /// The discovery error, if discovery failed (nothing is usable then).
    pub adapter_error: Option<CapabilityError>,
}

/// Why the bundled default theme is presented instead of an installed one.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum FallbackReason {
    /// No profile is active (a fresh installation).
    NoActiveTheme,
    /// The active release is not in the package index.
    NotInstalled {
        /// Its digest.
        digest: String,
    },
    /// The active release's `glint.json` could not be read or is invalid.
    ManifestUnusable {
        /// Its digest.
        digest: String,
        /// What went wrong.
        detail: String,
    },
    /// The capability gate refused the active theme.
    Refused {
        /// Its digest.
        digest: String,
        /// The gate's refusal, listing every blocker.
        refusal: Box<ActivationRefusal>,
    },
    /// The active release was changed or damaged in the store: it no longer
    /// matches its content address.
    IntegrityFailed {
        /// Its digest.
        digest: String,
        /// What did not match.
        detail: String,
    },
    /// The active release could not be checked, because reading it from the
    /// store failed. It may be intact.
    Unreadable {
        /// Its digest.
        digest: String,
        /// What went wrong.
        detail: String,
    },
    /// The installed base theme is not the release `profile.lock` pins.
    LockDrift {
        /// How they differ.
        detail: String,
    },
    /// The host's engine is too old for a theme that is not Glint's own
    /// (RND-010).
    EngineTooOld {
        /// Its version, the oldest accepted one and how to update.
        detail: String,
    },
    /// The active profile could not be loaded.
    ProfileUnusable {
        /// What went wrong.
        detail: String,
    },
}

impl FallbackReason {
    /// A short stable name for logs and reports.
    pub const fn as_str(&self) -> &'static str {
        match self {
            FallbackReason::NoActiveTheme => "no-active-theme",
            FallbackReason::NotInstalled { .. } => "not-installed",
            FallbackReason::ManifestUnusable { .. } => "manifest-unusable",
            FallbackReason::Refused { .. } => "capability-refused",
            FallbackReason::IntegrityFailed { .. } => "integrity-failed",
            FallbackReason::Unreadable { .. } => "package-unreadable",
            FallbackReason::LockDrift { .. } => "lock-drift",
            FallbackReason::EngineTooOld { .. } => "engine-too-old",
            FallbackReason::ProfileUnusable { .. } => "profile-unusable",
        }
    }

    /// The class of this reason in the installer error taxonomy (INS-006).
    /// `None` when nothing is wrong or the reason itself is all there is.
    pub fn failure(&self) -> Option<InstallerFailure> {
        match self {
            FallbackReason::NoActiveTheme
            | FallbackReason::Unreadable { .. }
            | FallbackReason::EngineTooOld { .. }
            | FallbackReason::ProfileUnusable { .. } => None,
            FallbackReason::NotInstalled { .. } => Some(InstallerFailure::SourceNotFound),
            FallbackReason::ManifestUnusable { .. } => Some(InstallerFailure::InvalidManifest),
            FallbackReason::Refused { refusal, .. } => Some(refusal_failure(refusal)),
            FallbackReason::IntegrityFailed { .. } => Some(InstallerFailure::HashMismatch),
            FallbackReason::LockDrift { .. } => Some(InstallerFailure::DependencyConflict),
        }
    }
}

impl fmt::Display for FallbackReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FallbackReason::NoActiveTheme => f.write_str("no profile is active"),
            FallbackReason::NotInstalled { digest } => {
                write!(f, "active release {digest} is not installed")
            }
            FallbackReason::ManifestUnusable { digest, detail } => {
                write!(
                    f,
                    "active release {digest} has an unusable manifest: {detail}"
                )
            }
            FallbackReason::Refused { digest, refusal } => {
                write!(f, "active release {digest} was refused: {refusal}")
            }
            FallbackReason::Unreadable { digest, detail } => {
                write!(f, "active release {digest} could not be read: {detail}")
            }
            FallbackReason::IntegrityFailed { digest, detail } => {
                write!(f, "active release {digest} failed verification: {detail}")
            }
            FallbackReason::LockDrift { detail } => {
                write!(f, "the active theme is not the locked release: {detail}")
            }
            FallbackReason::EngineTooOld { detail } => f.write_str(detail),
            FallbackReason::ProfileUnusable { detail } => {
                write!(f, "the active profile cannot be loaded: {detail}")
            }
        }
    }
}

/// Where the selected theme comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ThemeOrigin {
    /// The active profile's installed release.
    Installed {
        /// The active profile.
        profile_id: String,
        /// The release's digest.
        digest: String,
        /// The profile revision.
        revision: u64,
        /// The extracted, read-only package tree in the store.
        root: PathBuf,
    },
    /// The bundled default theme (`official.default`), embedded in the
    /// binary.
    BundledDefault {
        /// Why it was chosen.
        reason: FallbackReason,
    },
}

/// A surface the theme declares that is not presented, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SkippedSurface {
    /// The surface ID.
    pub id: String,
    /// The capability it cannot be shown without.
    pub capability: CapabilityId,
    /// Why that capability is unusable.
    pub error: CapabilityError,
}

/// The theme the daemon selected and what the shell may present.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ThemeSelection {
    /// Where it comes from.
    pub origin: ThemeOrigin,
    /// Manifest `id`.
    pub theme_id: String,
    /// Manifest `version`.
    pub version: String,
    /// The capability gate's verdict (degraded controls).
    pub activation: ActivationReport,
    /// Surfaces whose required capability is usable, by surface ID. Each
    /// comes from the release its report in
    /// [`resolution`](Self::resolution) names.
    pub surfaces: Vec<SurfaceDefinition>,
    /// What the user allowed each of them beyond an ordinary window, by
    /// surface ID (SEC-003).
    pub grants: BTreeMap<String, SurfaceGrants>,
    /// The user's places for single monitors and workspaces, of those surfaces
    /// that have any (PRF-005).
    pub places: BTreeMap<String, SurfacePlaces>,
    /// The release behind each of them, by surface ID, for a host that shows
    /// its page.
    pub contents: BTreeMap<String, Arc<SurfaceContent>>,
    /// Resolved surfaces left out because their capability is unusable.
    pub skipped: Vec<SkippedSurface>,
    /// Per-surface diagnostics, lock drift and the offered migration.
    pub resolution: ProfileResolution,
}

impl ThemeSelection {
    /// Whether every surface comes from the bundled default theme.
    pub fn is_all_bundled(&self) -> bool {
        self.contents.values().all(|content| content.is_bundled())
    }

    /// True when the bundled default theme stands in for the active one.
    pub fn is_fallback(&self) -> bool {
        matches!(self.origin, ThemeOrigin::BundledDefault { .. })
    }
}

/// What [`DaemonService::shutdown`] flushed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct FlushReport {
    /// Whether state was open (and therefore flushed and closed).
    pub state_closed: bool,
    /// The active theme mirrored into the active-theme record.
    pub active: Option<ActiveTheme>,
}
