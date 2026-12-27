//! Typed lifecycle states, boot stages and events.

use std::fmt;

use glint_daemon::{CapabilityReport, ThemeSelection};
use glint_surfaces::DisplayTopology;

/// One step of the boot sequence, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum BootStage {
    /// Resolve Glint's configuration, data and cache roots.
    ResolvePaths,
    /// Take the per-user single-instance lock, before the database is
    /// opened (COR-002).
    AcquireInstance,
    /// Open the state database and installer and run startup recovery.
    OpenState,
    /// Merge the bundled defaults with the user config.
    ResolveConfig,
    /// Discover host capabilities.
    DiscoverCapabilities,
    /// Load the active theme or fall back to the bundled default.
    SelectTheme,
    /// Present the selected theme's surfaces.
    StartShell,
}

impl BootStage {
    /// Every stage, in boot order.
    pub const ALL: &'static [BootStage] = &[
        BootStage::ResolvePaths,
        BootStage::AcquireInstance,
        BootStage::OpenState,
        BootStage::ResolveConfig,
        BootStage::DiscoverCapabilities,
        BootStage::SelectTheme,
        BootStage::StartShell,
    ];

    /// A stable kebab-case name.
    pub const fn as_str(self) -> &'static str {
        match self {
            BootStage::ResolvePaths => "resolve-paths",
            BootStage::AcquireInstance => "acquire-instance",
            BootStage::OpenState => "open-state",
            BootStage::ResolveConfig => "resolve-config",
            BootStage::DiscoverCapabilities => "discover-capabilities",
            BootStage::SelectTheme => "select-theme",
            BootStage::StartShell => "start-shell",
        }
    }
}

impl fmt::Display for BootStage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Where the runtime is in its lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LifecycleState {
    /// Constructed; nothing started.
    Created,
    /// Booting; the stage in progress.
    Starting(BootStage),
    /// Booted; the daemon serves and the shell presents.
    Ready,
    /// Shutting down.
    Stopping,
    /// Shut down cleanly or after a reported failure; every resource is
    /// released.
    Stopped,
    /// Boot failed at a stage; whatever had started was released.
    Failed(BootStage),
}

impl LifecycleState {
    /// A stable name (`starting:open-state`, `ready`, `failed:select-theme`).
    pub fn name(&self) -> String {
        match self {
            LifecycleState::Created => "created".into(),
            LifecycleState::Starting(stage) => format!("starting:{stage}"),
            LifecycleState::Ready => "ready".into(),
            LifecycleState::Stopping => "stopping".into(),
            LifecycleState::Stopped => "stopped".into(),
            LifecycleState::Failed(stage) => format!("failed:{stage}"),
        }
    }
}

impl fmt::Display for LifecycleState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name())
    }
}

/// Why the runtime is shutting down.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ShutdownReason {
    /// The host asked (an API call, a `shutdown` command).
    Requested,
    /// The controlling channel closed (the parent went away).
    ControlChannelClosed,
    /// The OS is ending the session or stopping the process.
    SessionEnding,
    /// The runtime was dropped while running.
    Dropped,
}

impl ShutdownReason {
    /// A stable kebab-case name.
    pub const fn as_str(&self) -> &'static str {
        match self {
            ShutdownReason::Requested => "requested",
            ShutdownReason::ControlChannelClosed => "control-channel-closed",
            ShutdownReason::SessionEnding => "session-ending",
            ShutdownReason::Dropped => "dropped",
        }
    }
}

impl fmt::Display for ShutdownReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One step of the shutdown sequence, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ShutdownStage {
    /// Close surfaces and release work-area reservations.
    CloseShell,
    /// Flush state, close the database, release the installer lock.
    FlushState,
    /// Remove the owner record and release the instance lock.
    ReleaseInstance,
}

impl ShutdownStage {
    /// A stable kebab-case name.
    pub const fn as_str(self) -> &'static str {
        match self {
            ShutdownStage::CloseShell => "close-shell",
            ShutdownStage::FlushState => "flush-state",
            ShutdownStage::ReleaseInstance => "release-instance",
        }
    }
}

