//! [`Daemon`]: the in-process implementation of [`DaemonService`].

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use glint_installer::{FaultInjector, FaultPoint, Installer, NativeAdapter, SurfaceHost};
use glint_platform::mock::MockAdapter;
use glint_platform::{
    Accessibility, Capability, CapabilityAdapter, CapabilityError, CapabilityService,
    CapabilitySnapshot,
};
use glint_schema::{
    AppConfig, ConfigSource, MAX_CONFIG_BYTES, MAX_MANIFEST_BYTES, ThemeManifest, bundled_defaults,
    parse_config_layer, parse_theme_manifest, resolve_config,
};
use glint_storage::GlintPaths;

use crate::apply::{self, ApplyRequest, DesiredState};
use crate::error::DaemonError;
use crate::operations::{self, ThemeOperation, ThemeOutcome};
use crate::resolution::{bundled_default, select_active};
use crate::service::{
    CapabilityReport, ConfigReport, DaemonService, DaemonStatus, FallbackReason, FlushReport,
    StateReport, ThemeOrigin, ThemeSelection, UserConfig,
};

/// The bundled default theme's manifest (`themes/default/glint.json`),
/// embedded so the fallback never depends on the package store.
pub const BUNDLED_DEFAULT_MANIFEST: &str = include_str!("../../../themes/default/glint.json");

/// Name of the built-in adapter used when no native adapter is supplied.
pub const HEADLESS_ADAPTER: &str = "headless";

/// Lets the capability service own any adapter behind one concrete type.
struct BoxedAdapter(Box<dyn CapabilityAdapter + Send>);

impl CapabilityAdapter for BoxedAdapter {
    fn name(&self) -> &str {
        self.0.name()
    }

    fn discover(&self) -> Result<Vec<Capability>, CapabilityError> {
        self.0.discover()
    }

    fn accessibility(&self) -> Accessibility {
        self.0.accessibility()
    }
}

/// The per-user state authority, hosted in the core process (ADR 0001).
///
/// It alone holds the [`Installer`], and with it the only read-write handle
/// to the state database and the package store: exactly one owner writes
/// profile and package state. Everything it hands out through
/// [`DaemonService`] is owned, read-only data.
pub struct Daemon {
    capabilities: CapabilityService<BoxedAdapter>,
    native: Vec<Box<dyn NativeAdapter>>,
    faults: Option<Box<dyn FaultInjector>>,
    installer: Option<Installer>,
    config: Option<AppConfig>,
    status: DaemonStatus,
    /// Why nothing but the bundled default theme is presented.
    bundled_only: Option<String>,
}

impl std::fmt::Debug for Daemon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Daemon")
            .field("status", &self.status)
            .field("adapter", &self.capabilities.snapshot().adapter())
            .field("installer", &self.installer)
            .finish_non_exhaustive()
    }
}

impl Daemon {
    /// A daemon that discovers capabilities through `adapter` (a native
    /// adapter, or a [`MockAdapter`] in tests).
    pub fn new(adapter: impl CapabilityAdapter + Send + 'static) -> Self {
        Self {
            capabilities: CapabilityService::new(BoxedAdapter(Box::new(adapter))),
            native: Vec::new(),
            faults: None,
            installer: None,
            config: None,
            status: DaemonStatus::Created,
            bundled_only: None,
        }
    }

    /// A daemon whose adapter advertises no capability at all
    /// ([`HEADLESS_ADAPTER`]). It claims nothing it cannot provide, so every
    /// surface is skipped and the desktop is never touched. For tests; the app
    /// selects a native adapter (CAP-007).
    pub fn headless() -> Self {
        Self::new(MockAdapter::new(HEADLESS_ADAPTER))
    }

    /// Also change native preferences through `adapter` when an apply asks
    /// for it (COR-006), and restore them after an interrupted one.
    #[must_use]
    pub fn with_native_adapter(mut self, adapter: impl NativeAdapter + 'static) -> Self {
        self.native.push(Box::new(adapter));
        self
    }

    /// Simulate failures in the installer ([`FaultInjector`]). Tests only.
    #[must_use]
    pub fn with_fault_injector(mut self, injector: impl FaultInjector + 'static) -> Self {
        self.faults = Some(Box::new(injector));
        self
    }

    /// The installer, read-only, while state is open. Mutating calls need
    /// `&mut Installer`, which never leaves the daemon.
    pub fn installer(&self) -> Option<&Installer> {
        self.installer.as_ref()
    }

    /// The effective configuration, once resolved.
    pub fn config(&self) -> Option<&AppConfig> {
        self.config.as_ref()
    }

    /// The current capability snapshot.
    pub fn capability_snapshot(&self) -> &CapabilitySnapshot {
        self.capabilities.snapshot()
    }

