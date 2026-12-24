//! The core state a client can read and subscribe to: a [`CoreSnapshot`]
//! and the ordered [`Delta`]s that change it.
//!
//! These are wire types, plain data owned by this crate. `glint-core` maps
//! its lifecycle events and boot reports onto them; nothing here holds a
//! handle into the daemon, so serving a read never touches the state
//! database (the daemon stays the only writer).

use serde::{Deserialize, Serialize};

/// The most warnings a snapshot keeps; older ones are dropped first.
pub const MAX_SNAPSHOT_WARNINGS: usize = 64;

/// Everything a client needs to render the core's current state. A fresh
/// subscriber receives one; a reconnecting client receives the current one,
/// so it never depends on deltas it missed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct CoreSnapshot {
    /// The runtime's lifecycle state name (`ready`, `stopping`,
    /// `starting:open-state`, ...).
    pub lifecycle: String,
    /// The daemon service's status (`created`, `serving`, `stopped`).
    pub daemon: String,
    /// The core process's ID.
    pub pid: u32,
    /// What opening state found, once known.
    pub state: Option<StateSummary>,
    /// The effective configuration, once resolved.
    pub config: Option<ConfigSummary>,
    /// Capability discovery, once done.
    pub capabilities: Option<CapabilitySummary>,
    /// The selected theme, once selected.
    pub theme: Option<ThemeSummary>,
    /// Degraded outcomes, oldest first (at most
    /// [`MAX_SNAPSHOT_WARNINGS`]).
    pub warnings: Vec<WarningInfo>,
    /// Why the core is shutting down, once it is.
    pub shutdown_reason: Option<String>,
}

impl CoreSnapshot {
    /// The snapshot of a core that has not booted yet.
    pub fn new(pid: u32) -> Self {
        Self {
            lifecycle: "created".to_owned(),
            daemon: "created".to_owned(),
            pid,
            state: None,
            config: None,
            capabilities: None,
            theme: None,
            warnings: Vec::new(),
            shutdown_reason: None,
        }
    }

    /// Apply one delta in place. Deltas are total: applying a valid
    /// sequence to the snapshot it started from always yields the server's
    /// snapshot at the last sequence number.
    pub fn apply(&mut self, delta: &Delta) {
        match delta {
            Delta::Lifecycle { state } => self.lifecycle.clone_from(state),
            Delta::Daemon { status } => self.daemon.clone_from(status),
            Delta::Warning { warning } => {
                if warning.surface.is_some() {
                    self.warnings.retain(|old| {
                        (&old.code, &old.surface) != (&warning.code, &warning.surface)
                    });
                }
                if self.warnings.len() >= MAX_SNAPSHOT_WARNINGS {
                    self.warnings.remove(0);
                }
                self.warnings.push(warning.clone());
            }
            Delta::Booted {
                state,
                config,
                capabilities,
                theme,
            } => {
                self.state = Some(state.clone());
                self.config = Some(config.clone());
                self.capabilities = Some(capabilities.clone());
                self.theme = Some(ThemeSummary::clone(theme));
            }
            Delta::ShutdownStarted { reason } => self.shutdown_reason = Some(reason.clone()),
            Delta::ShutdownStep { .. } => {}
            Delta::State { state } => self.state = Some(state.clone()),
            Delta::Capabilities { capabilities } => {
                self.capabilities = Some(capabilities.clone());
            }
            Delta::Theme { theme } => {
                self.theme = Some(ThemeSummary::clone(theme));
                self.warnings.retain(|warning| warning.surface.is_none());
            }
        }
    }
}

/// One change to a [`CoreSnapshot`], carried with a sequence number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
#[non_exhaustive]
pub enum Delta {
    /// The lifecycle state changed.
    Lifecycle {
        /// The new state name.
        state: String,
    },
    /// The daemon service's status changed.
    Daemon {
        /// The new status.
        status: String,
    },
    /// A degraded outcome was reported.
    Warning {
        /// The warning.
        warning: WarningInfo,
    },
    /// Boot finished: the reports of every daemon stage.
    Booted {
        /// What opening state found.
        state: StateSummary,
        /// The effective configuration.
        config: ConfigSummary,
        /// Capability discovery.
        capabilities: CapabilitySummary,
        /// The selected theme.
        theme: Box<ThemeSummary>,
    },
    /// The host's capabilities changed after boot (CAP-007).
    Capabilities {
        /// What the adapter reports now.
        capabilities: CapabilitySummary,
    },
    /// Shutdown began.
    ShutdownStarted {
        /// Why (`requested`, `control-channel-closed`, ...).
        reason: String,
    },
    /// A shutdown step finished. Progress only; the snapshot does not
    /// change.
    ShutdownStep {
        /// The step (`close-shell`, `flush-state`, `release-instance`).
        stage: String,
        /// A one-line summary (not stable).
        summary: String,
    },
    /// A theme operation changed the store (CLI-006): the new state
    /// summary.
    State {
        /// What the store holds now.
        state: StateSummary,
    },
    /// A theme operation changed the selected theme (CLI-006).
    Theme {
        /// The newly selected theme.
        theme: Box<ThemeSummary>,
    },
}

