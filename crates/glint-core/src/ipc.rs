//! Serving the core over local IPC (COR-003, ADR 0010).
//!
//! [`CoreIpc`] owns the [`Hub`] clients read and subscribe to. The runtime's
//! observer feeds it every lifecycle event ([`CoreIpc::observe`]), boot
//! publishes the stage reports ([`CoreIpc::publish_ready`]), and
//! [`CoreIpc::serve`] binds the per-user endpoint once the runtime is
//! ready. Reads are answered from that published snapshot, never from the
//! daemon, so the daemon stays the only holder of state; `shutdown` fires
//! the same [`ShutdownSignal`] as the control channel.
//!
//! Theme operations (CLI-006) are queued through an [`OperationSender`] to
//! the runtime's thread, which runs them on the daemon
//! ([`Runtime::run_serving`](crate::Runtime::run_serving)). The control
//! publishes the resulting state and theme deltas before it answers, so a
//! second client that reads after the answer sees the change.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use glint_daemon::{
    ActivationTarget, CapabilityReport, DaemonError, ProfileView, RemoteOrigin, ReviewTarget,
    ThemeOperation, ThemeOrigin, ThemeOutcome, ThemeReview, ThemeSelection, UpdateApproval,
    UpdateRequest, UpdateReview, UpdateTo, UserConfig,
};
use glint_installer::{
    Activated, InstallError, InstalledPackage, Installer, InstallerFailure, RollbackReport,
    StoredProfile, store_digest,
};
use glint_ipc::{
    ActiveInfo, ApplyRecoveryReply, CapabilityNotice, CapabilityNoticeRole, CapabilityNoticeStatus,
    CapabilityState, CapabilitySummary, ConfigSummary, Control, CoreSnapshot, Delta, GlintRequest,
    GrantInfo, Hub, ImportOrigin, IpcError, LockedTheme, OperationErrorKind, OperationFailure,
    PackageInfo, PermissionInfo, PermissionListReply, PermissionRevokeReply, ProfileChangeReply,
    ProfileExportArchive, ProfileExportReply, ProfileExportTheme, ProfileInfo, ProfileInspectReply,
    ProfileListReply, ProfileTheme, ProfileUpdate, Publisher, ResponseBody, ServerHandle,
    ServerOptions, SettingsSummary, SourceSummary, StateSummary, StatusReply, SurfaceChange,
    SurfaceFallback, SurfacePermission, SurfaceResolution, ThemeActivationReply, ThemeExportReply,
    ThemeImportReply, ThemeListReply, ThemePinReply, ThemeRemoveReply, ThemeReviewReply,
    ThemeSummary, ThemeUpdateReply, WarningInfo,
};
use glint_package::PackageError;
use glint_platform::{
    ActivationRefusal, ActivationReport, Availability, Capability, CapabilityCheck, CapabilityRole,
    CapabilitySnapshot, CheckOutcome, IntegrationEffect, evaluate_manifest, registry,
};
use glint_profiles::SurfaceReport;
use glint_schema::{AppConfig, Profile, Startup, ThemeRef, parse_profile};
use glint_storage::{ActiveTheme, ErrorCategory, GlintPaths};
use serde_json::Value;

use crate::error::{CoreError, ErrorCode};
use crate::handoff::ManagerProgram;
use crate::lifecycle::{BootStage, LifecycleEvent, ShutdownReason, ShutdownStage, warnings};
use crate::operations::{OperationError, OperationReport, OperationSender, Undelivered};
use crate::runtime::ReadyReport;
use crate::signal::ShutdownSignal;

/// How long an IPC client's operation may wait for the runtime (queueing
/// plus running). Longer than any local import or export; a client that
/// waits less sees its own timeout first.
pub const OPERATION_DEADLINE: Duration = Duration::from_secs(60);

/// The core's IPC state: the published snapshot and its subscribers.
#[derive(Debug, Clone)]
pub struct CoreIpc {
    hub: Arc<Hub>,
    manager: Option<Arc<ManagerProgram>>,
}

impl Default for CoreIpc {
    fn default() -> Self {
        Self::new()
    }
}

struct SignalControl {
    signal: ShutdownSignal,
    hub: Arc<Hub>,
    operations: Option<OperationSender>,
    manager: Option<Arc<ManagerProgram>>,
}

impl Control for SignalControl {
    fn shutdown(&self) -> Result<bool, IpcError> {
        Ok(self.signal.trigger(ShutdownReason::Requested))
    }

    fn operate(&self, request: &GlintRequest) -> Result<ResponseBody, IpcError> {
        if *request == GlintRequest::ManagerOpen {
            return self.open_manager();
        }
        let Some(operations) = &self.operations else {
            return Err(IpcError::new(
                glint_ipc::ErrorCode::OperationUnsupported,
                format!(
                    "this core does not perform `{}` operations",
                    request.type_name()
                ),
            ));
        };
        let operation = to_operation(request)?;
        let name = operation.name();
        match operations.perform(operation, OPERATION_DEADLINE) {
            Ok(Ok(report)) => {
                publish_changes(&self.hub, &report);
                response_body(report.outcome)
            }
            Ok(Err(OperationError::Daemon(error))) => Err(operation_error(&error)),
            Ok(Err(OperationError::Partly { error, theme })) => {
                publish_theme(&self.hub, &theme);
                Err(operation_error(&error))
            }
            Ok(Err(OperationError::Core(error))) => Err(IpcError::new(
                if self.signal.reason().is_some() || self.hub.closed().is_some() {
                    glint_ipc::ErrorCode::ShuttingDown
                } else {
                    glint_ipc::ErrorCode::NotReady
                },
                format!("{name} was not performed: {}", error.message()),
            )),
            Err(Undelivered::Stopped) => Err(IpcError::new(
                glint_ipc::ErrorCode::ShuttingDown,
                format!("the core stopped before performing {name}"),
            )),
            Err(Undelivered::TimedOut) => Err(IpcError::new(
                glint_ipc::ErrorCode::Timeout,
                format!(
                    "{name} did not finish within {} s; it may still complete",
                    OPERATION_DEADLINE.as_secs()
                ),
            )),
        }
    }
}