impl fmt::Display for ShutdownStage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Something the runtime did, delivered to the observer and kept in
/// [`Runtime::events`](crate::Runtime::events).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum LifecycleEvent {
    /// The lifecycle state changed.
    StateChanged {
        /// The previous state.
        from: LifecycleState,
        /// The new state.
        to: LifecycleState,
    },
    /// A boot stage finished.
    StageCompleted {
        /// The stage.
        stage: BootStage,
        /// A one-line summary (not stable).
        summary: String,
    },
    /// Boot continued, but something is degraded and must be shown to the
    /// user (a recovered database, a rejected config, a fallback theme, a
    /// skipped surface, ...).
    Warning {
        /// The stage that found it.
        stage: BootStage,
        /// A stable code (`GLINT_CORE_WARN_*`).
        code: &'static str,
        /// Detail (not stable).
        message: String,
    },
    /// The renderer of a presented surface died (RND-004). Clients see it as
    /// a [`warnings::RENDERER_CRASHED`] about that surface.
    RendererCrashed {
        /// The surface.
        surface: String,
        /// How often it crashed and what follows (not stable).
        message: String,
        /// The theme that is presented now, when safe mode took over.
        theme: Option<Box<ThemeSelection>>,
    },
    /// Shutdown began.
    ShutdownStarted {
        /// Why.
        reason: ShutdownReason,
    },
    /// A shutdown stage finished (successfully or not).
    ShutdownStepCompleted {
        /// The stage.
        stage: ShutdownStage,
        /// A one-line summary (not stable).
        summary: String,
    },
    /// A theme operation an IPC client asked for finished (CLI-006).
    OperationCompleted {
        /// The operation (`theme-use`, `safe-mode`, ...).
        operation: &'static str,
        /// A one-line summary (not stable).
        summary: String,
    },
    /// The recovery shortcut turned safe mode on (WIN-013). No client asked for
    /// it, so this tells them what is presented now.
    Recovered {
        /// The default theme.
        theme: Box<ThemeSelection>,
    },
    /// The host's capabilities changed while the core was serving (CAP-007).
    CapabilitiesChanged {
        /// What the adapter reports now.
        report: Box<CapabilityReport>,
        /// The newly selected theme, when the change altered the selection.
        theme: Option<Box<ThemeSelection>>,
    },
    /// `display.topology.changed` (WIN-008): a display was connected, removed,
    /// turned, or got another size or scale. The host has moved its surfaces.
    DisplaysChanged {
        /// The displays now.
        topology: Box<DisplayTopology>,
    },
}

/// The operation that ends [`warnings::SURFACES_DISABLED`].
pub(crate) const SURFACES_ENABLE: &str = "surfaces-enable";

impl LifecycleEvent {
    /// Whether the user's emergency switch just closed all surfaces
    /// (`Some(false)`) or let them open again (`Some(true)`). What else Glint
    /// does on the desktop follows it. Safe mode alone is neither: it leaves
    /// them closed.
    pub fn surfaces_switched(&self) -> Option<bool> {
        match self {
            LifecycleEvent::Warning { code, .. } if *code == warnings::SURFACES_DISABLED => {
                Some(false)
            }
            LifecycleEvent::OperationCompleted { operation, .. }
                if *operation == SURFACES_ENABLE =>
            {
                Some(true)
            }
            _ => None,
        }
    }
}

impl fmt::Display for LifecycleEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LifecycleEvent::StateChanged { from, to } => write!(f, "state {from} -> {to}"),
            LifecycleEvent::StageCompleted { stage, summary } => {
                write!(f, "stage {stage}: {summary}")
            }
            LifecycleEvent::Warning {
                stage,
                code,
                message,
            } => write!(f, "warning {stage} {code}: {message}"),
            LifecycleEvent::RendererCrashed { message, .. } => write!(
                f,
                "warning {} {}: {message}",
                BootStage::StartShell,
                warnings::RENDERER_CRASHED
            ),
            LifecycleEvent::ShutdownStarted { reason } => write!(f, "shutdown {reason}"),
            LifecycleEvent::ShutdownStepCompleted { stage, summary } => {
                write!(f, "shutdown-step {stage}: {summary}")
            }
            LifecycleEvent::OperationCompleted { operation, summary } => {
                write!(f, "operation {operation}: {summary}")
            }
            LifecycleEvent::Recovered { theme } => {
                write!(f, "recovered; presenting {}", theme.theme_id)
            }
            LifecycleEvent::CapabilitiesChanged { report, theme } => {
                write!(
                    f,
                    "capabilities adapter {}: {} advertised, {} usable",
                    report.adapter, report.advertised, report.usable
                )?;
                match theme {
                    Some(theme) => write!(f, "; presenting {}", theme.theme_id),
                    None => Ok(()),
                }
            }
            LifecycleEvent::DisplaysChanged { topology } => {
                write!(
                    f,
                    "display.topology.changed {} display(s)",
                    topology.displays.len()
                )?;
                for display in &topology.displays {
                    let (width, height) = display.native_size;
                    write!(
                        f,
                        "; {}{} {width}x{height} at {} %, {:?}, work area {}x{}",
                        display.id,
                        if topology.primary.as_ref() == Some(&display.id) {
                            " (primary)"
                        } else {
                            ""
                        },
                        (display.scale * 100.0).round(),
                        display.rotation,
                        display.work_area.width,
                        display.work_area.height
                    )?;
                }
                Ok(())
            }
        }
    }
}

