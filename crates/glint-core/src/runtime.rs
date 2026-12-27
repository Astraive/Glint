//! [`Runtime`]: boots the daemon and shell services in one process, keeps
//! the lifecycle state and shuts both down cleanly.

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glint_daemon::{
    ApplyRequest, ApplyTarget, CapabilityReport, ConfigReport, DaemonService, DesiredState,
    FlushReport, LockChange, StateReport, ThemeOperation, ThemeOrigin, ThemeOutcome,
    ThemeSelection, UpdateRequest, UserConfig,
};
use glint_installer::{SAFE_MODE_PROFILE, StoredProfile, SurfaceHost};
use glint_profiles::{ResolveCode, Severity};
use glint_renderer::{RecoveryAction, RendererSupervisor};
use glint_shell::{
    CloseReport, DesktopContext, FullscreenPolicy, PresentReport, PresentRequest, ShellError,
    ShellService, ShellStatus, SurfaceEvent, SurfaceFailure,
};
use glint_storage::{GlintPaths, Storage};
use glint_system::native::SystemBackend;

use crate::error::CoreError;
use crate::instance::InstanceLock;
use crate::lifecycle::{
    BootStage, LifecycleEvent, LifecycleState, SURFACES_ENABLE, ShutdownReason, ShutdownStage,
    warnings,
};
use crate::operations::{OperationError, OperationInbox, OperationReport};
use crate::pages::{PageNote, Pages};
use crate::signal::{CrashReports, PanicSwitch, ShutdownSignal};

/// How often [`Runtime::run_serving`] checks the shutdown signal while no
/// operation is queued.
const SERVE_POLL: Duration = Duration::from_millis(25);

/// How often a serving core asks the capability adapter again (CAP-007). The
/// adapters have no change events yet, so this bounds how long a lost device
/// or permission can still look usable.
pub const CAPABILITY_REFRESH: Duration = Duration::from_secs(15);

/// How the runtime finds its paths.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct RuntimeOptions {
    /// Explicit paths; `None` resolves them from `GLINT_HOME` or the OS
    /// ([`GlintPaths::resolve`]).
    pub paths: Option<GlintPaths>,
    /// Time between two capability refreshes ([`CAPABILITY_REFRESH`]).
    pub capability_refresh: Duration,
}

impl Default for RuntimeOptions {
    fn default() -> Self {
        Self::resolve()
    }
}

impl RuntimeOptions {
    /// Resolve paths from `GLINT_HOME` or the OS.
    pub fn resolve() -> Self {
        Self {
            paths: None,
            capability_refresh: CAPABILITY_REFRESH,
        }
    }

    /// Use these paths (tests, portable runs).
    pub fn with_paths(paths: GlintPaths) -> Self {
        Self {
            paths: Some(paths),
            ..Self::resolve()
        }
    }
}

/// Everything boot found, kept while the runtime is ready.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReadyReport {
    /// The resolved paths.
    pub paths: GlintPaths,
    /// What opening state and startup recovery found.
    pub state: StateReport,
    /// The effective config.
    pub config: ConfigReport,
    /// What capability discovery found.
    pub capabilities: CapabilityReport,
    /// The selected theme.
    pub theme: ThemeSelection,
    /// What the shell presented.
    pub shell: PresentReport,
}

/// What shutdown released.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ShutdownReport {
    /// Why it shut down.
    pub reason: ShutdownReason,
    /// Surfaces closed and reservations released.
    pub shell: CloseReport,
    /// State flushed and closed.
    pub flush: FlushReport,
    /// Whether the single-instance lock was released.
    pub instance_released: bool,
    /// Steps that failed. Every later step still ran.
    pub errors: Vec<CoreError>,
}

impl ShutdownReport {
    /// True when every step succeeded.
    pub fn is_clean(&self) -> bool {
        self.errors.is_empty()
    }
}

type Observer = Box<dyn FnMut(&LifecycleEvent) + Send>;

fn present_request(selection: &ThemeSelection) -> PresentRequest {
    PresentRequest::new(
        selection.theme_id.clone(),
        selection.version.clone(),
        selection.surfaces.clone(),
    )
    .with_grants(selection.grants.clone())
    .with_places(selection.places.clone())
    .with_contents(selection.contents.clone())
}

/// `id@version sha256:... -> sha256:...` per changed pin.
fn describe_changes(changes: &[LockChange]) -> String {
    let digest = |release: &Option<glint_schema::PackageRelease>| {
        release.as_ref().map_or_else(
            || "not locked".to_owned(),
            |release| format!("{} {}", release.version, release.digest),
        )
    };
    let lines: Vec<String> = changes
        .iter()
        .map(|change| {
            format!(
                "{} locked as {}, installed as {}",
                change.key.id(),
                digest(&change.pinned),
                match &change.installed {
                    Some(_) => digest(&change.installed),
                    None => "no longer used".to_owned(),
                }
            )
        })
        .collect();
    lines.join("; ")
}

/// The shell as the surface host of one apply transaction (COR-006).
struct StagingHost<'a, S> {
    shell: &'a mut S,
    request: Option<PresentRequest>,
    partial: bool,
    staged: Option<PresentReport>,
    promoted: Option<PresentReport>,
    failures: Vec<SurfaceFailure>,
}

impl<'a, S: ShellService> StagingHost<'a, S> {
    fn new(shell: &'a mut S, desired: &DesiredState) -> Self {
        Self {
            shell,
            request: Some(present_request(&desired.selection)),
            partial: desired.partial,
            staged: None,
            promoted: None,
            failures: Vec::new(),
        }
    }

    /// What was promoted and what failed to close or show again. A stage
    /// the transaction neither promoted nor discarded (it stopped on a
    /// database error) was not committed, so it is discarded.
    fn finish(mut self) -> (Option<PresentReport>, Vec<SurfaceFailure>) {
        if self.staged.is_some() {
            self.discard();
        }
        (self.promoted, self.failures)
    }
}