impl SignalControl {
    fn open_manager(&self) -> Result<ResponseBody, IpcError> {
        let opened = match &self.manager {
            Some(manager) => manager.open(),
            None => Err(std::io::ErrorKind::NotFound.into()),
        };
        match opened {
            Ok(started) => Ok(ResponseBody::ManagerOpened { started }),
            Err(error) => Err(IpcError::operation_failed(
                OperationFailure::new(
                    ErrorCode::ManagerUnavailable.as_str(),
                    if error.kind() == std::io::ErrorKind::NotFound {
                        OperationErrorKind::NotFound
                    } else {
                        OperationErrorKind::Failure
                    },
                ),
                "this installation has no manager that can be started",
            )),
        }
    }
}

impl CoreIpc {
    /// A hub for this process, at lifecycle `created`.
    pub fn new() -> Self {
        Self {
            hub: Arc::new(Hub::new(CoreSnapshot::new(std::process::id()))),
            manager: None,
        }
    }

    /// Lets clients open this manager (`manager-open`, COR-012). Without one
    /// the request is refused.
    #[must_use]
    pub fn with_manager(mut self, manager: ManagerProgram) -> Self {
        self.manager = Some(Arc::new(manager));
        self
    }

    /// The hub.
    pub fn hub(&self) -> &Arc<Hub> {
        &self.hub
    }

    /// Publish a lifecycle event (call it from the runtime's observer).
    pub fn observe(&self, event: &LifecycleEvent) {
        match event {
            LifecycleEvent::StateChanged { to, .. } => {
                self.hub.publish(Delta::Lifecycle { state: to.name() });
            }
            LifecycleEvent::Warning {
                stage,
                code,
                message,
            } => {
                self.hub.publish(Delta::Warning {
                    warning: WarningInfo::new(stage.as_str(), *code, message.clone())
                        .with_failure(warning_failure(code)),
                });
            }
            LifecycleEvent::RendererCrashed {
                surface,
                message,
                theme,
            } => {
                // First what is shown now: that ends the crashes before it.
                if let Some(theme) = theme {
                    publish_theme(&self.hub, theme);
                }
                self.hub.publish(Delta::Warning {
                    warning: WarningInfo::new(
                        BootStage::StartShell.as_str(),
                        warnings::RENDERER_CRASHED,
                        message.clone(),
                    )
                    .about(surface),
                });
            }
            LifecycleEvent::Recovered { theme } => publish_theme(&self.hub, theme),
            LifecycleEvent::ShutdownStarted { reason } => {
                self.hub.publish(Delta::ShutdownStarted {
                    reason: reason.as_str().to_owned(),
                });
            }
            LifecycleEvent::ShutdownStepCompleted { stage, summary } => {
                self.hub.publish(Delta::ShutdownStep {
                    stage: stage.as_str().to_owned(),
                    summary: summary.clone(),
                });
                if *stage == ShutdownStage::FlushState {
                    self.hub.publish(Delta::Daemon {
                        status: "stopped".to_owned(),
                    });
                }
            }
            LifecycleEvent::CapabilitiesChanged { report, theme } => {
                self.hub.publish(Delta::Capabilities {
                    capabilities: capability_summary(report),
                });
                if let Some(theme) = theme {
                    publish_theme(&self.hub, theme);
                }
            }
            // Boot progress is summarised by `publish_ready`; operations
            // publish their own state and theme deltas.
            LifecycleEvent::StageCompleted { .. }
            | LifecycleEvent::OperationCompleted { .. }
            | LifecycleEvent::DisplaysChanged { .. } => {}
        }
    }

    /// Publish what boot found, once the runtime is ready.
    pub fn publish_ready(&self, report: &ReadyReport) {
        self.hub.publish(Delta::Daemon {
            status: "serving".to_owned(),
        });
        self.hub.publish(booted(report));
    }

    /// Bind the per-user endpoint and serve until the returned handle is
    /// stopped. A `shutdown` request fires `signal`.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::IpcFailed`] with the `GLINT_IPC_*` code as its source
    /// (`GLINT_IPC_ENDPOINT_IN_USE` when the name is taken).
    pub fn serve(
        &self,
        paths: &GlintPaths,
        signal: &ShutdownSignal,
    ) -> Result<ServerHandle, CoreError> {
        self.serve_inner(paths, signal, None)
    }

    /// Like [`serve`](Self::serve), and also accept theme operations
    /// (CLI-006): each is queued to `operations`, whose inbox the runtime
    /// drains in [`Runtime::run_serving`](crate::Runtime::run_serving).
    ///
    /// # Errors
    ///
    /// As [`serve`](Self::serve).
    pub fn serve_with_operations(
        &self,
        paths: &GlintPaths,
        signal: &ShutdownSignal,
        operations: OperationSender,
    ) -> Result<ServerHandle, CoreError> {
        self.serve_inner(paths, signal, Some(operations))
    }

    fn serve_inner(
        &self,
        paths: &GlintPaths,
        signal: &ShutdownSignal,
        operations: Option<OperationSender>,
    ) -> Result<ServerHandle, CoreError> {
        let options = ServerOptions::named(format!("glint-daemon/{}", env!("CARGO_PKG_VERSION")));
        let control = SignalControl {
            signal: signal.clone(),
            hub: Arc::clone(&self.hub),
            operations,
            manager: self.manager.clone(),
        };
        glint_ipc::serve(paths, Arc::clone(&self.hub), Arc::new(control), options)
            .map_err(|error| CoreError::ipc(&error))
    }

    /// End every subscription after the deltas already published (call it
    /// once shutdown has finished, before stopping the server).
    pub fn close(&self, reason: &str) {
        self.hub.close(reason);
    }
}

/// Ask the core serving `paths` for its status over IPC (a second launch
/// uses it to confirm the running instance answers).
///
/// # Errors
///
/// The [`IpcError`]: `GLINT_IPC_UNAVAILABLE` when nothing serves IPC.
pub fn probe_ipc(paths: &GlintPaths) -> Result<StatusReply, IpcError> {
    glint_ipc::Client::connect(paths)?.status()
}