/// Stable warning codes carried by [`LifecycleEvent::Warning`].
pub mod warnings {
    /// The state database was corrupt and was quarantined and recreated.
    pub const DATABASE_RECOVERED: &str = "GLINT_CORE_WARN_DATABASE_RECOVERED";
    /// Startup recovery rolled back or cleaned up interrupted work.
    pub const RECOVERY_PERFORMED: &str = "GLINT_CORE_WARN_RECOVERY_PERFORMED";
    /// An interrupted apply is journalled and its native adapters are not
    /// here to roll it back; the previous theme stays active. The user can
    /// accept the recovery with `glint recover`.
    pub const PENDING_APPLY: &str = "GLINT_CORE_WARN_PENDING_APPLY";
    /// An interrupted apply was rolled back at startup, but some native
    /// preferences could not be restored. The message names them.
    pub const ROLLBACK_INCOMPLETE: &str = "GLINT_CORE_WARN_ROLLBACK_INCOMPLETE";
    /// The user config was refused; bundled defaults apply.
    pub const CONFIG_REJECTED: &str = "GLINT_CORE_WARN_CONFIG_REJECTED";
    /// A config merge diagnostic (ignored key, weakened security setting).
    pub const CONFIG_DIAGNOSTIC: &str = "GLINT_CORE_WARN_CONFIG_DIAGNOSTIC";
    /// Capability discovery failed; nothing is usable.
    pub const CAPABILITIES_UNAVAILABLE: &str = "GLINT_CORE_WARN_CAPABILITIES_UNAVAILABLE";
    /// The bundled default theme is presented instead of the active one.
    pub const THEME_FALLBACK: &str = "GLINT_CORE_WARN_THEME_FALLBACK";
    /// A declared surface is hidden because its capability is unusable.
    pub const SURFACE_SKIPPED: &str = "GLINT_CORE_WARN_SURFACE_SKIPPED";
    /// A profile file was not used, or profile, lock and installed releases
    /// disagree (COR-011). The message starts with the finding's own code.
    pub const PROFILE_FINDING: &str = "GLINT_CORE_WARN_PROFILE_FINDING";
    /// Part of the profile could not be honoured, for example a surface
    /// that fell back. The message starts with the `GLINT_RESOLVE_*` code.
    pub const PROFILE_RESOLUTION: &str = "GLINT_CORE_WARN_PROFILE_RESOLUTION";
    /// The installed releases differ from the locked ones. Activating the
    /// profile again would lock them; until then the lock stays.
    pub const LOCK_MIGRATION_OFFERED: &str = "GLINT_CORE_WARN_LOCK_MIGRATION_OFFERED";
    /// An activation the user asked for locked another release of the same
    /// theme version than before.
    pub const LOCK_REPINNED: &str = "GLINT_CORE_WARN_LOCK_REPINNED";
    /// An activation is committed, but a file that mirrors it could not be
    /// written, or a `profile.json` the user had changed was kept aside.
    pub const ACTIVATION_FILES: &str = "GLINT_CORE_WARN_ACTIVATION_FILES";
    /// Partial mode applied a profile although the host lacks something a
    /// theme requires.
    pub const APPLIED_PARTIALLY: &str = "GLINT_CORE_WARN_APPLIED_PARTIALLY";
    /// After a theme operation (CLI-006) the theme could not be selected
    /// again; the previously selected theme stays presented.
    pub const RESELECT_FAILED: &str = "GLINT_CORE_WARN_RESELECT_FAILED";
    /// The user switched all surfaces off with the emergency shortcut.
    pub const SURFACES_DISABLED: &str = "GLINT_CORE_WARN_SURFACES_DISABLED";
    /// The recovery shortcut could not turn safe mode on (WIN-013).
    pub const RECOVERY_FAILED: &str = "GLINT_CORE_WARN_RECOVERY_FAILED";
    /// The surface backend failed to open a surface.
    pub const SURFACE_FAILED: &str = "GLINT_CORE_WARN_SURFACE_FAILED";
    /// The renderer of a surface died (RND-004); the message says what the core
    /// does about it.
    pub const RENDERER_CRASHED: &str = "GLINT_CORE_WARN_RENDERER_CRASHED";
}