impl<S: ShellService> SurfaceHost for StagingHost<'_, S> {
    fn stage(&mut self, _profile_id: &str, _digest: &str) -> Result<(), String> {
        let request = self
            .request
            .take()
            .ok_or_else(|| "the plan's surfaces were staged already".to_owned())?;
        let report = self
            .shell
            .stage(request, self.partial)
            .map_err(|error| error.to_string())?;
        self.staged = Some(report);
        Ok(())
    }

    fn promote(&mut self) {
        self.failures.extend(self.shell.promote().failed);
        self.promoted = self.staged.take();
    }

    fn discard(&mut self) {
        self.failures.extend(self.shell.discard());
        self.staged = None;
    }
}

/// The single-process core runtime (ADR 0001): the daemon and shell
/// services, composed through their traits.
///
/// [`start`](Self::start) runs the boot sequence; [`shutdown`](Self::shutdown)
/// closes the shell, flushes state and releases every lock. Dropping a
/// running runtime shuts it down with [`ShutdownReason::Dropped`].
pub struct Runtime<D: DaemonService, S: ShellService> {
    daemon: D,
    shell: S,
    options: RuntimeOptions,
    state: LifecycleState,
    events: Vec<LifecycleEvent>,
    observer: Option<Observer>,
    ready: Option<ReadyReport>,
    instance: Option<InstanceLock>,
    panic: PanicSwitch,
    crashes: CrashReports,
    supervisor: RendererSupervisor,
    /// Surfaces to open again, and when.
    restarts: Vec<(String, Instant)>,
    /// What the pages of themes read and change of the system.
    system: Option<Arc<dyn SystemBackend>>,
    pages: Option<Pages>,
    /// `shell.safe_mode_after_crashes`.
    crash_limit: u32,
}

impl<D: DaemonService, S: ShellService> fmt::Debug for Runtime<D, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Runtime")
            .field("state", &self.state)
            .field("events", &self.events.len())
            .finish_non_exhaustive()
    }
}

impl<D: DaemonService, S: ShellService> Runtime<D, S> {
    /// A runtime over `daemon` and `shell`; nothing starts until
    /// [`start`](Self::start).
    pub fn new(daemon: D, shell: S, options: RuntimeOptions) -> Self {
        Self {
            daemon,
            shell,
            options,
            state: LifecycleState::Created,
            events: Vec::new(),
            observer: None,
            ready: None,
            instance: None,
            panic: PanicSwitch::new(),
            crashes: CrashReports::default(),
            // `stage_config` puts the user's number here.
            supervisor: RendererSupervisor::new(1),
            restarts: Vec::new(),
            system: None,
            pages: None,
            crash_limit: 1,
        }
    }

    /// Where a surface host that draws by itself reports dead renderers (RND-004).
    /// [`run_serving`](Self::run_serving) follows it. A host with pages reports
    /// [`SurfaceEvent::RendererGone`] for one window instead.
    pub fn crash_reports(&self) -> CrashReports {
        self.crashes.clone()
    }

    /// Show the pages of themes, and let them reach `system` as far as the user
    /// allowed it (WIN-004). Without it no window gets a document.
    #[must_use]
    pub fn with_system(mut self, system: Arc<dyn SystemBackend>) -> Self {
        self.system = Some(system);
        self
    }

    /// The user's emergency switch (SRF-005), for the host's shortcut.
    /// [`run_serving`](Self::run_serving) follows it.
    pub fn panic_switch(&self) -> PanicSwitch {
        self.panic.clone()
    }

    /// Call `observer` with every lifecycle event as it happens.
    #[must_use]
    pub fn with_observer(mut self, observer: impl FnMut(&LifecycleEvent) + Send + 'static) -> Self {
        self.observer = Some(Box::new(observer));
        self
    }

    /// The lifecycle state.
    pub fn state(&self) -> LifecycleState {
        self.state
    }

    /// Every event so far, in order.
    pub fn events(&self) -> &[LifecycleEvent] {
        &self.events
    }

    /// What boot found, while ready.
    pub fn ready_report(&self) -> Option<&ReadyReport> {
        self.ready.as_ref()
    }

    /// The daemon service.
    pub fn daemon(&self) -> &D {
        &self.daemon
    }

    /// The shell service.
    pub fn shell(&self) -> &S {
        &self.shell
    }

    fn emit(&mut self, event: LifecycleEvent) {
        if let Some(observer) = self.observer.as_mut() {
            observer(&event);
        }
        self.events.push(event);
    }

    fn transition(&mut self, to: LifecycleState) {
        let from = self.state;
        self.state = to;
        self.emit(LifecycleEvent::StateChanged { from, to });
    }

    fn warn(&mut self, stage: BootStage, code: &'static str, message: impl Into<String>) {
        self.emit(LifecycleEvent::Warning {
            stage,
            code,
            message: message.into(),
        });
    }

    fn completed(&mut self, stage: BootStage, summary: impl Into<String>) {
        self.emit(LifecycleEvent::StageCompleted {
            stage,
            summary: summary.into(),
        });
    }

    /// Run the boot sequence: resolve paths, open state (with recovery),
    /// resolve config, discover capabilities, select the theme, present it.
    ///
    /// On failure everything that had started is released, the state
    /// becomes [`LifecycleState::Failed`] and the error names the stage. The
    /// native desktop is never modified by a failed boot.
    ///
    /// # Errors
    ///
    /// A [`CoreError`]; [`ErrorCode::InvalidState`](crate::ErrorCode::InvalidState)
    /// unless the runtime is [`LifecycleState::Created`].
    pub fn start(&mut self) -> Result<&ReadyReport, CoreError> {
        if self.state != LifecycleState::Created {
            return Err(CoreError::invalid_state(format!(
                "start called while {}",
                self.state
            )));
        }
        match self.boot() {
            Ok(report) => {
                self.ready = Some(report);
                self.transition(LifecycleState::Ready);
                Ok(self.ready.as_ref().expect("just set"))
            }
            Err(error) => {
                // Release whatever had started; their own errors are
                // secondary to the boot failure being reported.
                let _ = self.shell.close_all();
                let _ = self.daemon.shutdown();
                if let Some(lock) = self.instance.take() {
                    let _ = lock.release();
                }
                let stage = error.stage().unwrap_or(BootStage::ResolvePaths);
                self.transition(LifecycleState::Failed(stage));
                Err(error)
            }
        }
    }