fn count(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

fn booted(report: &ReadyReport) -> Delta {
    let state = StateSummary::new(
        report.state.schema_version,
        count(report.state.installed_packages),
        report.state.database_recovered.is_some(),
    );
    let user_config = match report.config.user_config {
        UserConfig::Absent => "absent",
        UserConfig::Applied => "applied",
        UserConfig::Rejected { .. } => "rejected",
        _ => "unknown",
    };
    let mut config = ConfigSummary::new(
        user_config,
        count(report.config.diagnostics.len()),
        report.config.use_default_fallback,
    );
    config.settings = Some(Box::new(settings_summary(&report.config.settings)));
    Delta::Booted {
        state,
        config,
        capabilities: capability_summary(&report.capabilities),
        theme: Box::new(theme_summary(&report.theme)),
    }
}

fn capability_summary(report: &CapabilityReport) -> CapabilitySummary {
    let mut summary = CapabilitySummary::new(
        report.adapter.clone(),
        report.generation,
        count(report.advertised),
        count(report.usable),
        report
            .adapter_error
            .as_ref()
            .map(|error| error.code().as_str().to_owned()),
    );
    summary.states = report.capabilities.iter().map(capability_state).collect();
    summary
}

fn settings_summary(config: &AppConfig) -> SettingsSummary {
    SettingsSummary {
        startup: match config.app.startup {
            Startup::Manual => "manual",
            _ => "user-session",
        }
        .to_owned(),
        auto_sync: config.registry.auto_sync,
        cache_ttl_seconds: config.registry.cache_ttl.as_secs(),
        sources: config
            .registries
            .iter()
            .map(|(name, registry)| SourceSummary {
                name: name.clone(),
                url: registry.url.clone(),
                branch: registry.branch.clone(),
                default: *name == config.registry.default,
            })
            .collect(),
    }
}

/// Its state as a stable name. The adapter's own words stay in the core.
fn capability_state(capability: &Capability) -> CapabilityState {
    let state = match &capability.availability {
        Availability::Supported => "supported",
        Availability::ReadOnly => "read-only",
        Availability::Experimental => "experimental",
        Availability::PermissionRequired => "permission-required",
        Availability::Unavailable { reason } => reason.kind().code().as_str(),
        _ => "unknown-capability",
    };
    CapabilityState {
        id: capability.id.as_str().to_owned(),
        state: state.to_owned(),
    }
}

/// The installer failure a warning is about (INS-006), if it is about one.
fn warning_failure(code: &str) -> Option<InstallerFailure> {
    match code {
        warnings::PENDING_APPLY | warnings::ROLLBACK_INCOMPLETE => {
            Some(InstallerFailure::RollbackIncomplete)
        }
        warnings::SURFACE_FAILED => Some(InstallerFailure::RendererStartFailed),
        _ => None,
    }
}

fn theme_summary(selection: &ThemeSelection) -> ThemeSummary {
    match &selection.origin {
        ThemeOrigin::Installed {
            profile_id,
            digest,
            revision,
            ..
        } => ThemeSummary::installed(
            selection.theme_id.clone(),
            selection.version.clone(),
            profile_id.clone(),
            *revision,
            digest.clone(),
        ),
        ThemeOrigin::BundledDefault { reason } => ThemeSummary::bundled(
            selection.theme_id.clone(),
            selection.version.clone(),
            reason.as_str(),
        )
        .with_failure(reason.failure()),
        _ => ThemeSummary::bundled(
            selection.theme_id.clone(),
            selection.version.clone(),
            "unknown",
        ),
    }
    .with_surfaces(
        selection.surfaces.iter().map(|s| s.id.clone()).collect(),
        selection.skipped.iter().map(|s| s.id.clone()).collect(),
    )
    .with_resolution(
        selection
            .resolution
            .surfaces
            .iter()
            .map(surface_resolution)
            .collect(),
    )
}

fn surface_resolution(report: &SurfaceReport) -> SurfaceResolution {
    SurfaceResolution::new(
        report.surface.clone(),
        report.source.clone(),
        report.override_theme.clone(),
        report.host.clone(),
        report.capability.clone(),
    )
    .with_permissions(
        report
            .permissions
            .iter()
            .map(|permission| SurfacePermission {
                id: permission.id.clone(),
                granted: permission.granted,
            })
            .collect(),
    )
    .with_fallback(report.fallback.as_ref().map(|fallback| SurfaceFallback {
        from: fallback.from.clone(),
        reason: fallback.reason.clone(),
        to: fallback.to.clone(),
    }))
}

fn remote_origin(origin: &ImportOrigin) -> RemoteOrigin {
    match origin {
        ImportOrigin::ArtifactUrl { url } => RemoteOrigin::Artifact { url: url.clone() },
        ImportOrigin::Registry { name, url } => RemoteOrigin::Registry {
            name: name.clone(),
            url: url.clone(),
        },
        ImportOrigin::Git {
            url,
            reference,
            subpath,
            commit,
        } => RemoteOrigin::Git {
            url: url.clone(),
            reference: reference.clone(),
            subpath: subpath.clone(),
            commit: commit.clone(),
        },
    }
}

fn update_reply(review: UpdateReview) -> ThemeUpdateReply {
    ThemeUpdateReply {
        from: review_reply(review.from),
        to: review_reply(review.to),
        added: review.added.into_iter().map(str::to_owned).collect(),
        removed: review.removed,
        kept: review.kept,
        restored: review.restored,
        profiles: review
            .profiles
            .into_iter()
            .map(|profile| ProfileUpdate {
                id: profile.profile_id,
                active: profile.active,
                surfaces: profile
                    .surfaces
                    .into_iter()
                    .map(|change| SurfaceChange {
                        surface: change.surface,
                        before: change.before,
                        after: change.after,
                        effect: change.effect.as_str().to_owned(),
                        moved: change.moved,
                        blocked: change.blocked,
                    })
                    .collect(),
            })
            .collect(),
        applied: review.applied,
        warnings: review.warnings,
    }
}

/// Map a wire request onto the daemon's operation. Paths must be absolute:
/// the core's working directory is not the client's.
fn to_operation(request: &GlintRequest) -> Result<ThemeOperation, IpcError> {
    let path = |value: &str, what: &str| {
        let path = std::path::PathBuf::from(value);
        if value.is_empty() || value.contains('\0') || !path.is_absolute() {
            return Err(IpcError::operation_failed(
                OperationFailure::new(
                    glint_daemon::ErrorCode::InvalidRequest.as_str(),
                    OperationErrorKind::InvalidRequest,
                ),
                format!("{what} must be an absolute path"),
            ));
        }
        Ok(path)
    };
    Ok(match request {
        GlintRequest::ThemeList => ThemeOperation::List,
        GlintRequest::ThemeImport {
            path: value,
            reviewed,
            origin,
        } => ThemeOperation::Import {
            path: path(value, "the package path")?,
            reviewed: reviewed.clone(),
            origin: origin.as_ref().map(remote_origin),
        },
        GlintRequest::ThemeUpdate {
            theme,
            package,
            approval,
        } => ThemeOperation::Update(UpdateRequest {
            theme: theme.clone(),
            to: match package {
                Some(package) => UpdateTo::Package {
                    path: path(&package.path, "the package path")?,
                    origin: remote_origin(&package.origin),
                },
                None => UpdateTo::Previous,
            },
            approval: approval.as_ref().map(|approval| UpdateApproval {
                digest: approval.digest.clone(),
                permissions: approval.permissions.clone(),
            }),
        }),
        GlintRequest::ThemeReview(target) => ThemeOperation::Review(match target {
            glint_ipc::ReviewTarget::Path(value) => {
                ReviewTarget::Path(path(value, "the package path")?)
            }
            glint_ipc::ReviewTarget::Theme(theme) => ReviewTarget::Installed(theme.clone()),
        }),
        GlintRequest::ThemePin { theme, pinned } => ThemeOperation::Pin {
            theme: theme.clone(),
            pinned: *pinned,
        },
        GlintRequest::ThemeUse { theme } => ThemeOperation::Use {
            theme: theme.clone(),
        },
        GlintRequest::ThemeRemove { theme, fallback } => ThemeOperation::Remove {
            theme: theme.clone(),
            fallback: *fallback,
        },
        GlintRequest::ThemeExport { theme, destination } => ThemeOperation::Export {
            theme: theme.clone(),
            destination: path(destination, "the export destination")?,
        },
        GlintRequest::SafeMode => ThemeOperation::SafeMode,
        GlintRequest::RecoverApply => ThemeOperation::RecoverApply,
        GlintRequest::ProfileList => ThemeOperation::ProfileList,
        GlintRequest::ProfileCreate { profile, theme } => ThemeOperation::ProfileCreate {
            profile: profile.clone(),
            theme: theme.clone(),
        },
        GlintRequest::ProfileSetSurface {
            profile,
            surface,
            theme,
        } => ThemeOperation::ProfileSetSurface {
            profile: profile.clone(),
            surface: surface.clone(),
            theme: theme.clone(),
        },
        GlintRequest::ProfileInspect { profile, document } => ThemeOperation::ProfileInspect {
            profile: profile.clone(),
            edited: document.as_ref().map(edited).transpose()?,
        },
        GlintRequest::ProfileSave { revision, document } => ThemeOperation::ProfileSave {
            profile: edited(document)?,
            revision: *revision,
        },
        GlintRequest::ProfileUse { profile } => ThemeOperation::ProfileUse {
            profile: profile.clone(),
        },
        GlintRequest::ProfileExport {
            profile,
            embed,
            destination,
        } => ThemeOperation::ProfileExport {
            profile: profile.clone(),
            embed: embed.clone(),
            destination: destination
                .as_deref()
                .map(|destination| path(destination, "the export destination"))
                .transpose()?,
        },
        GlintRequest::ThemeRevert => ThemeOperation::Revert,
        GlintRequest::PermissionList => ThemeOperation::PermissionList,
        GlintRequest::PermissionRevoke {
            theme,
            capability,
            profile,
        } => ThemeOperation::PermissionRevoke {
            theme: theme.clone(),
            capability: capability.clone(),
            profile: profile.clone(),
        },
        other => {
            return Err(IpcError::new(
                glint_ipc::ErrorCode::UnknownRequest,
                format!("{} is not a theme operation", other.type_name()),
            ));
        }
    })
}

/// Publish what an operation changed, before its answer is sent.
fn publish_changes(hub: &Hub, report: &OperationReport) {
    if let Some(installed) = report.installed_packages {
        let (_, snapshot) = hub.snapshot();
        if let Some(mut state) = snapshot.state
            && state.installed_packages != count(installed)
        {
            state.installed_packages = count(installed);
            hub.publish(Delta::State { state });
        }
    }
    if let Some(selection) = &report.theme {
        publish_theme(hub, selection);
    }
}

fn publish_theme(hub: &Hub, selection: &ThemeSelection) {
    hub.publish(Delta::Theme {
        theme: Box::new(theme_summary(selection)),
    });
}

fn package_info(package: &InstalledPackage) -> PackageInfo {
    PackageInfo::new(
        package.id.clone(),
        package.version.clone(),
        package.digest.clone(),
        package.origin.clone(),
        package.source_kind.clone(),
        package.source_locator.clone(),
        package.archive_size,
        package.installed_at,
        glint_installer::is_bundled(package),
    )
    .with_commit(package.git_commit.clone())
    .with_updated_from(package.updated_from.clone())
    .with_use(package.pinned, Vec::new())
}

/// A `profile.json` that a client edited, held to the rules of the file.
fn edited(document: &Value) -> Result<Box<Profile>, IpcError> {
    parse_profile(&document.to_string())
        .map(Box::new)
        .map_err(|error| {
            let code = error.code().as_str();
            IpcError::operation_failed(
                OperationFailure::new(code, OperationErrorKind::InvalidRequest)
                    .with_detail("pointer", error.pointer()),
                error.message(),
            )
        })
}

fn profile_view(view: &ProfileView) -> ProfileInspectReply {
    // Written by `Profile` itself, so it always parses.
    let document = serde_json::from_str(&view.profile.profile.to_json_string());
    let mut reply = ProfileInspectReply::new(
        profile_info(&view.profile),
        document.unwrap_or_default(),
        view.plan.to_json(),
    );
    reply.resolution = view.surfaces.iter().map(surface_resolution).collect();
    reply.offered = view.offered.clone();
    reply
}

fn profile_info(stored: &StoredProfile) -> ProfileInfo {
    let theme = |theme: &ThemeRef| ProfileTheme {
        id: theme.key.id().to_owned(),
        version: theme.version.to_string(),
    };
    let profile = &stored.profile;
    let mut info = ProfileInfo::new(
        profile.id.clone(),
        profile.name.clone(),
        stored.active,
        stored.revision,
    );
    info.base_theme = profile.base_theme.as_ref().map(theme);
    info.surfaces = profile
        .surfaces
        .iter()
        .map(|(surface, reference)| (surface.clone(), theme(reference)))
        .collect();
    info.locked = stored
        .locked
        .iter()
        .map(|release| LockedTheme {
            id: release.key.id().to_owned(),
            version: release.version.to_string(),
            digest: store_digest(&release.digest).to_owned(),
        })
        .collect();
    info
}

fn review_reply(review: ThemeReview) -> ThemeReviewReply {
    let declared = |ids: &[String], role: CapabilityNoticeRole| {
        ids.iter()
            .filter_map(|id| registry::lookup(id))
            .map(|spec| PermissionInfo {
                id: spec.id.to_owned(),
                role,
                access: spec.access.as_str().to_owned(),
                sensitivity: spec.sensitivity.as_str().to_owned(),
                os_setting: spec.effect == IntegrationEffect::OsManagedSetting,
                reason: spec.summary.to_owned(),
                granted: review.granted.contains(spec.id),
            })
            .collect::<Vec<_>>()
    };
    let mut permissions = declared(&review.required, CapabilityNoticeRole::Required);
    permissions.extend(declared(&review.optional, CapabilityNoticeRole::Optional));
    ThemeReviewReply {
        surfaces: review.surfaces,
        permissions,
        capability_notices: advisory_notices(&review.advisory),
        platforms: review
            .platforms
            .iter()
            .map(|platform| platform.as_str().to_owned())
            .collect(),
        host: std::env::consts::OS.to_owned(),
        publisher: Publisher {
            name: review.author.name,
            email: review.author.email,
            url: review.author.url,
        },
        id: review.id,
        version: review.version,
        name: review.name,
        description: review.description,
        license: review.license,
        digest: review.digest,
        size: review.size,
        origin: review.origin,
        source_kind: review.source_kind,
        source_locator: review.source_locator,
        signing: review.signing,
        profile_id: review.profile_id,
        installed: review.installed.is_some(),
    }
}

fn active_info(active: &ActiveTheme) -> ActiveInfo {
    ActiveInfo::new(
        active.profile_id.clone(),
        active.package_digest.clone(),
        active.revision,
    )
}

/// Apply a user-selected theme offline on the caller's locked installer. Uses
/// the same gate, verdict mapping and activation reply as the serving core.
pub fn offline_activation(
    installer: &mut Installer,
    target: ActivationTarget<'_>,
) -> Result<ThemeActivationReply, (OperationFailure, String)> {
    let (activated, report) = target
        .offline(installer)
        .map_err(|error| operation_failure(&error))?;
    Ok(activation_reply(
        &activated,
        matches!(target, ActivationTarget::SafeMode),
        &report,
    ))
}

/// Answer a profile request offline on the caller's locked installer, as the
/// serving core would (PRF-004).
///
/// # Errors
///
/// The operation's typed failure.
pub fn offline_operation(
    installer: &mut Installer,
    request: &GlintRequest,
) -> Result<ResponseBody, IpcError> {
    let outcome = glint_daemon::offline_operation(installer, to_operation(request)?)
        .map_err(|error| operation_error(&error))?;
    response_body(outcome)
}

/// Roll back an interrupted apply offline on the caller's locked installer.
/// The CLI has no native adapters, so a change that got as far as a native
/// preference is reported as not restored.
pub fn offline_recovery(
    installer: &mut Installer,
) -> Result<ApplyRecoveryReply, (OperationFailure, String)> {
    let rollback = glint_daemon::recover_apply(installer, &mut [])
        .map_err(|error| operation_failure(&error))?;
    let active = installer
        .active_theme()
        .map_err(|error| operation_failure(&DaemonError::Operation(error)))?;
    Ok(recovery_reply(rollback.as_ref(), active.as_ref()))
}

fn recovery_reply(
    rollback: Option<&RollbackReport>,
    active: Option<&ActiveTheme>,
) -> ApplyRecoveryReply {
    ApplyRecoveryReply::new(
        rollback.is_some(),
        rollback.map_or_else(Vec::new, |rollback| {
            rollback.restored.iter().map(ToString::to_string).collect()
        }),
        active.map(active_info),
    )
}

fn activation_reply(
    activated: &Activated,
    safe_mode: bool,
    report: &ActivationReport,
) -> ThemeActivationReply {
    let mut reply = ThemeActivationReply::new(
        package_info(&activated.package),
        active_info(&activated.active),
        activated.previous.as_ref().map(active_info),
        safe_mode,
    );
    reply.capability_notices = capability_notices(report.checks());
    reply.warnings.clone_from(&activated.warnings);
    reply
}

/// Compatibility advice for the offline CLI's staged candidate, without
/// assuming unavailable OS knowledge or changing the package or profile.
pub fn offline_import_notices(manifest: &glint_schema::ThemeManifest) -> Vec<CapabilityNotice> {
    let snapshot = CapabilitySnapshot::empty(glint_daemon::HEADLESS_ADAPTER);
    advisory_notices(&evaluate_manifest(manifest, &snapshot))
}

fn advisory_notices(
    verdict: &Result<ActivationReport, ActivationRefusal>,
) -> Vec<CapabilityNotice> {
    match verdict {
        Ok(report) => capability_notices(report.checks()),
        Err(refusal) => capability_notices(refusal.checks()),
    }
}

// Only frozen IDs and stable codes cross the boundary: never adapter detail,
// snapshot metadata, or the internal checks/refusal record. Manifest roles
// are unique per ID, so this bound is the entire supported v1 vocabulary.
fn capability_notices(checks: &[CapabilityCheck]) -> Vec<CapabilityNotice> {
    checks
        .iter()
        .filter_map(|check| {
            let id = registry::lookup(check.id.as_str())?.id;
            let role = match check.role {
                CapabilityRole::Required => CapabilityNoticeRole::Required,
                CapabilityRole::Optional => CapabilityNoticeRole::Optional,
            };
            let (status, reason) = match &check.outcome {
                CheckOutcome::Blocking { error } => {
                    (CapabilityNoticeStatus::Blocking, error.code().as_str())
                }
                CheckOutcome::Disabled { error } => {
                    (CapabilityNoticeStatus::Disabled, error.code().as_str())
                }
                CheckOutcome::Limited => (
                    CapabilityNoticeStatus::Limited,
                    match check.availability {
                        Availability::ReadOnly => "read-only",
                        Availability::Experimental => "experimental",
                        _ => "limited",
                    },
                ),
                CheckOutcome::Fallback { fallback } => (
                    CapabilityNoticeStatus::Fallback,
                    registry::lookup(fallback.as_str())?.id,
                ),
                _ => return None,
            };
            Some(CapabilityNotice {
                id: id.to_owned(),
                role,
                status,
                reason: reason.to_owned(),
            })
        })
        .take(registry::REGISTRY.len())
        .collect()
}

fn response_body(outcome: ThemeOutcome) -> Result<ResponseBody, IpcError> {
    Ok(match outcome {
        ThemeOutcome::Listed { packages, active } => ResponseBody::ThemeList(ThemeListReply::new(
            packages
                .into_iter()
                .map(|(package, profiles)| {
                    package_info(&package).with_use(package.pinned, profiles)
                })
                .collect(),
            active.as_ref().map(active_info),
        )),
        ThemeOutcome::Imported {
            imported,
            active,
            advisory,
        } => {
            let mut reply = ThemeImportReply::new(
                package_info(&imported.package),
                imported.already_installed,
                active.as_ref().map(active_info),
            );
            reply.capability_notices = advisory_notices(&advisory);
            ResponseBody::ThemeImported(Box::new(reply))
        }
        ThemeOutcome::Activated {
            activated,
            safe_mode,
            report,
        } => {
            ResponseBody::ThemeActivated(Box::new(activation_reply(&activated, safe_mode, &report)))
        }
        ThemeOutcome::Reviewed(review) => {
            ResponseBody::ThemeReviewed(Box::new(review_reply(*review)))
        }
        ThemeOutcome::Updated(review) => {
            ResponseBody::ThemeUpdated(Box::new(update_reply(*review)))
        }
        ThemeOutcome::Pinned { package, profiles } => ResponseBody::ThemePinned(
            ThemePinReply::new(package_info(&package).with_use(package.pinned, profiles)),
        ),
        ThemeOutcome::Removed(removed) => {
            let package = removed.package;
            ResponseBody::ThemeRemoved(
                ThemeRemoveReply::new(package.id, package.version, package.digest)
                    .with_fallback(removed.moved_profiles, removed.warnings),
            )
        }
        ThemeOutcome::Exported { exported } => {
            let path = exported.path.display().to_string();
            ResponseBody::ThemeExported(ThemeExportReply::new(
                exported.id,
                exported.version,
                exported.digest.clone(),
                path,
                exported.digest,
                exported.size,
                count(exported.files),
            ))
        }
        ThemeOutcome::Recovered { rollback, active } => {
            ResponseBody::ApplyRecovered(recovery_reply(rollback.as_ref(), active.as_ref()))
        }
        ThemeOutcome::ProfilesListed(profiles) => ResponseBody::ProfileList(ProfileListReply::new(
            profiles.iter().map(profile_info).collect(),
        )),
        ThemeOutcome::ProfileInspected(view) => {
            ResponseBody::ProfileInspected(Box::new(profile_view(&view)))
        }
        ThemeOutcome::ProfileChanged { profile, warnings } => {
            ResponseBody::ProfileChanged(ProfileChangeReply::new(profile_info(&profile), warnings))
        }
        ThemeOutcome::ProfileExported(export) => {
            let themes = export
                .themes
                .into_iter()
                .map(|theme| {
                    ProfileExportTheme::new(
                        LockedTheme {
                            id: theme.id,
                            version: theme.version,
                            digest: theme.digest,
                        },
                        theme.license,
                        theme.redistributable,
                        theme.bundled,
                        theme.embedded,
                    )
                })
                .collect();
            let archive = export.archive.map(|archive| {
                ProfileExportArchive::new(
                    archive.path.display().to_string(),
                    archive.sha256,
                    archive.size,
                )
            });
            ResponseBody::ProfileExported(ProfileExportReply::new(
                export.profile_id,
                themes,
                export.removed,
                archive,
            ))
        }
        ThemeOutcome::PermissionsListed(grants) => {
            ResponseBody::PermissionList(PermissionListReply::new(
                grants
                    .into_iter()
                    .map(|grant| GrantInfo {
                        profile_id: grant.profile_id,
                        id: grant.id,
                        version: grant.version,
                        digest: grant.digest,
                        capability: grant.capability,
                    })
                    .collect(),
            ))
        }
        ThemeOutcome::PermissionRevoked {
            package,
            profile,
            capability,
            revoked,
        } => ResponseBody::PermissionRevoked(PermissionRevokeReply::new(
            GrantInfo {
                profile_id: profile,
                id: package.id,
                version: package.version,
                digest: package.digest,
                capability: capability.to_owned(),
            },
            revoked,
        )),
        // `ThemeOutcome` is non-exhaustive: a new outcome without a wire
        // reply is an internal error, never a fake success.
        other => {
            return Err(IpcError::new(
                glint_ipc::ErrorCode::Internal,
                format!("no wire reply for operation outcome {other:?}"),
            ));
        }
    })
}

/// Strip a library's own `CODE: ` prefix from its display string.
fn without_code(display: &str, code: &str) -> String {
    display
        .strip_prefix(code)
        .and_then(|rest| rest.strip_prefix(": "))
        .unwrap_or(display)
        .to_owned()
}

/// True when an OS permission error is somewhere in `error`'s chain.
fn permission_denied(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut next = Some(error);
    while let Some(error) = next {
        if error
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io| io.kind() == std::io::ErrorKind::PermissionDenied)
        {
            return true;
        }
        next = error.source();
    }
    false
}

