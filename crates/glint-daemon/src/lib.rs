//! Glint's per-user state authority (COR-001).
//!
//! In the single-process MVP (ADR 0001, `docs/adr/`) the daemon is a library hosted by
//! the core process, next to `glint-shell` and composed by `glint-core`.
//! It owns everything that writes profile and package state: the state
//! database and the package store (through `glint-installer`), the merged
//! application config and capability discovery. The shell never sees a
//! storage handle; it receives a [`ThemeSelection`], which is plain data.
//!
//! [`DaemonService`] is the typed contract the core drives, one call per
//! boot stage:
//!
//! 1. [`open_state`](DaemonService::open_state): open the database
//!    (migrating or recovering it), take the installer lock and run startup
//!    recovery.
//! 2. [`resolve_config`](DaemonService::resolve_config): bundled defaults
//!    plus the user `config.toml`; a rejected user config is reported and
//!    the defaults are used.
//! 3. [`discover_capabilities`](DaemonService::discover_capabilities):
//!    through a `glint_platform::CapabilityAdapter`, which the app selects
//!    for the session (CAP-007); [`refresh_capabilities`](DaemonService::refresh_capabilities)
//!    asks it again while serving.
//! 4. [`select_theme`](DaemonService::select_theme): the active profile
//!    through its lock, integrity checks, the capability gate and the
//!    composition resolver (`glint-profiles`), or the bundled default theme
//!    with a typed [`FallbackReason`]. [`ThemeSelection::resolution`]
//!    explains every surface and any lock drift.
//!
//! [`shutdown`](DaemonService::shutdown) mirrors the active-theme record,
//! closes the database and releases the installer lock.
//!
//! Once serving, [`theme_operation`](DaemonService::theme_operation) runs
//! the typed theme operations clients send over IPC (CLI-006: list,
//! import, use, remove, export, safe mode, recovery) on the daemon's own installer,
//! so the CLI and the manager never open the store while the core runs.
//!
//! [`plan_apply`](DaemonService::plan_apply) and
//! [`apply`](DaemonService::apply) (COR-006) change what is presented as one
//! transaction with the shell: plan, approval of native changes, staged
//! surfaces, native changes, commit; or a rollback.
//!
//! An interrupted apply found at startup is rolled back when the native
//! adapters that made its changes are present
//! ([`Daemon::with_native_adapter`]); otherwise it is reported in
//! [`StateReport::recovery`] and stays journalled with its snapshots until
//! the user accepts the recovery offered ([`ThemeOperation::RecoverApply`],
//! or offline [`recover_apply`]).

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod apply;
mod contents;
mod daemon;
mod error;
mod operations;
mod profiles;
mod resolution;
mod service;
mod update;

pub use apply::{ApplyRequest, ApplyTarget, DesiredState, NativePreference, TASKBAR_SETTING};
pub use daemon::{BUNDLED_DEFAULT_MANIFEST, Daemon, HEADLESS_ADAPTER};
pub use error::{DaemonError, ErrorCode};
/// Where a downloaded package came from ([`ThemeOperation::Import`]).
pub use glint_sources::RemoteOrigin;
pub use operations::{
    ActivationTarget, BUNDLED_DEFAULT_THEME, ReviewTarget, ThemeOperation, ThemeOutcome,
    ThemeReview, recover_apply,
};
pub use profiles::{ProfileView, offline_operation};
pub use resolution::{LockChange, LockMigration, ProfileResolution, ProfileWarning};
pub use service::{
    CapabilityReport, ConfigReport, DaemonService, DaemonStatus, FallbackReason, FlushReport,
    SkippedSurface, StateReport, ThemeOrigin, ThemeSelection, UserConfig,
};
pub use update::{ProfileUpdate, UpdateApproval, UpdateRequest, UpdateReview, UpdateTo};