/// A degraded outcome (`GLINT_CORE_WARN_*`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct WarningInfo {
    /// The boot stage that found it.
    pub stage: String,
    /// The stable warning code.
    pub code: String,
    /// Detail (not stable).
    pub message: String,
    /// Its class in the installer error taxonomy (INS-006), when it is
    /// about an installer failure. Older v1 cores omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
    /// The surface of the presented theme that it is about (RND-004). A
    /// snapshot keeps the newest warning with this code about this surface, and
    /// none once another theme is presented. Older v1 cores omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
}

impl WarningInfo {
    /// A warning.
    pub fn new(
        stage: impl Into<String>,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            stage: stage.into(),
            code: code.into(),
            message: message.into(),
            failure: None,
            surface: None,
        }
    }

    /// About this surface of the presented theme.
    #[must_use]
    pub fn about(mut self, surface: impl Into<String>) -> Self {
        self.surface = Some(surface.into());
        self
    }

    /// With this class.
    #[must_use]
    pub fn with_failure(mut self, failure: Option<impl ToString>) -> Self {
        self.failure = failure.map(|failure| failure.to_string());
        self
    }
}

/// What the daemon's `open_state` found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct StateSummary {
    /// The database schema version.
    pub schema_version: u32,
    /// Installed packages.
    pub installed_packages: u64,
    /// Whether the database was quarantined and recreated.
    pub database_recovered: bool,
}

impl StateSummary {
    /// A summary.
    pub fn new(schema_version: u32, installed_packages: u64, database_recovered: bool) -> Self {
        Self {
            schema_version,
            installed_packages,
            database_recovered,
        }
    }
}

/// What the daemon's `resolve_config` produced. Paths are left out: they
/// identify the user and no client needs them to render state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ConfigSummary {
    /// `absent`, `applied` or `rejected`.
    pub user_config: String,
    /// The number of merge diagnostics.
    pub diagnostics: u64,
    /// `shell.use_default_fallback`.
    pub use_default_fallback: bool,
    /// The settings in effect that the manager shows (MGR-009). Older v1
    /// cores omit them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<Box<SettingsSummary>>,
}

/// Settings in effect: the bundled defaults with the user's changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsSummary {
    /// `app.startup`: `user-session` or `manual`.
    pub startup: String,
    /// `registry.auto_sync`.
    pub auto_sync: bool,
    /// `registry.cache_ttl`, in seconds.
    pub cache_ttl_seconds: u64,
    /// The configured theme registries, by name.
    pub sources: Vec<SourceSummary>,
}

/// One configured theme registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceSummary {
    /// Its name in the configuration.
    pub name: String,
    /// Its `https` address, which never holds credentials.
    pub url: String,
    /// The branch it reads; absent for the repository's default one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// It is the one unnamed themes come from.
    pub default: bool,
}

impl ConfigSummary {
    /// A summary.
    pub fn new(
        user_config: impl Into<String>,
        diagnostics: u64,
        use_default_fallback: bool,
    ) -> Self {
        Self {
            user_config: user_config.into(),
            diagnostics,
            use_default_fallback,
            settings: None,
        }
    }
}

/// What the daemon's `discover_capabilities` found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct CapabilitySummary {
    /// The adapter's name.
    pub adapter: String,
    /// The snapshot generation.
    pub generation: u64,
    /// Advertised capabilities.
    pub advertised: u64,
    /// Usable capabilities.
    pub usable: u64,
    /// The discovery error's stable code, if discovery failed.
    pub discovery_error: Option<String>,
    /// Every advertised capability with its state (MGR-009). Older v1 cores
    /// omit it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<CapabilityState>,
}

/// What the host offers of one capability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityState {
    /// The registered capability ID.
    pub id: String,
    /// `supported`, `read-only`, `experimental` or the stable code that makes
    /// it unusable, such as `permission-required`.
    pub state: String,
}

impl CapabilitySummary {
    /// A summary.
    pub fn new(
        adapter: impl Into<String>,
        generation: u64,
        advertised: u64,
        usable: u64,
        discovery_error: Option<String>,
    ) -> Self {
        Self {
            adapter: adapter.into(),
            generation,
            advertised,
            usable,
            discovery_error,
            states: Vec::new(),
        }
    }
}