/// The typed failure of a daemon operation: the most specific component
/// code, the failure kind and the code chain, as the offline CLI reports
/// them for the same error.
fn operation_error(error: &DaemonError) -> IpcError {
    let (failure, message) = operation_failure(error);
    IpcError::operation_failed(failure, message)
}

fn operation_failure(error: &DaemonError) -> (OperationFailure, String) {
    let (mut failure, message) = component_failure(error);
    if let Some(class) = error.failure() {
        failure = failure.with_detail("taxonomy", class.as_str());
    }
    (failure, message)
}

fn component_failure(error: &DaemonError) -> (OperationFailure, String) {
    match error {
        DaemonError::ActivationRefused(refusal) => {
            let kind = if error.category() == ErrorCategory::PermissionDenied {
                OperationErrorKind::PermissionDenied
            } else {
                OperationErrorKind::Unsupported
            };
            let notices = capability_notices(refusal.checks());
            let mut message = format!(
                "{}: the requested theme cannot be activated",
                refusal.code()
            );
            for notice in &notices {
                if notice.status == CapabilityNoticeStatus::Blocking {
                    message.push_str(&format!("; {} ({})", notice.id, notice.reason));
                }
            }
            let mut detail =
                serde_json::json!({"code": refusal.code().as_str(), "notices": notices});
            if refusal
                .blockers()
                .iter()
                .any(|b| !registry::is_registered(&b.capability))
            {
                // Never echo an unregistered, caller-controlled ID.
                detail["registryError"] = Value::from("unknown-capability");
                message.push_str("; unknown capability outside the v1 registry");
            }
            (
                OperationFailure::new(error.code().as_str(), kind).with_detail("refusal", detail),
                message,
            )
        }
        DaemonError::Source(source) => {
            let source_code = source.code().as_str();
            let mut kind = match source_code {
                "GLINT_SOURCE_NOT_FOUND" => OperationErrorKind::NotFound,
                "GLINT_SOURCE_PERMISSION_DENIED" | "GLINT_SOURCE_STAGING_ROOT_INVALID" => {
                    OperationErrorKind::PermissionDenied
                }
                "GLINT_SOURCE_UNSUPPORTED" => OperationErrorKind::Unsupported,
                "GLINT_SOURCE_NOT_A_FILE"
                | "GLINT_SOURCE_NOT_A_DIRECTORY"
                | "GLINT_SOURCE_PACKAGE_REJECTED" => OperationErrorKind::InvalidPackage,
                _ => OperationErrorKind::Failure,
            };
            let mut code = source_code.to_owned();
            let mut details = BTreeMap::new();
            details.insert("sourceCode".to_owned(), Value::from(source_code));
            if let Some(package) = source.package_error() {
                code = package.code().as_str().to_owned();
                kind = if permission_denied(package) {
                    OperationErrorKind::PermissionDenied
                } else {
                    match code.as_str() {
                        "GLINT_PACKAGE_IO" => OperationErrorKind::Failure,
                        "GLINT_PACKAGE_STAGING_ROOT_INVALID" | "GLINT_PACKAGE_STAGING_CONFLICT" => {
                            OperationErrorKind::PermissionDenied
                        }
                        "GLINT_PACKAGE_PATH_TOO_LONG" => OperationErrorKind::Unsupported,
                        _ => OperationErrorKind::InvalidPackage,
                    }
                };
                details.insert("packageCode".to_owned(), Value::from(code.clone()));
                if let Some(manifest) = package.manifest_error() {
                    code = manifest.code().as_str().to_owned();
                    details.insert("manifestCode".to_owned(), Value::from(code.clone()));
                    details.insert("pointer".to_owned(), Value::from(manifest.pointer()));
                }
                if let Some(surface) = package.surface_error() {
                    code = surface.code().as_str().to_owned();
                    details.insert("surfaceCode".to_owned(), Value::from(code.clone()));
                    details.insert("pointer".to_owned(), Value::from(surface.pointer()));
                }
                if let PackageError::InvalidIntegrity(integrity) = package {
                    details.insert("pointer".to_owned(), Value::from(integrity.pointer()));
                }
                if let [first, ..] = package.token_errors() {
                    code = first.code().as_str().to_owned();
                    details.insert("tokenCode".to_owned(), Value::from(code.clone()));
                    details.insert("pointer".to_owned(), Value::from(first.pointer()));
                    details.insert(
                        "tokenProblems".to_owned(),
                        package
                            .token_errors()
                            .iter()
                            .map(|problem| {
                                serde_json::json!({
                                    "code": problem.code().as_str(),
                                    "pointer": problem.pointer(),
                                    "message": problem.message(),
                                })
                            })
                            .collect(),
                    );
                }
            }
            let mut failure = OperationFailure::new(code, kind);
            failure.details = details;
            (failure, without_code(&source.to_string(), source_code))
        }
        DaemonError::Operation(install) => install_failure(install),
        DaemonError::Apply(apply) => {
            let kind = match error.category() {
                ErrorCategory::PermissionDenied => OperationErrorKind::PermissionDenied,
                ErrorCategory::Unsupported => OperationErrorKind::Unsupported,
                _ => OperationErrorKind::Failure,
            };
            let code = apply.code().as_str();
            let mut failure = OperationFailure::new(code, kind);
            if let Some(rollback) = apply.rollback() {
                let not_restored: Vec<Value> = rollback
                    .not_restored
                    .iter()
                    .map(|left| {
                        serde_json::json!({
                            "adapter": left.setting.adapter,
                            "setting": left.setting.setting,
                            "reason": left.reason.as_str(),
                        })
                    })
                    .collect();
                let restored: Vec<String> =
                    rollback.restored.iter().map(ToString::to_string).collect();
                failure = failure
                    .with_detail("rollbackComplete", rollback.is_complete())
                    .with_detail("restored", restored)
                    .with_detail("notRestored", not_restored);
            }
            (failure, without_code(&apply.to_string(), code))
        }
        DaemonError::InvalidRequest(detail) => (
            OperationFailure::new(error.code().as_str(), OperationErrorKind::InvalidRequest),
            detail.clone(),
        ),
        DaemonError::NotAnUpdate(detail) => (
            OperationFailure::new(error.code().as_str(), OperationErrorKind::InvalidRequest),
            detail.clone(),
        ),
        DaemonError::PermissionNotApproved(permissions) => (
            OperationFailure::new(error.code().as_str(), OperationErrorKind::PermissionDenied)
                .with_detail("permissions", permissions.clone()),
            error.to_string(),
        ),
        DaemonError::NoEarlierRelease(_) => (
            OperationFailure::new(error.code().as_str(), OperationErrorKind::NotFound),
            error.to_string(),
        ),
        DaemonError::EngineTooOld(_) | DaemonError::OperationUnsupported(_) => (
            OperationFailure::new(error.code().as_str(), OperationErrorKind::Unsupported),
            error.to_string(),
        ),
        other => (
            OperationFailure::new(other.code().as_str(), OperationErrorKind::Failure),
            other.to_string(),
        ),
    }
}

