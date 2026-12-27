//! Glint's core runtime (COR-001): lifecycle, boot orchestration and
//! shutdown of the daemon and shell services in one process.
//!
//! The MVP runs as a single process (ADR 0001) but keeps the daemon
//! (`glint-daemon`: state authority) and the shell (`glint-shell`: surface
//! presentation) in separate crates with typed service contracts,
//! [`DaemonService`] and [`ShellService`]. [`Runtime`] composes them; neither
//! crate depends on the other or on this one. When the process split lands
//! (COR-007) the runtime talks to IPC clients implementing the same traits:
//! the transport changes, the semantics do not.
//!
//! # Boot sequence
//!
//! [`Runtime::start`] walks the [`BootStage`]s in order, emitting typed
//! [`LifecycleEvent`]s:
//!
//! 1. `resolve-paths`: [`GlintPaths`] from `GLINT_HOME` or the OS, Glint's
//!    directories created.
//! 2. `acquire-instance`: the per-user single-instance lock under the data
//!    root ([`InstanceLock`]). A second instance stops here with
//!    [`ErrorCode::AlreadyRunning`] naming the running one, before it would
//!    open the database.
//! 3. `open-state`: the daemon opens the state database and the installer
//!    and runs startup recovery.
//! 4. `resolve-config`: bundled defaults merged with the user config.
//! 5. `discover-capabilities`: through the daemon's capability adapter
//!    (an adapter that advertises nothing when headless).
//! 6. `select-theme`: the active profile through its lock: every release
//!    it names is verified against its content address, passes the
//!    capability gate and is resolved per surface, or the bundled default
//!    theme takes over with a reason.
//! 7. `start-shell`: the shell presents the selected surfaces.
//!
//! Once ready, the host can serve the runtime's state over local IPC
//! ([`CoreIpc`], COR-003): typed reads answered from a published snapshot,
//! subscriptions with ordered deltas, and a `shutdown` request that fires
//! the same [`ShutdownSignal`] as the control channel. With
//! [`CoreIpc::serve_with_operations`] and [`Runtime::run_serving`] it also
//! performs the typed theme operations clients send (CLI-006) on the
//! runtime's thread, through the daemon: the single writer.
//!
//! Activations, whether a client's `theme-use` or
//! [`Runtime::apply_profile`], are one transaction (COR-006): plan and check
//! hard capabilities, ask for approval of native changes, open the new
//! surfaces beside the current ones, change native preferences, commit. A
//! failed step restores the preferences and keeps the current surfaces.
//!
//! Degraded outcomes (recovered database, rejected config, fallback theme,
//! skipped surface) are reported as [`LifecycleEvent::Warning`]s with stable
//! `GLINT_CORE_WARN_*` codes; a failed stage releases whatever had started
//! and returns a [`CoreError`] naming the stage. The runtime never modifies
//! the OS shell itself; only a native [`SurfaceBackend`] could, and the
//! headless one does not.
//!
//! # Example
//!
//! ```no_run
//! use glint_core::{RuntimeOptions, ShutdownReason, headless_runtime};
//!
//! let mut runtime = headless_runtime(RuntimeOptions::resolve());
//! let ready = runtime.start()?;
//! println!("presenting {} {}", ready.theme.theme_id, ready.theme.version);
//! let report = runtime.shutdown(ShutdownReason::Requested)?;
//! assert!(report.is_clean());
//! # Ok::<(), glint_core::CoreError>(())
//! ```
//!
//! [`SurfaceBackend`]: glint_shell::SurfaceBackend

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod error;
mod handoff;
mod instance;
mod ipc;
mod lifecycle;
mod operations;
mod pages;
mod runtime;
mod signal;

use std::sync::Arc;

use glint_installer::NativeAdapter;

pub use error::{CoreError, ErrorCode};
pub use glint_daemon::{
    ActivationTarget, ApplyRequest, ApplyTarget, Daemon, DaemonService, DesiredState,
    ThemeOperation, ThemeOutcome, UserConfig,
};
pub use glint_ipc::{IpcError, ServerHandle as IpcServer, StatusReply as IpcStatus};
pub use glint_platform::{PlatformAdapter, PlatformRegistry, PlatformSession};
pub use glint_schema::Startup;
pub use glint_shell::{
    DesktopContext, FullscreenApp, HeadlessBackend, Shell, ShellService, SurfaceBackend,
};
pub use glint_storage::{GlintPaths, PathSource};
pub use handoff::{
    HANDOFF_WAIT, HandoffError, IntentError, LaunchIntent, MANAGER_LINK, ManagerProgram, describe,
    hand_over, stop_running_core,
};
pub use instance::{InstanceError, InstanceLock, InstanceOwner, InstanceProbe, probe_instance};
pub use ipc::{
    CoreIpc, offline_activation, offline_import_notices, offline_operation, offline_recovery,
    probe_ipc,
};
pub use lifecycle::{
    BootStage, LifecycleEvent, LifecycleState, ShutdownReason, ShutdownStage, warnings,
};
pub use operations::{
    OperationError, OperationInbox, OperationReport, OperationSender, operation_channel,
};
pub use runtime::{CAPABILITY_REFRESH, ReadyReport, Runtime, RuntimeOptions, ShutdownReport};
pub use signal::{CrashReports, PanicSwitch, SHUTDOWN_LIMIT, ShutdownSignal, StopRequests};

/// The real daemon over the capability adapter that the app selected for the
/// session (CAP-007), and the shell over the headless surface backend, which
/// opens no window.
pub fn platform_runtime(
    adapter: Arc<dyn PlatformAdapter>,
    options: RuntimeOptions,
) -> Runtime<Daemon, Shell<HeadlessBackend>> {
    native_runtime(adapter, Vec::new(), HeadlessBackend::new(), options)
}

/// Like [`platform_runtime`], and with the `preferences` of the desktop that an
/// apply may change once the user approved it. What an interrupted apply had
/// changed is put back at the start. `backend` shows the surfaces.
pub fn native_runtime<B: SurfaceBackend>(
    adapter: Arc<dyn PlatformAdapter>,
    preferences: Vec<Box<dyn NativeAdapter>>,
    backend: B,
    options: RuntimeOptions,
) -> Runtime<Daemon, Shell<B>> {
    Runtime::new(
        preferences
            .into_iter()
            .fold(Daemon::new(adapter), Daemon::with_native_adapter),
        Shell::new(backend),
        options,
    )
}

/// Like [`platform_runtime`], over an adapter that advertises nothing (tests).
pub fn headless_runtime(options: RuntimeOptions) -> Runtime<Daemon, Shell<HeadlessBackend>> {
    Runtime::new(
        Daemon::headless(),
        Shell::new(HeadlessBackend::new()),
        options,
    )
}