    fn ask_adapter(&mut self) -> CapabilityReport {
        // A failed discovery is recorded in the snapshot, which then reports
        // every capability unusable (fail closed); it is not a boot failure.
        let adapter_error = self.capabilities.refresh().err();
        let snapshot = self.capabilities.snapshot();
        CapabilityReport {
            adapter: snapshot.adapter().to_owned(),
            generation: snapshot.generation(),
            advertised: snapshot.iter().count(),
            usable: snapshot
                .iter()
                .filter(|capability| capability.availability.is_usable())
                .count(),
            capabilities: snapshot.iter().cloned().collect(),
            accessibility: snapshot.accessibility(),
            adapter_error,
        }
    }

    fn require(&self, step: &'static str, at_least: DaemonStatus) -> Result<(), DaemonError> {
        let order = |status| match status {
            DaemonStatus::Created => 0,
            DaemonStatus::StateOpen => 1,
            DaemonStatus::Configured => 2,
            DaemonStatus::CapabilitiesKnown => 3,
            DaemonStatus::Serving => 4,
            DaemonStatus::Stopped => 5,
        };
        let requires = match at_least {
            DaemonStatus::StateOpen => "open_state",
            DaemonStatus::Configured => "resolve_config",
            DaemonStatus::CapabilitiesKnown => "discover_capabilities",
            _ => "boot",
        };
        if self.status == DaemonStatus::Stopped || order(self.status) < order(at_least) {
            return Err(DaemonError::InvalidState { step, requires });
        }
        Ok(())
    }

    fn open_installer(&self) -> Result<&Installer, DaemonError> {
        self.installer.as_ref().ok_or(DaemonError::InvalidState {
            step: "select_theme",
            requires: "open_state",
        })
    }
}

/// Read and validate an installed `glint.json`, bounded by
/// [`MAX_MANIFEST_BYTES`].
pub(crate) fn read_manifest(path: &Path) -> io::Result<ThemeManifest> {
    let text = read_bounded(path, MAX_MANIFEST_BYTES)?;
    parse_theme_manifest(&text).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

pub(crate) fn read_bounded(path: &Path, limit: usize) -> io::Result<String> {
    let file = File::open(path)?;
    let mut text = String::new();
    let cap = u64::try_from(limit).unwrap_or(u64::MAX).saturating_add(1);
    file.take(cap).read_to_string(&mut text)?;
    if text.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("larger than {limit} bytes"),
        ));
    }
    Ok(text)
}

/// An installer error while serving is the operation's failure, not the
/// state's.
pub(crate) fn as_operation(error: DaemonError) -> DaemonError {
    match error {
        DaemonError::State(error) => DaemonError::Operation(error),
        other => other,
    }
}

impl DaemonService for Daemon {
    fn open_state(&mut self, paths: &GlintPaths) -> Result<StateReport, DaemonError> {
        if self.status != DaemonStatus::Created {
            return Err(DaemonError::InvalidState {
                step: "open_state",
                requires: "a new daemon",
            });
        }
        let mut installer = Installer::open(paths)?;
        // An interrupted apply is rolled back when every preference it may
        // have changed has its adapter; otherwise it stays journalled with
        // its snapshots.
        let recoverable = installer
            .startup_recovery()
            .pending_apply
            .as_ref()
            .is_some_and(|pending| {
                pending.touched().all(|touched| {
                    self.native
                        .iter()
                        .any(|adapter| adapter.id() == touched.setting.adapter)
                })
            });
        let rolled_back_apply = if recoverable {
            installer.recover_apply(&mut self.native)?
        } else {
            None
        };
        let report = StateReport {
            data_dir: paths.data_dir().to_path_buf(),
            schema_version: installer.storage().schema_version(),
            database_recovered: installer
                .storage()
                .recovery()
                .map(|recovery| recovery.reason.clone()),
            recovery: installer.startup_recovery().clone(),
            rolled_back_apply,
            installed_packages: installer.installed()?.len(),
            active: installer.active_theme()?,
        };
        if let Some(mut faults) = self.faults.take() {
            installer.set_fault_injector(move |point: FaultPoint| faults.crash_at(point));
        }
        self.installer = Some(installer);
        self.status = DaemonStatus::StateOpen;
        Ok(report)
    }

    fn resolve_config(&mut self) -> Result<ConfigReport, DaemonError> {
        self.require("resolve_config", DaemonStatus::StateOpen)?;
        let path = self.open_installer()?.paths().config_file();
        let defaults = bundled_defaults();
        let mut rejected = None;
        let user = if path.is_file() {
            match read_bounded(&path, MAX_CONFIG_BYTES) {
                Ok(text) => match parse_config_layer(&text, ConfigSource::User) {
                    Ok(layer) => Some(layer),
                    Err(error) => {
                        rejected = Some(UserConfig::Rejected {
                            code: Some(error.code()),
                            message: error.to_string(),
                        });
                        None
                    }
                },
                Err(error) => {
                    rejected = Some(UserConfig::Rejected {
                        code: None,
                        message: format!("{}: {error}", path.display()),
                    });
                    None
                }
            }
        } else {
            None
        };
        let resolved = match resolve_config(&defaults, user.as_ref(), &[]) {
            Ok(resolved) => resolved,
            Err(error) if user.is_some() => {
                rejected = Some(UserConfig::Rejected {
                    code: Some(error.code()),
                    message: error.to_string(),
                });
                resolve_config(&defaults, None, &[]).map_err(|error| {
                    DaemonError::DefaultThemeInvalid(format!("bundled config: {error}"))
                })?
            }
            Err(error) => {
                return Err(DaemonError::DefaultThemeInvalid(format!(
                    "bundled config: {error}"
                )));
            }
        };
        let user_config = match (rejected, user.is_some()) {
            (Some(rejected), _) => rejected,
            (None, true) => UserConfig::Applied,
            (None, false) => UserConfig::Absent,
        };
        let report = ConfigReport {
            path,
            user_config,
            diagnostics: resolved.diagnostics,
            use_default_fallback: resolved.config.shell.use_default_fallback,
            settings: resolved.config.clone(),
        };
        self.config = Some(resolved.config);
        self.status = DaemonStatus::Configured;
        Ok(report)
    }