fn install_failure(error: &InstallError) -> (OperationFailure, String) {
    let install_code = error.code().as_str();
    let kind = match install_code {
        "GLINT_INSTALL_NOT_INSTALLED"
        | "GLINT_INSTALL_PROFILE_NOT_FOUND"
        | "GLINT_INSTALL_NO_PREVIOUS_THEME" => OperationErrorKind::NotFound,
        "GLINT_INSTALL_PROFILE_INVALID"
        | "GLINT_INSTALL_PROFILE_EXISTS"
        | "GLINT_INSTALL_EMBED_REFUSED"
        | "GLINT_INSTALL_AMBIGUOUS"
        | "GLINT_INSTALL_EXPORT_DESTINATION_INVALID" => OperationErrorKind::InvalidRequest,
        _ => match error.category() {
            ErrorCategory::PermissionDenied => OperationErrorKind::PermissionDenied,
            ErrorCategory::Unsupported => OperationErrorKind::Unsupported,
            _ => OperationErrorKind::Failure,
        },
    };
    let mut code = install_code.to_owned();
    let mut failure =
        OperationFailure::new(install_code, kind).with_detail("installCode", install_code);
    if let Some(outcome) = error.identity_outcome() {
        code = outcome.code().to_owned();
        failure = failure.with_detail("identityCode", outcome.code());
    }
    if let Some(package) = error.package_error() {
        code = package.code().as_str().to_owned();
        failure = failure.with_detail("packageCode", package.code().as_str());
    }
    if let Some(storage) = error.storage_error() {
        code = storage.code().as_str().to_owned();
        failure = failure.with_detail("storageCode", storage.code().as_str());
    }
    match error {
        InstallError::Ambiguous { candidates, .. } => {
            failure = failure.with_detail("candidates", candidates.clone());
        }
        InstallError::InUse { profiles, .. } => {
            failure = failure.with_detail("profiles", profiles.clone());
        }
        InstallError::NotRemoved { moved_profiles, .. } => {
            failure = failure.with_detail("movedProfiles", moved_profiles.clone());
        }
        _ => {}
    }
    failure.code = code;
    (failure, without_code(&error.to_string(), install_code))
}