/// The theme the daemon selected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ThemeSummary {
    /// Manifest `id`.
    pub theme_id: String,
    /// Manifest `version`.
    pub version: String,
    /// `installed` or `bundled-default`.
    pub origin: String,
    /// The active profile, for an installed theme.
    pub profile_id: Option<String>,
    /// The profile revision, for an installed theme.
    pub revision: Option<u64>,
    /// The release digest, for an installed theme.
    pub digest: Option<String>,
    /// Why the bundled default was chosen (`no-active-theme`, ...).
    pub fallback_reason: Option<String>,
    /// The reason's class in the installer error taxonomy (INS-006), when
    /// it is an installer failure. Older v1 cores omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
    /// Presented surface IDs, in manifest order.
    pub surfaces: Vec<String>,
    /// Surface IDs left out because a capability is unusable.
    pub skipped: Vec<String>,
    /// Why each surface is what it is (PRF-003), by surface ID. Older v1
    /// cores omit it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resolution: Vec<SurfaceResolution>,
}

/// One surface's resolution diagnostics (PRF-003), with the fields of
/// "Resolution diagnostics" in `docs/architecture/profile-format.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct SurfaceResolution {
    /// Surface ID.
    pub surface: String,
    /// The base or default release that supplies it when no override does,
    /// `id@version`.
    pub source: Option<String>,
    /// The override release the profile names for it, `id@version`.
    #[serde(rename = "override")]
    pub override_theme: Option<String>,
    /// The host mechanism (`headless`, `windows.appbar`, ...).
    pub host: String,
    /// The state of its required capability: `supported`, `read-only`,
    /// `experimental` or the code that makes it unusable.
    pub capability: String,
    /// What the release that supplies it may ask permission for.
    pub permissions: Vec<SurfacePermission>,
    /// Set when it does not come from the release the profile asked for.
    pub fallback: Option<SurfaceFallback>,
}

impl SurfaceResolution {
    /// A surface without permissions or a fallback.
    pub fn new(
        surface: impl Into<String>,
        source: Option<String>,
        override_theme: Option<String>,
        host: impl Into<String>,
        capability: impl Into<String>,
    ) -> Self {
        Self {
            surface: surface.into(),
            source,
            override_theme,
            host: host.into(),
            capability: capability.into(),
            permissions: Vec::new(),
            fallback: None,
        }
    }

    /// With these declared permissions.
    #[must_use]
    pub fn with_permissions(mut self, permissions: Vec<SurfacePermission>) -> Self {
        self.permissions = permissions;
        self
    }

    /// With this fallback.
    #[must_use]
    pub fn with_fallback(mut self, fallback: Option<SurfaceFallback>) -> Self {
        self.fallback = fallback;
        self
    }
}

/// A capability a release declares, and whether the user granted it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurfacePermission {
    /// Capability ID.
    pub id: String,
    /// Granted to exactly this release in the active profile.
    pub granted: bool,
}

/// Why a surface fell back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurfaceFallback {
    /// The release that could not be used, `id@version`.
    pub from: String,
    /// Stable reason (`missing`, `corrupt`, `digest-mismatch`, ...).
    pub reason: String,
    /// The release used instead; `None` when the surface is not shown.
    pub to: Option<String>,
}

impl ThemeSummary {
    /// The bundled default theme, chosen for `fallback_reason`.
    pub fn bundled(
        theme_id: impl Into<String>,
        version: impl Into<String>,
        fallback_reason: impl Into<String>,
    ) -> Self {
        Self {
            theme_id: theme_id.into(),
            version: version.into(),
            origin: "bundled-default".to_owned(),
            profile_id: None,
            revision: None,
            digest: None,
            fallback_reason: Some(fallback_reason.into()),
            failure: None,
            surfaces: Vec::new(),
            skipped: Vec::new(),
            resolution: Vec::new(),
        }
    }

    /// An installed theme from the active profile.
    pub fn installed(
        theme_id: impl Into<String>,
        version: impl Into<String>,
        profile_id: impl Into<String>,
        revision: u64,
        digest: impl Into<String>,
    ) -> Self {
        Self {
            theme_id: theme_id.into(),
            version: version.into(),
            origin: "installed".to_owned(),
            profile_id: Some(profile_id.into()),
            revision: Some(revision),
            digest: Some(digest.into()),
            fallback_reason: None,
            failure: None,
            surfaces: Vec::new(),
            skipped: Vec::new(),
            resolution: Vec::new(),
        }
    }

    /// With this class.
    #[must_use]
    pub fn with_failure(mut self, failure: Option<impl ToString>) -> Self {
        self.failure = failure.map(|failure| failure.to_string());
        self
    }

    /// With these per-surface diagnostics.
    #[must_use]
    pub fn with_resolution(mut self, resolution: Vec<SurfaceResolution>) -> Self {
        self.resolution = resolution;
        self
    }

    /// With these presented and skipped surface IDs.
    #[must_use]
    pub fn with_surfaces(mut self, surfaces: Vec<String>, skipped: Vec<String>) -> Self {
        self.surfaces = surfaces;
        self.skipped = skipped;
        self
    }
}