    fn discover_capabilities(&mut self) -> Result<CapabilityReport, DaemonError> {
        self.require("discover_capabilities", DaemonStatus::Configured)?;
        let report = self.ask_adapter();
        self.status = DaemonStatus::CapabilitiesKnown;
        Ok(report)
    }

    fn refresh_capabilities(&mut self) -> Result<Option<CapabilityReport>, DaemonError> {
        self.require("refresh_capabilities", DaemonStatus::CapabilitiesKnown)?;
        let before = self.capabilities.snapshot().generation();
        let report = self.ask_adapter();
        Ok((report.generation != before).then_some(report))
    }

    fn select_theme(&mut self) -> Result<ThemeSelection, DaemonError> {
        self.require("select_theme", DaemonStatus::CapabilitiesKnown)?;
        let snapshot = self.capabilities.snapshot();
        let mut selection = select_active(self.open_installer()?, snapshot)?;
        if let Some(detail) = &self.bundled_only
            && !selection.is_all_bundled()
        {
            let detail = detail.clone();
            selection = bundled_default(snapshot, FallbackReason::EngineTooOld { detail })?;
        }
        let use_fallback = self
            .config
            .as_ref()
            .is_none_or(|config| config.shell.use_default_fallback);
        if let ThemeOrigin::BundledDefault { reason } = &selection.origin
            && !use_fallback
        {
            return Err(DaemonError::FallbackDisabled(reason.clone()));
        }
        self.status = DaemonStatus::Serving;
        Ok(selection)
    }

    fn set_bundled_only(&mut self, reason: Option<String>) {
        self.bundled_only = reason;
    }

    fn status(&self) -> DaemonStatus {
        self.status
    }

    fn theme_operation(&mut self, operation: ThemeOperation) -> Result<ThemeOutcome, DaemonError> {
        self.require(operation.name(), DaemonStatus::Serving)?;
        let installer = self.installer.as_mut().ok_or(DaemonError::InvalidState {
            step: "theme_operation",
            requires: "open_state",
        })?;
        operations::run(
            installer,
            self.capabilities.snapshot(),
            &mut self.native,
            operation,
        )
        .map_err(as_operation)
    }

    fn plan_apply(&mut self, request: ApplyRequest) -> Result<DesiredState, DaemonError> {
        self.require("plan_apply", DaemonStatus::Serving)?;
        let installer = self.installer.as_mut().ok_or(DaemonError::InvalidState {
            step: "plan_apply",
            requires: "open_state",
        })?;
        let desired = apply::plan(
            installer,
            self.capabilities.snapshot(),
            &mut self.native,
            request,
        )
        .map_err(as_operation)?;
        match &self.bundled_only {
            Some(detail) if !desired.selection.is_all_bundled() => {
                Err(DaemonError::EngineTooOld(detail.clone()))
            }
            _ => Ok(desired),
        }
    }

    fn apply(
        &mut self,
        desired: DesiredState,
        approved: bool,
        surfaces: &mut dyn SurfaceHost,
    ) -> Result<ThemeOutcome, DaemonError> {
        self.require("apply", DaemonStatus::Serving)?;
        let installer = self.installer.as_mut().ok_or(DaemonError::InvalidState {
            step: "apply",
            requires: "open_state",
        })?;
        apply::commit(installer, &mut self.native, desired, approved, surfaces)
            .map_err(as_operation)
    }

    fn shutdown(&mut self) -> Result<FlushReport, DaemonError> {
        let Some(installer) = self.installer.take() else {
            self.status = DaemonStatus::Stopped;
            return Ok(FlushReport::default());
        };
        self.status = DaemonStatus::Stopped;
        // Every state change already committed with `synchronous = FULL`;
        // flushing means bringing the active-theme record up to date before
        // the connection closes. Dropping the installer closes the database
        // and releases the installer lock, also on the error path.
        let storage = installer.storage();
        let flushed = storage
            .write_active_record()
            .and_then(|()| storage.active_theme());
        drop(installer);
        let active = flushed.map_err(DaemonError::Flush)?;
        Ok(FlushReport {
            state_closed: true,
            active,
        })
    }
}