    fn boot(&mut self) -> Result<ReadyReport, CoreError> {
        let paths = self.stage_paths()?;
        self.stage_instance(&paths)?;
        let state = self.stage_state(&paths)?;
        let config = self.stage_config()?;
        let capabilities = self.stage_capabilities()?;
        let theme = self.stage_theme()?;
        let shell = self.stage_shell(&theme)?;
        Ok(ReadyReport {
            paths,
            state,
            config,
            capabilities,
            theme,
            shell,
        })
    }

    fn stage_paths(&mut self) -> Result<GlintPaths, CoreError> {
        let stage = BootStage::ResolvePaths;
        self.transition(LifecycleState::Starting(stage));
        let paths = match self.options.paths.clone() {
            Some(paths) => paths,
            None => GlintPaths::resolve().map_err(|error| CoreError::paths(&error))?,
        };
        paths
            .ensure_dirs()
            .map_err(|error| CoreError::paths(&error))?;
        self.completed(stage, format!("data {}", paths.data_dir().display()));
        Ok(paths)
    }

    fn stage_instance(&mut self, paths: &GlintPaths) -> Result<(), CoreError> {
        let stage = BootStage::AcquireInstance;
        self.transition(LifecycleState::Starting(stage));
        let lock = InstanceLock::acquire(paths)
            .map_err(|error| CoreError::instance(Some(stage), &error))?;
        self.completed(stage, format!("pid {}", lock.owner().pid));
        self.instance = Some(lock);
        Ok(())
    }