impl CoreError {
    pub(crate) fn ipc(error: &IpcError) -> Self {
        let category = match error.category() {
            glint_ipc::ErrorCategory::Unsupported => ErrorCategory::Unsupported,
            glint_ipc::ErrorCategory::PermissionDenied => ErrorCategory::PermissionDenied,
            glint_ipc::ErrorCategory::Unavailable => ErrorCategory::Unavailable,
            glint_ipc::ErrorCategory::Timeout => ErrorCategory::Timeout,
            _ => ErrorCategory::Failure,
        };
        Self::new(ErrorCode::IpcFailed, None, category, error.message())
            .with_source_code(error.code().as_str())
    }
}

#[cfg(test)]
mod capability_wire_tests {
    use super::*;
    use glint_platform::{Capability, CapabilityService, UnavailableKind, mock::MockAdapter};
    use serde_json::json;

    #[test]
    fn import_advice_and_activation_refusal_expose_only_registered_verdicts() {
        let mut manifest =
            glint_schema::parse_theme_manifest(glint_daemon::BUNDLED_DEFAULT_MANIFEST).unwrap();
        manifest.required_capabilities = vec!["surface.panel".into()];
        manifest.optional_capabilities = vec!["surface.dock".into()];
        let adapter = MockAdapter::new("test")
            .with(Capability::new(
                registry::lookup("surface.panel").unwrap().capability_id(),
                Availability::PermissionRequired,
                glint_platform::IntegrationEffect::GlintOwnedUi,
            ))
            .with(Capability::new(
                registry::lookup("surface.dock").unwrap().capability_id(),
                Availability::unavailable(
                    UnavailableKind::TemporaryUnavailable,
                    "fixture diagnostic",
                )
                .unwrap(),
                glint_platform::IntegrationEffect::GlintOwnedUi,
            ));
        let mut caps = CapabilityService::new(adapter);
        caps.refresh().unwrap();
        let advisory = evaluate_manifest(&manifest, caps.snapshot());
        let expected = json!([
            {"id":"surface.panel","role":"required","status":"blocking","reason":"permission-required"},
            {"id":"surface.dock","role":"optional","status":"disabled","reason":"temporary-unavailable"}
        ]);
        assert_eq!(json!(advisory_notices(&advisory)), expected);
        let refusal = advisory.unwrap_err();
        let error = operation_error(&DaemonError::ActivationRefused(Box::new(refusal)));
        let wire = serde_json::to_vec(&error).unwrap();
        let decoded: IpcError = serde_json::from_slice(&wire).unwrap();
        let failure = decoded.operation().unwrap();
        assert_eq!(failure.kind, OperationErrorKind::PermissionDenied);
        assert_eq!(
            failure.details["refusal"],
            json!({"code":"theme-incompatible","notices":expected})
        );
        assert_eq!(
            decoded.message(),
            "theme-incompatible: the requested theme cannot be activated; surface.panel (permission-required)"
        );
    }
}

#[cfg(test)]
mod failure_tests {
    use glint_installer::{ApplyError, NativeError, NativeErrorKind, SettingRef, Unrestored};
    use glint_installer::{RollbackReport, UnrestoredReason};
    use serde_json::json;

    use super::*;

    fn failure(error: &DaemonError) -> OperationFailure {
        operation_error(error).operation().unwrap().clone()
    }

    #[test]
    fn a_failed_operation_carries_its_taxonomy_class() {
        let in_use = failure(&DaemonError::Operation(InstallError::InUse {
            digest: "d".into(),
            profiles: vec!["default".into()],
        }));
        assert_eq!(in_use.details["taxonomy"], "dependency-conflict");
        let invalid = failure(&DaemonError::InvalidRequest("x".into()));
        assert!(!invalid.details.contains_key("taxonomy"));
    }

    #[test]
    fn an_incomplete_rollback_names_what_is_left() {
        let setting = |name: &str| SettingRef {
            adapter: "windows.theme".into(),
            setting: name.into(),
        };
        let mut rollback = RollbackReport::default();
        rollback.restored.push(setting("accent"));
        rollback.not_restored.push(Unrestored {
            setting: setting("wallpaper"),
            reason: UnrestoredReason::CannotRestore,
        });
        let failure = failure(&DaemonError::Apply(Box::new(
            ApplyError::NativeApplyFailed {
                setting: setting("cursor"),
                error: NativeError::new(NativeErrorKind::Failure, "x"),
                rollback: Box::new(rollback),
            },
        )));
        assert_eq!(failure.code, "GLINT_APPLY_ROLLBACK_INCOMPLETE");
        assert_eq!(failure.details["taxonomy"], "rollback-incomplete");
        assert_eq!(failure.details["rollbackComplete"], false);
        assert_eq!(failure.details["restored"], json!(["windows.theme/accent"]));
        assert_eq!(
            failure.details["notRestored"],
            json!([{
                "adapter": "windows.theme",
                "setting": "wallpaper",
                "reason": "cannot-restore"
            }])
        );
    }

    #[test]
    fn warnings_about_installer_failures_carry_their_class() {
        let ipc = CoreIpc::new();
        for code in [warnings::PENDING_APPLY, warnings::CONFIG_REJECTED] {
            ipc.observe(&LifecycleEvent::Warning {
                stage: BootStage::OpenState,
                code,
                message: "x".into(),
            });
        }
        let (_, snapshot) = ipc.hub().snapshot();
        let classes: Vec<_> = snapshot
            .warnings
            .iter()
            .map(|warning| warning.failure.as_deref())
            .collect();
        assert_eq!(classes, [Some("rollback-incomplete"), None]);
    }
}