    fn stage_state(&mut self, paths: &GlintPaths) -> Result<StateReport, CoreError> {
        let stage = BootStage::OpenState;
        self.transition(LifecycleState::Starting(stage));
        let report = self
            .daemon
            .open_state(paths)
            .map_err(|error| CoreError::daemon(Some(stage), &error))?;
        if let Some(reason) = &report.database_recovered {
            self.warn(
                stage,
                warnings::DATABASE_RECOVERED,
                format!("{reason}; themes you had pinned are not pinned any more"),
            );
        }
        let mut recovered = report.recovery.clone();
        let pending = recovered.pending_apply.take();
        recovered.database_recovered = false;
        if !recovered.is_clean() {
            self.warn(
                stage,
                warnings::RECOVERY_PERFORMED,
                format!(
                    "rolled back {} install(s), restored {} removal(s), re-indexed {}, cleaned {} staging and {} trash entr(ies){}",
                    recovered.rolled_back_installs.len(),
                    recovered.restored_removals.len(),
                    recovered.reindexed.len(),
                    recovered.cleaned_staging,
                    recovered.cleaned_trash,
                    if recovered.kept_profile_files.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "; kept the profile.json you changed as {}",
                            recovered.kept_profile_files.join(", ")
                        )
                    },
                ),
            );
        }
        if let Some(rollback) = &report.rolled_back_apply {
            self.warn(
                stage,
                if rollback.is_complete() {
                    warnings::RECOVERY_PERFORMED
                } else {
                    warnings::ROLLBACK_INCOMPLETE
                },
                format!("rolled back an interrupted change: {}", rollback.summary()),
            );
        }
        if let Some(pending) = pending {
            let touched: Vec<String> = pending
                .touched()
                .map(|native| native.setting.to_string())
                .collect();
            self.warn(
                stage,
                warnings::PENDING_APPLY,
                format!(
                    "a change to profile {} was interrupted; the previous theme is still active, but {} may have been changed. Run `glint recover` to roll it back",
                    pending.target_profile_id,
                    touched.join(", ")
                ),
            );
        }
        self.completed(
            stage,
            format!(
                "schema {}, {} package(s) installed",
                report.schema_version, report.installed_packages
            ),
        );
        Ok(report)
    }

    fn stage_config(&mut self) -> Result<ConfigReport, CoreError> {
        let stage = BootStage::ResolveConfig;
        self.transition(LifecycleState::Starting(stage));
        let report = self
            .daemon
            .resolve_config()
            .map_err(|error| CoreError::daemon(Some(stage), &error))?;
        if let UserConfig::Rejected { message, .. } = &report.user_config {
            self.warn(stage, warnings::CONFIG_REJECTED, message.clone());
        }
        for diagnostic in &report.diagnostics {
            self.warn(
                stage,
                warnings::CONFIG_DIAGNOSTIC,
                format!("{} at {}", diagnostic.code.as_str(), diagnostic.pointer),
            );
        }
        let shell = &report.settings.shell;
        self.crash_limit = shell.safe_mode_after_crashes;
        // Nothing is open yet, so nothing can fail to hide.
        self.shell.set_fullscreen_policy(FullscreenPolicy {
            hide: shell.hide_on_fullscreen,
            keep_over_apps: shell.fullscreen_keep_over_apps.iter().cloned().collect(),
            keep_on_workspaces: shell
                .fullscreen_keep_on_workspaces
                .iter()
                .cloned()
                .collect(),
        });
        self.supervisor = RendererSupervisor::new(shell.safe_mode_after_crashes);
        let summary = match report.user_config {
            UserConfig::Absent => "bundled defaults",
            UserConfig::Applied => "user config applied",
            UserConfig::Rejected { .. } => "user config rejected, bundled defaults",
            _ => "resolved",
        };
        self.completed(stage, summary);
        Ok(report)
    }

    fn stage_capabilities(&mut self) -> Result<CapabilityReport, CoreError> {
        let stage = BootStage::DiscoverCapabilities;
        self.transition(LifecycleState::Starting(stage));
        let report = self
            .daemon
            .discover_capabilities()
            .map_err(|error| CoreError::daemon(Some(stage), &error))?;
        if let Some(error) = &report.adapter_error {
            self.warn(
                stage,
                warnings::CAPABILITIES_UNAVAILABLE,
                format!("{}: {}", error.code().as_str(), error.message()),
            );
        }
        self.completed(
            stage,
            format!(
                "adapter {}: {} advertised, {} usable",
                report.adapter, report.advertised, report.usable
            ),
        );
        Ok(report)
    }

    fn stage_theme(&mut self) -> Result<ThemeSelection, CoreError> {
        let stage = BootStage::SelectTheme;
        self.transition(LifecycleState::Starting(stage));
        self.daemon.set_bundled_only(self.shell.bundled_only());
        let selection = self
            .daemon
            .select_theme()
            .map_err(|error| CoreError::daemon(Some(stage), &error))?;
        self.warn_selection(&selection);
        for skipped in &selection.skipped {
            self.warn(
                stage,
                warnings::SURFACE_SKIPPED,
                format!(
                    "{} needs {} ({})",
                    skipped.id,
                    skipped.capability.as_str(),
                    skipped.error.code().as_str()
                ),
            );
        }
        let source = if selection.is_fallback() {
            "bundled default"
        } else {
            "installed"
        };
        self.completed(
            stage,
            format!(
                "{} {} ({source}), {} surface(s)",
                selection.theme_id,
                selection.version,
                selection.surfaces.len()
            ),
        );
        Ok(selection)
    }

    /// Report why the selection is not simply the active profile as written:
    /// the default theme standing in, profile files and lock findings, what
    /// the resolver replaced, and the migration a drifted lock offers.
    fn warn_selection(&mut self, selection: &ThemeSelection) {
        let stage = BootStage::SelectTheme;
        if let ThemeOrigin::BundledDefault { reason } = &selection.origin {
            self.warn(
                stage,
                warnings::THEME_FALLBACK,
                format!("{}: {reason}", reason.as_str()),
            );
        }
        let resolution = &selection.resolution;
        for finding in &resolution.warnings {
            self.warn(
                stage,
                warnings::PROFILE_FINDING,
                format!("{}: {}", finding.code, finding.message),
            );
        }
        for diagnostic in &resolution.diagnostics {
            // Blocked surfaces are reported as skipped, with their reason.
            if diagnostic.severity >= Severity::Warning
                && diagnostic.code != ResolveCode::SurfaceBlocked
            {
                self.warn(stage, warnings::PROFILE_RESOLUTION, diagnostic.to_string());
            }
        }
        if let Some(migration) = &resolution.migration {
            self.warn(
                stage,
                warnings::LOCK_MIGRATION_OFFERED,
                format!(
                    "profile {}: {}; the locked releases stay in force until you activate a theme in this profile again (`glint theme use ID`)",
                    migration.profile_id,
                    describe_changes(&migration.changes)
                ),
            );
        }
    }

    fn warn_surfaces(&mut self, failures: &[SurfaceFailure]) {
        for failure in failures {
            self.warn(
                BootStage::StartShell,
                warnings::SURFACE_FAILED,
                format!("{}: {}", failure.id, failure.error),
            );
        }
    }

    fn stage_shell(&mut self, theme: &ThemeSelection) -> Result<PresentReport, CoreError> {
        let stage = BootStage::StartShell;
        self.transition(LifecycleState::Starting(stage));
        let report = self
            .shell
            .present(present_request(theme))
            .map_err(|error| CoreError::shell(Some(stage), &error))?;
        self.presented(theme);
        self.warn_surfaces(&report.failed);
        self.completed(
            stage,
            format!(
                "backend {}: {} surface(s) open, {} reservation(s)",
                report.backend,
                report.opened.len(),
                report.reservations
            ),
        );
        Ok(report)
    }

    /// Wait until `signal` fires, then [`shutdown`](Self::shutdown) with its
    /// reason.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::InvalidState`](crate::ErrorCode::InvalidState) unless the
    /// runtime is [`LifecycleState::Ready`] (checked before waiting).
    pub fn run_until(&mut self, signal: &ShutdownSignal) -> Result<ShutdownReport, CoreError> {
        if self.state != LifecycleState::Ready {
            return Err(CoreError::invalid_state(format!(
                "run_until called while {}",
                self.state
            )));
        }
        let reason = signal.wait();
        self.shutdown(reason)
    }

    /// Like [`run_until`](Self::run_until), but also perform the theme
    /// operations IPC clients queue in `inbox` (CLI-006), one at a time on
    /// this thread, until `signal` fires. Operations still queued then are
    /// refused with [`ErrorCode::InvalidState`](crate::ErrorCode::InvalidState).
    ///
    /// # Errors
    ///
    /// [`ErrorCode::InvalidState`](crate::ErrorCode::InvalidState) unless the
    /// runtime is [`LifecycleState::Ready`].
    pub fn run_serving(
        &mut self,
        signal: &ShutdownSignal,
        inbox: &OperationInbox,
    ) -> Result<ShutdownReport, CoreError> {
        if self.state != LifecycleState::Ready {
            return Err(CoreError::invalid_state(format!(
                "run_serving called while {}",
                self.state
            )));
        }
        self.open_pages();
        let mut refreshed = Instant::now();
        let reason = loop {
            if let Some(reason) = signal.reason() {
                break reason;
            }
            if self.panic.take() {
                self.toggle_surfaces();
            }
            for surface in self.crashes.take() {
                self.renderer_crashed(&surface, Instant::now());
            }
            if self.panic.take_recover() {
                self.recover();
            }
            // After the recovery, so that no surface of the theme before opens.
            self.restart_due(Instant::now());
            self.serve_surfaces();
            if refreshed.elapsed() >= self.options.capability_refresh {
                self.refresh_capabilities();
                refreshed = Instant::now();
            }
            if let Some(job) = inbox.next(SERVE_POLL) {
                let result = self.perform(job.operation);
                // The client may have given up (deadline); the operation
                // still ran and its state change is published.
                let _ = job.reply.send(result);
            }
        };
        inbox.refuse_pending(&CoreError::invalid_state(
            "the core is shutting down; nothing was changed",
        ));
        self.shutdown(reason)
    }

    /// Connects the pages of themes with the system and with the settings that
    /// themes keep. Without them surfaces open, but stay empty.
    fn open_pages(&mut self) {
        let (Some(system), Some(ready)) = (&self.system, &self.ready) else {
            return;
        };
        match Storage::open(&ready.paths) {
            Ok(storage) => {
                self.pages = Some(Pages::new(
                    system.clone(),
                    storage,
                    &ready.capabilities,
                    self.crash_limit,
                ));
            }
            Err(error) => self.warn(
                BootStage::StartShell,
                warnings::SURFACE_FAILED,
                format!("no page can be shown: {error}"),
            ),
        }
    }

    /// Everything that happened to the surfaces since the last call.
    /// [`run_serving`](Self::run_serving) calls it all the time.
    pub fn serve_surfaces(&mut self) {
        let now = Instant::now();
        let mut notes = Vec::new();
        for event in self.shell.events() {
            match event {
                SurfaceEvent::Dismissed { page } => {
                    let Some(surface) = self.shell.page(&page).map(|(id, _)| id.to_owned()) else {
                        continue;
                    };
                    if let Err(error) = self.shell.hide_surface(&surface) {
                        self.warn_surfaces(&[SurfaceFailure::new(surface, error)]);
                    }
                }
                SurfaceEvent::Desktop(desktop) => self.desktop_changed(desktop),
                SurfaceEvent::Displays(topology) => {
                    // Only the last one is kept, like a changed capability.
                    self.events
                        .retain(|event| !matches!(event, LifecycleEvent::DisplaysChanged { .. }));
                    self.emit(LifecycleEvent::DisplaysChanged {
                        topology: Box::new(topology),
                    });
                }
                SurfaceEvent::Failed { page, error } => {
                    self.warn_surfaces(&[SurfaceFailure::new(page, error)]);
                }
                event => {
                    if let Some(pages) = &mut self.pages {
                        let shell = &mut self.shell;
                        match event {
                            SurfaceEvent::PageWanted { page, context } => {
                                notes.extend(pages.wanted(page, *context, shell, now));
                            }
                            SurfaceEvent::PageClosed { page } => pages.closed(&page),
                            SurfaceEvent::Message { page, text } => {
                                pages.message(&page, &text, shell, now);
                            }
                            SurfaceEvent::RendererGone { page, reason } => {
                                notes.extend(pages.crashed(&page, &reason, shell, now));
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        if let Some(pages) = &mut self.pages {
            notes.extend(pages.tick(&mut self.shell, now));
        }
        for note in notes {
            match note {
                PageNote::Failed { surface, message } => self.warn(
                    BootStage::StartShell,
                    warnings::SURFACE_FAILED,
                    format!("{surface}: {message}"),
                ),
                PageNote::SafeMode => self.recover(),
            }
        }
    }

    /// Close every surface at once and keep them closed, or present the theme
    /// again (SRF-005).
    pub fn toggle_surfaces(&mut self) {
        if self.shell.status() != ShellStatus::Disabled {
            let closed = self.shell.disable();
            self.warn_surfaces(&closed.failed);
            self.warn(
                BootStage::StartShell,
                warnings::SURFACES_DISABLED,
                format!(
                    "{} surface(s) closed; nothing opens until the shortcut is pressed again",
                    closed.closed.len()
                ),
            );
            return;
        }
        self.shell.resume();
        let theme = self.ready.as_ref().map(|ready| ready.theme.clone());
        let mut opened = 0;
        if let Some(theme) = theme {
            match self.shell.present(present_request(&theme)) {
                Ok(report) => {
                    self.warn_surfaces(&report.failed);
                    opened = report.opened.len();
                    if let Some(ready) = self.ready.as_mut() {
                        ready.shell = report;
                    }
                }
                Err(error) => self.warn(
                    BootStage::StartShell,
                    warnings::SURFACE_FAILED,
                    format!("presenting {}: {error}", theme.theme_id),
                ),
            }
        }
        // Whatever opened: what else follows the switch (WIN-014) goes on.
        self.emit(LifecycleEvent::OperationCompleted {
            operation: SURFACES_ENABLE,
            summary: format!("{opened} surface(s) open again"),
        });
    }

    /// The renderer of `surface` died at `now` (RND-004). Its window goes at
    /// once. The surface opens again after a pause, by
    /// [`restart_due`](Self::restart_due); after
    /// `shell.safe_mode_after_crashes` crashes the core enters safe mode instead,
    /// where the default theme has the surface.
    pub fn renderer_crashed(&mut self, surface: &str, now: Instant) {
        if self.state != LifecycleState::Ready {
            return;
        }
        match self.shell.renderer_lost(surface) {
            Ok(true) => {}
            // A host may report one death more than once: as unresponsive and
            // then as ended, or for each window. It is closed and counted.
            Ok(false) => return,
            Err(error) => {
                // Not a surface of this presentation, or its window is stuck.
                self.warn_surfaces(&[SurfaceFailure::new(surface, error)]);
                return;
            }
        }
        let action = self.supervisor.on_crash(surface, now);
        let count = self.supervisor.crashes(surface);
        let mut theme = None;
        let consequence = match action {
            RecoveryAction::Restart { after } => {
                self.restarts.push((surface.to_owned(), now + after));
                format!("it opens again in {} ms", after.as_millis())
            }
            RecoveryAction::SafeMode => match self.perform(ThemeOperation::SafeMode) {
                Ok(report) => {
                    theme = report.theme.map(Box::new);
                    "safe mode is on".to_owned()
                }
                Err(error) => format!("safe mode did not start, so it stays closed: {error}"),
            },
            _ => "it stays closed, because the default theme itself crashes".to_owned(),
        };
        self.emit(LifecycleEvent::RendererCrashed {
            surface: surface.to_owned(),
            message: format!("{surface} crashed ({count} times); {consequence}"),
            theme,
        });
    }

    /// Turn safe mode on, whatever is shown now (WIN-013). Surfaces that the
    /// emergency switch keeps closed are allowed again, so that the default
    /// theme comes back.
    pub fn recover(&mut self) {
        if self.shell.status() == ShellStatus::Disabled {
            self.shell.resume();
            // Also when safe mode fails below: surfaces are allowed again.
            self.emit(LifecycleEvent::OperationCompleted {
                operation: SURFACES_ENABLE,
                summary: "surfaces may open again".to_owned(),
            });
        }
        match self.perform(ThemeOperation::SafeMode) {
            Ok(report) => {
                if let Some(theme) = report.theme {
                    self.emit(LifecycleEvent::Recovered {
                        theme: Box::new(theme),
                    });
                }
            }
            Err(error) => self.warn(
                BootStage::SelectTheme,
                warnings::RECOVERY_FAILED,
                format!("safe mode is not on: {error}"),
            ),
        }
    }

    /// Open the surfaces again whose pause is over at `now`.
    pub fn restart_due(&mut self, now: Instant) {
        let (due, waiting) = std::mem::take(&mut self.restarts)
            .into_iter()
            .partition(|(_, at)| *at <= now);
        self.restarts = waiting;
        let due: Vec<(String, Instant)> = due;
        for (surface, _) in due {
            if let Err(error) = self.shell.reload_surface(&surface) {
                self.warn_surfaces(&[SurfaceFailure::new(surface, error)]);
            }
        }
    }

    /// The host saw the desktop change: another application fills the screen,
    /// or the session was locked. The shell hides or shows its surfaces.
    pub fn desktop_changed(&mut self, desktop: DesktopContext) {
        let failed = self.shell.desktop_changed(desktop);
        self.warn_surfaces(&failed);
    }

    /// Ask the capability adapter again (CAP-007). When something changed, the
    /// theme is selected again on the new map, the shell re-presents it if it
    /// differs, and [`LifecycleEvent::CapabilitiesChanged`] carries both.
    /// Returns whether something changed. [`run_serving`](Self::run_serving)
    /// calls it regularly.
    pub fn refresh_capabilities(&mut self) -> bool {
        if self.state != LifecycleState::Ready {
            return false;
        }
        let Ok(Some(report)) = self.daemon.refresh_capabilities() else {
            return false;
        };
        if let Some(error) = &report.adapter_error {
            self.warn(
                BootStage::DiscoverCapabilities,
                warnings::CAPABILITIES_UNAVAILABLE,
                format!("{}: {}", error.code().as_str(), error.message()),
            );
        }
        if let Some(ready) = self.ready.as_mut() {
            ready.capabilities = report.clone();
        }
        if let Some(pages) = &mut self.pages {
            pages.set_capabilities(&report);
        }
        let theme = self.reselect_theme().map(Box::new);
        // Only the last one is kept: a flapping device must not fill memory.
        self.events
            .retain(|event| !matches!(event, LifecycleEvent::CapabilitiesChanged { .. }));
        self.emit(LifecycleEvent::CapabilitiesChanged {
            report: Box::new(report),
            theme,
        });
        true
    }

    /// Perform one theme operation on the daemon (CLI-006). After an
    /// operation that changes state the theme is selected again and, when
    /// the selection changed, the shell re-presents it; problems with that
    /// are [`LifecycleEvent::Warning`]s, not failures of the operation,
    /// which has already been committed.
    ///
    /// # Errors
    ///
    /// [`OperationError::Core`] unless the runtime is ready;
    /// [`OperationError::Daemon`] when the daemon refused or failed it
    /// (the previous theme stays active; a native preference that could not
    /// be restored is named in the error); [`OperationError::Partly`] when it
    /// failed after a part that changed the theme was committed.
    pub fn perform(
        &mut self,
        operation: ThemeOperation,
    ) -> Result<OperationReport, OperationError> {
        if self.state != LifecycleState::Ready {
            return Err(OperationError::Core(CoreError::invalid_state(format!(
                "{} requested while {}",
                operation.name(),
                self.state
            ))));
        }
        let name = operation.name();
        // Activations go through the apply transaction with the shell.
        match operation {
            ThemeOperation::Use { theme } => {
                let request = ApplyRequest::new(ApplyTarget::Theme(theme));
                return self.run_apply(name, request, &mut |_| false);
            }
            // Safe mode must come up even when a surface cannot open.
            ThemeOperation::SafeMode => {
                let request = ApplyRequest::new(ApplyTarget::SafeMode).allow_partial();
                return self.run_apply(name, request, &mut |_| false);
            }
            ThemeOperation::ProfileUse { profile } => {
                let request = ApplyRequest::new(ApplyTarget::Stored(profile));
                return self.run_apply(name, request, &mut |_| false);
            }
            ThemeOperation::Revert => {
                let request = ApplyRequest::new(ApplyTarget::Previous);
                return self.run_apply(name, request, &mut |_| false);
            }
            // An approved update that the active profile takes part in. What
            // was approved is checked again when it is planned.
            ThemeOperation::Update(ref request) if request.approval.is_some() => {
                let look = ThemeOperation::Update(UpdateRequest {
                    approval: None,
                    ..request.clone()
                });
                let shown = match self.daemon.theme_operation(look) {
                    Ok(ThemeOutcome::Updated(review)) => {
                        review.profiles.iter().any(|profile| profile.active)
                    }
                    Ok(_) => false,
                    Err(error) => return Err(OperationError::Daemon(error)),
                };
                if shown {
                    let request = ApplyRequest::new(ApplyTarget::Update(request.clone()));
                    return self.run_apply(name, request, &mut |_| false);
                }
            }
            // The active profile is what the shell shows.
            ThemeOperation::ProfileSetSurface {
                profile,
                surface,
                theme,
            } if self.stored_profile(&profile).is_some_and(|p| p.active) => {
                let target = ApplyTarget::Surface {
                    profile: profile.clone(),
                    surface,
                    theme,
                };
                return self.change_active(name, &profile, target);
            }
            ThemeOperation::ProfileSave { profile, revision }
                if self
                    .stored_profile(&profile.id)
                    .is_some_and(|stored| stored.active && stored.revision == revision) =>
            {
                let id = profile.id.clone();
                return self.change_active(name, &id, ApplyTarget::Profile(profile));
            }
            _ => {}
        }
        let changes_state = operation.changes_state();
        let outcome = match self.daemon.theme_operation(operation) {
            Ok(outcome) => outcome,
            Err(error) if changes_state => {
                return Err(match self.reselect_theme() {
                    Some(theme) => OperationError::Partly {
                        error,
                        theme: Box::new(theme),
                    },
                    None => OperationError::Daemon(error),
                });
            }
            Err(error) => return Err(OperationError::Daemon(error)),
        };
        if !changes_state {
            self.emit(LifecycleEvent::OperationCompleted {
                operation: name,
                summary: "read only".to_owned(),
            });
            return Ok(OperationReport {
                outcome,
                installed_packages: None,
                theme: None,
            });
        }
        let theme = self.reselect_theme();
        Ok(self.operation_report(name, outcome, theme))
    }

    /// Change the active profile as one transaction, and answer with what is
    /// stored then.
    fn change_active(
        &mut self,
        name: &'static str,
        profile: &str,
        target: ApplyTarget,
    ) -> Result<OperationReport, OperationError> {
        let mut report = self.run_apply(name, ApplyRequest::new(target), &mut |_| false)?;
        if let ThemeOutcome::Activated { activated, .. } = &report.outcome
            && let Some(stored) = self.stored_profile(profile)
        {
            report.outcome = ThemeOutcome::ProfileChanged {
                warnings: activated.warnings.clone(),
                profile: Box::new(stored),
            };
        }
        Ok(report)
    }

    fn stored_profile(&mut self, profile: &str) -> Option<StoredProfile> {
        match self.daemon.theme_operation(ThemeOperation::ProfileList) {
            Ok(ThemeOutcome::ProfilesListed(profiles)) => profiles
                .into_iter()
                .find(|stored| stored.profile.id == profile),
            _ => None,
        }
    }

    /// Apply a profile as one transaction (COR-006): the daemon plans the
    /// desired state and checks hard capabilities, `approve` is asked when
    /// native preferences would change, the new surfaces open beside the
    /// current ones, and only then the native changes and the activation
    /// are committed. When a step fails the native preferences are restored
    /// and the current surfaces stay. After the commit nothing fails: a file
    /// that cannot be written then is a [`warnings::ACTIVATION_FILES`].
    ///
    /// # Errors
    ///
    /// [`OperationError::Core`] unless the runtime is ready;
    /// [`OperationError::Daemon`] when planning or applying failed. The
    /// previous profile then stays active and presented.
    pub fn apply_profile(
        &mut self,
        request: ApplyRequest,
        approve: &mut dyn FnMut(&DesiredState) -> bool,
    ) -> Result<OperationReport, OperationError> {
        if self.state != LifecycleState::Ready {
            return Err(OperationError::Core(CoreError::invalid_state(format!(
                "apply requested while {}",
                self.state
            ))));
        }
        self.run_apply("profile-apply", request, approve)
    }

    fn run_apply(
        &mut self,
        name: &'static str,
        request: ApplyRequest,
        approve: &mut dyn FnMut(&DesiredState) -> bool,
    ) -> Result<OperationReport, OperationError> {
        let desired = self
            .daemon
            .plan_apply(request)
            .map_err(OperationError::Daemon)?;
        let approved = desired.native.is_empty() || approve(&desired);
        let refusals = desired.refusals.clone();
        let repinned: Vec<LockChange> = desired
            .lock_changes
            .iter()
            .filter(|change| match (&change.pinned, &change.installed) {
                (Some(pinned), Some(installed)) => pinned.version == installed.version,
                _ => false,
            })
            .cloned()
            .collect();
        let mut host = StagingHost::new(&mut self.shell, &desired);
        let result = self.daemon.apply(desired, approved, &mut host);
        let (promoted, failures) = host.finish();
        self.warn_surfaces(&failures);
        // The surfaces are promoted exactly when the activation is committed.
        let theme = promoted.and_then(|report| {
            self.warn_surfaces(&report.failed);
            for refusal in &refusals {
                self.warn(
                    BootStage::SelectTheme,
                    warnings::APPLIED_PARTIALLY,
                    refusal.to_string(),
                );
            }
            if !repinned.is_empty() {
                self.warn(
                    BootStage::SelectTheme,
                    warnings::LOCK_REPINNED,
                    describe_changes(&repinned),
                );
            }
            self.select_presented(Some(report))
        });
        let outcome = result.map_err(OperationError::Daemon)?;
        let files: &[String] = match &outcome {
            ThemeOutcome::Activated { activated, .. } => &activated.warnings,
            ThemeOutcome::Updated(review) => &review.warnings,
            _ => &[],
        };
        for warning in files {
            self.warn(
                BootStage::SelectTheme,
                warnings::ACTIVATION_FILES,
                warning.clone(),
            );
        }
        Ok(self.operation_report(name, outcome, theme))
    }

    /// Count the installed releases again, publish the event and build the
    /// report of an operation that changed state.
    fn operation_report(
        &mut self,
        name: &'static str,
        outcome: ThemeOutcome,
        theme: Option<ThemeSelection>,
    ) -> OperationReport {
        let installed_packages = match self.daemon.theme_operation(ThemeOperation::List) {
            Ok(ThemeOutcome::Listed { packages, .. }) => Some(packages.len()),
            _ => None,
        };
        if let (Some(count), Some(ready)) = (installed_packages, self.ready.as_mut()) {
            ready.state.installed_packages = count;
        }
        let summary = match &theme {
            Some(selection) => format!(
                "presenting {} {}, {} package(s) installed",
                selection.theme_id,
                selection.version,
                installed_packages.map_or_else(|| "?".to_owned(), |n| n.to_string())
            ),
            None => format!(
                "selection unchanged, {} package(s) installed",
                installed_packages.map_or_else(|| "?".to_owned(), |n| n.to_string())
            ),
        };
        self.emit(LifecycleEvent::OperationCompleted {
            operation: name,
            summary,
        });
        OperationReport {
            outcome,
            installed_packages,
            theme,
        }
    }

    /// Select the theme again and re-present it if the selection changed,
    /// opening the new surfaces before the current ones close. Returns the
    /// new selection when it changed.
    fn reselect_theme(&mut self) -> Option<ThemeSelection> {
        let selection = self.select_changed()?;
        let shell = match self.shell.stage(present_request(&selection), true) {
            Ok(report) => {
                let closed = self.shell.promote();
                self.warn_surfaces(&report.failed);
                self.warn_surfaces(&closed.failed);
                Some(report)
            }
            Err(error) => {
                self.warn(
                    BootStage::StartShell,
                    warnings::SURFACE_FAILED,
                    format!("presenting {}: {error}", selection.theme_id),
                );
                None
            }
        };
        self.keep_selection(selection, shell)
    }

    /// Select the theme again after an apply already presented it.
    fn select_presented(&mut self, shell: Option<PresentReport>) -> Option<ThemeSelection> {
        let selection = self.select_changed()?;
        self.keep_selection(selection, shell)
    }

    fn select_changed(&mut self) -> Option<ThemeSelection> {
        let selection = match self.daemon.select_theme() {
            Ok(selection) => selection,
            Err(error) => {
                self.warn(
                    BootStage::SelectTheme,
                    warnings::RESELECT_FAILED,
                    format!(
                        "{}: the previous theme stays presented",
                        CoreError::daemon(None, &error)
                    ),
                );
                return None;
            }
        };
        if self
            .ready
            .as_ref()
            .is_some_and(|ready| ready.theme == selection)
        {
            return None;
        }
        self.warn_selection(&selection);
        Some(selection)
    }

    fn keep_selection(
        &mut self,
        selection: ThemeSelection,
        shell: Option<PresentReport>,
    ) -> Option<ThemeSelection> {
        if shell.is_some() {
            self.presented(&selection);
        }
        if let Some(ready) = self.ready.as_mut() {
            ready.theme = selection.clone();
            if let Some(shell) = shell {
                ready.shell = shell;
            }
        }
        Some(selection)
    }

    /// Crashes of the surfaces before no longer count.
    fn presented(&mut self, selection: &ThemeSelection) {
        self.restarts.clear();
        self.supervisor.presented(matches!(
            &selection.origin,
            ThemeOrigin::Installed { profile_id, .. } if profile_id == SAFE_MODE_PROFILE
        ));
    }

    /// Shut down: close the shell (releasing every surface and work-area
    /// reservation), flush and close state (releasing the installer lock),
    /// then release the single-instance lock. Every step runs even if an earlier one failed; failures are
    /// listed in [`ShutdownReport::errors`].
    ///
    /// # Errors
    ///
    /// [`ErrorCode::InvalidState`](crate::ErrorCode::InvalidState) unless the
    /// runtime is [`LifecycleState::Ready`].
    pub fn shutdown(&mut self, reason: ShutdownReason) -> Result<ShutdownReport, CoreError> {
        if self.state != LifecycleState::Ready {
            return Err(CoreError::invalid_state(format!(
                "shutdown called while {}",
                self.state
            )));
        }
        Ok(self.stop(reason))
    }

    fn stop(&mut self, reason: ShutdownReason) -> ShutdownReport {
        self.transition(LifecycleState::Stopping);
        self.emit(LifecycleEvent::ShutdownStarted {
            reason: reason.clone(),
        });
        let mut errors = Vec::new();

        // The pages' watches and their database connection end first.
        self.pages = None;
        let shell = match self.shell.close_all() {
            Ok(report) => report,
            Err(error) => {
                errors.push(CoreError::shell(None, &error));
                match error {
                    ShellError::CloseIncomplete(report) => report,
                    _ => CloseReport::default(),
                }
            }
        };
        let summary = format!(
            "{} surface(s) closed, {} reservation(s) released, {} failed",
            shell.closed.len(),
            shell.reservations_released,
            shell.failed.len()
        );
        self.emit(LifecycleEvent::ShutdownStepCompleted {
            stage: ShutdownStage::CloseShell,
            summary,
        });

        let (flush, summary) = match self.daemon.shutdown() {
            Ok(report) if report.state_closed => (report, "state flushed and closed"),
            Ok(report) => (report, "no state was open"),
            Err(error) => {
                errors.push(CoreError::daemon(None, &error));
                (
                    FlushReport::default(),
                    "state flush failed; database closed",
                )
            }
        };
        self.emit(LifecycleEvent::ShutdownStepCompleted {
            stage: ShutdownStage::FlushState,
            summary: summary.to_owned(),
        });

        // Last, so a new instance can only start once state is closed.
        let instance_released = match self.instance.take() {
            None => false,
            Some(lock) => match lock.release() {
                Ok(()) => true,
                Err(error) => {
                    errors.push(CoreError::instance(None, &error));
                    true
                }
            },
        };
        self.emit(LifecycleEvent::ShutdownStepCompleted {
            stage: ShutdownStage::ReleaseInstance,
            summary: if instance_released {
                "instance lock released".to_owned()
            } else {
                "no instance lock was held".to_owned()
            },
        });

        self.ready = None;
        self.transition(LifecycleState::Stopped);
        ShutdownReport {
            reason,
            shell,
            flush,
            instance_released,
            errors,
        }
    }
}

impl<D: DaemonService, S: ShellService> Drop for Runtime<D, S> {
    fn drop(&mut self) {
        if self.state == LifecycleState::Ready {
            let _ = self.stop(ShutdownReason::Dropped);
        }
    }
}
