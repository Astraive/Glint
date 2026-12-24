//! The versioned message envelopes (API version 1).
//!
//! Every message is one frame: a 4-byte big-endian length, then that many
//! bytes of UTF-8 JSON (see [`codec`](crate::codec)). A connection starts
//! with the client's [`Hello`] and the server's [`Welcome`] (or an error
//! response, then close). After that the client sends
//! [`RequestEnvelope`]s and the server answers each with exactly one
//! [`ResponseEnvelope`] carrying the same `request_id`, in order.
//!
//! A [`GlintRequest::Subscribe`] turns the connection into a one-way
//! stream: the response carries the current snapshot and its sequence
//! number, and from then on the server only sends [`StreamEvent`]s (ordered
//! deltas, resync snapshots, heartbeats and a final `closed`) and reads
//! nothing more.

use serde::{Deserialize, Serialize};

use crate::error::IpcError;
use crate::operations::{
    ApplyRecoveryReply, ImportOrigin, PermissionListReply, PermissionRevokeReply,
    ProfileChangeReply, ProfileExportReply, ProfileInspectReply, ProfileListReply, ReviewTarget,
    ThemeActivationReply, ThemeExportReply, ThemeImportReply, ThemeListReply, ThemePinReply,
    ThemeRemoveReply, ThemeReviewReply, ThemeUpdateReply, UpdateApproval, UpdatePackage,
};
use crate::snapshot::{
    CapabilitySummary, ConfigSummary, CoreSnapshot, Delta, StateSummary, ThemeSummary,
};

/// The API version this build speaks.
pub const API_VERSION: u32 = 1;

/// The API versions this build supports.
pub const SUPPORTED_VERSIONS: VersionRange = VersionRange {
    min: API_VERSION,
    max: API_VERSION,
};

/// The longest `request_id` accepted.
pub const MAX_REQUEST_ID_LEN: usize = 64;

/// An inclusive range of API versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct VersionRange {
    /// The oldest version.
    pub min: u32,
    /// The newest version.
    pub max: u32,
}

impl VersionRange {
    /// A range.
    pub const fn new(min: u32, max: u32) -> Self {
        Self { min, max }
    }

    /// The newest version in both ranges, if any.
    pub fn negotiate(self, other: VersionRange) -> Option<u32> {
        let high = self.max.min(other.max);
        let low = self.min.max(other.min);
        (low <= high).then_some(high)
    }
}

/// A frame from a client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[non_exhaustive]
pub enum ClientFrame {
    /// The handshake; must be the first frame.
    Hello(Hello),
    /// A request.
    Request(RequestEnvelope),
    /// The client is done; the server closes the connection without an
    /// answer. Lets the server free the connection at once instead of
    /// waiting for the client process to exit.
    Goodbye,
}

/// The client's handshake.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Hello {
    /// The API versions the client speaks.
    pub versions: VersionRange,
    /// The client's name and version, for diagnostics (`glint-cli/0.1.0`).
    pub client: String,
}

impl Hello {
    /// A handshake for `client` speaking `versions`.
    pub fn new(versions: VersionRange, client: impl Into<String>) -> Self {
        Self {
            versions,
            client: client.into(),
        }
    }
}

/// One request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RequestEnvelope {
    /// Chosen by the client (1 to [`MAX_REQUEST_ID_LEN`] printable ASCII
    /// characters) and echoed in the response.
    pub request_id: String,
    /// Must equal the negotiated version.
    pub api_version: u32,
    /// What is asked.
    pub request: GlintRequest,
}

impl RequestEnvelope {
    /// An envelope.
    pub fn new(request_id: impl Into<String>, api_version: u32, request: GlintRequest) -> Self {
        Self {
            request_id: request_id.into(),
            api_version,
            request,
        }
    }
}

/// The typed requests of API version 1: reads of what each daemon stage
/// reported, the subscription, shutdown and the typed theme operations
/// (CLI-006, added to version 1 as new request types, which ADR 0010
/// allows). There is deliberately no generic command, path-taking
/// execution or shell request (threat model B7.3), and `manager-open` names no
/// program; a new operation is a new
/// variant and a protocol change. The path-carrying operations take
/// absolute paths only and never execute anything: `theme-import` and
/// `theme-review` read a package through the strict reader, `theme-export`
/// writes an archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "kebab-case")]
#[non_exhaustive]
pub enum GlintRequest {
    /// Liveness check.
    Ping,
    /// Lifecycle state, daemon status, pid and current sequence number.
    GetStatus,
    /// The whole snapshot and its sequence number.
    GetSnapshot,
    /// What the daemon's `open_state` found.
    GetState,
    /// What the daemon's `resolve_config` produced.
    GetConfig,
    /// What the daemon's `discover_capabilities` found.
    GetCapabilities,
    /// The theme the daemon's `select_theme` chose.
    GetTheme,
    /// The snapshot, then a stream of ordered deltas on this connection.
    Subscribe,
    /// Ask the core to shut down cleanly (the same path as a `shutdown`
    /// line on its control channel).
    Shutdown,
    /// Every installed release and the active profile (read from the
    /// daemon's store).
    ThemeList,
    /// Stage a local `.glint` or theme directory through the strict reader
    /// and install it without activating.
    ThemeImport {
        /// Absolute path of the archive or directory.
        path: String,
        /// Digest of the package the user reviewed (`theme-review`); any
        /// other one is refused.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reviewed: Option<String>,
        /// Where the client downloaded the archive (SRC-005, REG-001), for
        /// its provenance record. The core never downloads anything.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        origin: Option<ImportOrigin>,
    },
    /// What a package is and asks for, before it is installed or used
    /// (MGR-004). Changes nothing and grants nothing.
    ThemeReview(ReviewTarget),
    /// Keep an installed release so that it cannot be removed, or stop
    /// keeping it (INS-009).
    ThemePin {
        /// `ID`, `ID@VERSION` or a digest.
        theme: String,
        /// Whether to keep it.
        pinned: bool,
    },
    /// Activate an installed release (`default`: the bundled theme,
    /// installed or repaired first).
    ThemeUse {
        /// `ID`, `ID@VERSION`, a digest or `default`.
        theme: String,
    },
    /// Remove a release no profile uses.
    ThemeRemove {
        /// `ID`, `ID@VERSION` or a digest.
        theme: String,
        /// Also when profiles use it: they get the bundled default theme
        /// first (INS-009).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        fallback: bool,
    },
    /// Export an installed release as a `.glint` without local data.
    ThemeExport {
        /// `ID`, `ID@VERSION` or a digest.
        theme: String,
        /// Absolute path of the archive to write (replaced if it exists).
        destination: String,
    },
    /// Activate the bundled default theme in the `safe-mode` profile.
    SafeMode,
    /// Roll back an apply that was interrupted (INS-005): restore the native
    /// preferences it changed, as far as possible, and clear its journal.
    RecoverApply,
    /// Every stored profile with its composition and lock (PRF-004).
    ProfileList,
    /// Create a profile without activating it; an existing one is refused.
    ProfileCreate {
        /// The new profile's ID.
        profile: String,
        /// Its base theme: `ID`, `ID@VERSION`, a digest or `default`, which
        /// is also the meaning of an absent one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        theme: Option<String>,
    },
    /// Give one surface of a profile to another theme and lock the profile
    /// again; every other surface stays. The active profile is applied as
    /// one transaction.
    ProfileSetSurface {
        /// The profile's ID.
        profile: String,
        /// The surface ID.
        surface: String,
        /// `ID`, `ID@VERSION`, a digest or `default`; absent gives the
        /// surface back to the profile's base theme.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        theme: Option<String>,
    },
    /// What a profile gives on this computer: every surface and token with
    /// where it comes from (MGR-007). Changes nothing.
    ProfileInspect {
        /// The profile's ID.
        profile: String,
        /// Look at this `profile.json` instead of the stored one, to see what an
        /// edit would do.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        document: Option<serde_json::Value>,
    },
    /// Replace a stored profile and lock it again (MGR-007). The active one is
    /// applied as one transaction.
    ProfileSave {
        /// The revision the edit was made from; another one is refused.
        revision: u64,
        /// The whole new `profile.json`. Its `id` names the profile.
        document: serde_json::Value,
    },
    /// Activate a stored profile.
    ProfileUse {
        /// The profile's ID.
        profile: String,
    },
    /// Open the manager that is installed with this core (COR-012). The
    /// request carries nothing: the core knows the program, and starts it
    /// without arguments.
    ManagerOpen,
    /// Write a profile to a package for somebody else (PRF-006).
    ProfileExport {
        /// The profile's ID.
        profile: String,
        /// Digests of the themes the user agreed to embed.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        embed: Vec<String>,
        /// Absolute path of the package to write; absent only says what it
        /// would be.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        destination: Option<String>,
    },
    /// Go back to the theme that was active before the present one
    /// (CLI-004).
    ThemeRevert,
    /// Replace a theme by a newer release from its own source, or go back to
    /// the one the last update replaced (INS-008). Without `approval` it
    /// changes nothing and says what would change: permissions, what the host
    /// lacks and every surface of every profile that uses the theme.
    ThemeUpdate {
        /// `ID`, `ID@VERSION` or a digest.
        theme: String,
        /// What the client downloaded from the theme's source; absent to go
        /// back. The core never downloads anything.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        package: Option<UpdatePackage>,
        /// The user's answer to what was shown.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        approval: Option<UpdateApproval>,
    },
    /// Every capability granted to an installed release (CLI-004).
    PermissionList,
    /// Take one granted capability back; the theme stays installed.
    PermissionRevoke {
        /// `ID`, `ID@VERSION` or a digest.
        theme: String,
        /// The capability ID.
        capability: String,
        /// The profile it counts in; absent for the one a theme change
        /// applies to now.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
    },
}

impl GlintRequest {
    /// Every request `type` this version knows. Anything else is refused
    /// with `GLINT_IPC_UNKNOWN_REQUEST`.
    pub const TYPES: &'static [&'static str] = &[
        "ping",
        "get-status",
        "get-snapshot",
        "get-state",
        "get-config",
        "get-capabilities",
        "get-theme",
        "subscribe",
        "shutdown",
        "theme-list",
        "theme-import",
        "theme-review",
        "theme-pin",
        "theme-use",
        "theme-remove",
        "theme-export",
        "safe-mode",
        "recover-apply",
        "profile-list",
        "profile-create",
        "profile-set-surface",
        "profile-inspect",
        "profile-save",
        "profile-use",
        "manager-open",
        "profile-export",
        "theme-revert",
        "theme-update",
        "permission-list",
        "permission-revoke",
    ];

    /// The stable `type` name.
    pub const fn type_name(&self) -> &'static str {
        match self {
            GlintRequest::Ping => "ping",
            GlintRequest::GetStatus => "get-status",
            GlintRequest::GetSnapshot => "get-snapshot",
            GlintRequest::GetState => "get-state",
            GlintRequest::GetConfig => "get-config",
            GlintRequest::GetCapabilities => "get-capabilities",
            GlintRequest::GetTheme => "get-theme",
            GlintRequest::Subscribe => "subscribe",
            GlintRequest::Shutdown => "shutdown",
            GlintRequest::ThemeList => "theme-list",
            GlintRequest::ThemeImport { .. } => "theme-import",
            GlintRequest::ThemeReview(_) => "theme-review",
            GlintRequest::ThemePin { .. } => "theme-pin",
            GlintRequest::ThemeUse { .. } => "theme-use",
            GlintRequest::ThemeRemove { .. } => "theme-remove",
            GlintRequest::ThemeExport { .. } => "theme-export",
            GlintRequest::SafeMode => "safe-mode",
            GlintRequest::RecoverApply => "recover-apply",
            GlintRequest::ProfileList => "profile-list",
            GlintRequest::ProfileCreate { .. } => "profile-create",
            GlintRequest::ProfileSetSurface { .. } => "profile-set-surface",
            GlintRequest::ProfileInspect { .. } => "profile-inspect",
            GlintRequest::ProfileSave { .. } => "profile-save",
            GlintRequest::ProfileUse { .. } => "profile-use",
            GlintRequest::ManagerOpen => "manager-open",
            GlintRequest::ProfileExport { .. } => "profile-export",
            GlintRequest::ThemeRevert => "theme-revert",
            GlintRequest::ThemeUpdate { .. } => "theme-update",
            GlintRequest::PermissionList => "permission-list",
            GlintRequest::PermissionRevoke { .. } => "permission-revoke",
        }
    }

    /// True for the theme and manager operations the server hands to
    /// [`Control::operate`](crate::Control::operate).
    pub const fn is_operation(&self) -> bool {
        matches!(
            self,
            GlintRequest::ThemeList
                | GlintRequest::ThemeImport { .. }
                | GlintRequest::ThemeReview(_)
                | GlintRequest::ThemePin { .. }
                | GlintRequest::ThemeUse { .. }
                | GlintRequest::ThemeRemove { .. }
                | GlintRequest::ThemeExport { .. }
                | GlintRequest::SafeMode
                | GlintRequest::RecoverApply
                | GlintRequest::ProfileList
                | GlintRequest::ProfileCreate { .. }
                | GlintRequest::ProfileSetSurface { .. }
                | GlintRequest::ProfileInspect { .. }
                | GlintRequest::ProfileSave { .. }
                | GlintRequest::ProfileUse { .. }
                | GlintRequest::ManagerOpen
                | GlintRequest::ProfileExport { .. }
                | GlintRequest::ThemeRevert
                | GlintRequest::ThemeUpdate { .. }
                | GlintRequest::PermissionList
                | GlintRequest::PermissionRevoke { .. }
        )
    }

    /// True for the operations that change state (everything but
    /// `theme-list`, `theme-review`, `theme-export`, `profile-list`,
    /// `profile-inspect`, `profile-export`, `permission-list` and a
    /// `theme-update` without an approval).
    pub const fn changes_state(&self) -> bool {
        matches!(
            self,
            GlintRequest::ThemeImport { .. }
                | GlintRequest::ThemePin { .. }
                | GlintRequest::ThemeUse { .. }
                | GlintRequest::ThemeRemove { .. }
                | GlintRequest::SafeMode
                | GlintRequest::RecoverApply
                | GlintRequest::ProfileCreate { .. }
                | GlintRequest::ProfileSetSurface { .. }
                | GlintRequest::ProfileSave { .. }
                | GlintRequest::ProfileUse { .. }
                | GlintRequest::ThemeRevert
                | GlintRequest::ThemeUpdate {
                    approval: Some(_),
                    ..
                }
                | GlintRequest::PermissionRevoke { .. }
        )
    }
}

/// A frame from the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[non_exhaustive]
pub enum ServerFrame {
    /// The handshake answer.
    Welcome(Welcome),
    /// The answer to one request, or a connection-level error.
    Response(ResponseEnvelope),
    /// A subscription event.
    Event {
        /// The event.
        event: StreamEvent,
    },
}

/// The server's handshake answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Welcome {
    /// The negotiated version; every request must carry it.
    pub api_version: u32,
    /// The versions the server supports.
    pub supported: VersionRange,
    /// The server's name and version (`glint-daemon/0.0.0`).
    pub server: String,
    /// The largest request frame the server reads.
    pub max_request_bytes: u32,
    /// The largest frame the server sends.
    pub max_response_bytes: u32,
}

impl Welcome {
    /// This build's answer: `api_version` negotiated, the supported range
    /// and frame limits of this crate.
    pub fn new(api_version: u32, server: impl Into<String>) -> Self {
        Self {
            api_version,
            supported: SUPPORTED_VERSIONS,
            server: server.into(),
            max_request_bytes: crate::codec::MAX_REQUEST_BYTES,
            max_response_bytes: crate::codec::MAX_RESPONSE_BYTES,
        }
    }
}

/// The answer to one request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ResponseEnvelope {
    /// The request's ID; `None` when the error concerns the connection or a
    /// frame whose ID could not be read.
    pub request_id: Option<String>,
    /// The connection's API version (the server's newest before the
    /// handshake completes).
    pub api_version: u32,
    /// The result.
    pub result: Outcome,
}

impl ResponseEnvelope {
    /// A successful response.
    pub fn ok(request_id: impl Into<String>, api_version: u32, body: ResponseBody) -> Self {
        Self {
            request_id: Some(request_id.into()),
            api_version,
            result: Outcome::Ok(body),
        }
    }

    /// An error response.
    pub fn error(request_id: Option<String>, api_version: u32, error: IpcError) -> Self {
        Self {
            request_id,
            api_version,
            result: Outcome::Error(error),
        }
    }
}

/// Success or a typed error. Never both, never a fake success.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The request succeeded.
    Ok(ResponseBody),
    /// The request failed.
    Error(IpcError),
}

/// What a successful request returns, one variant per request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "kebab-case")]
#[non_exhaustive]
pub enum ResponseBody {
    /// For [`GlintRequest::Ping`].
    Pong,
    /// For [`GlintRequest::GetStatus`].
    Status(StatusReply),
    /// For [`GlintRequest::GetSnapshot`].
    Snapshot(Box<SnapshotReply>),
    /// For [`GlintRequest::GetState`].
    State(StateSummary),
    /// For [`GlintRequest::GetConfig`].
    Config(ConfigSummary),
    /// For [`GlintRequest::GetCapabilities`].
    Capabilities(CapabilitySummary),
    /// For [`GlintRequest::GetTheme`].
    Theme(Box<ThemeSummary>),
    /// For [`GlintRequest::Subscribe`]: the starting point of the stream.
    Subscribed(Box<SnapshotReply>),
    /// For [`GlintRequest::Shutdown`].
    ShutdownAccepted(ShutdownReply),
    /// For [`GlintRequest::ThemeList`].
    ThemeList(ThemeListReply),
    /// For [`GlintRequest::ThemeImport`].
    ThemeImported(Box<ThemeImportReply>),
    /// For [`GlintRequest::ThemeReview`].
    ThemeReviewed(Box<ThemeReviewReply>),
    /// For [`GlintRequest::ThemePin`].
    ThemePinned(ThemePinReply),
    /// For [`GlintRequest::ThemeUse`], [`GlintRequest::SafeMode`],
    /// [`GlintRequest::ProfileUse`] and [`GlintRequest::ThemeRevert`].
    ThemeActivated(Box<ThemeActivationReply>),
    /// For [`GlintRequest::ThemeRemove`].
    ThemeRemoved(ThemeRemoveReply),
    /// For [`GlintRequest::ThemeExport`].
    ThemeExported(ThemeExportReply),
    /// For [`GlintRequest::RecoverApply`].
    ApplyRecovered(ApplyRecoveryReply),
    /// For [`GlintRequest::ProfileList`].
    ProfileList(ProfileListReply),
    /// For [`GlintRequest::ProfileInspect`].
    ProfileInspected(Box<ProfileInspectReply>),
    /// For [`GlintRequest::ProfileCreate`], [`GlintRequest::ProfileSave`] and
    /// [`GlintRequest::ProfileSetSurface`].
    ProfileChanged(ProfileChangeReply),
    /// For [`GlintRequest::ManagerOpen`].
    ManagerOpened {
        /// The core started it; `false` when the one it started before is
        /// still open.
        started: bool,
    },
    /// For [`GlintRequest::ProfileExport`].
    ProfileExported(ProfileExportReply),
    /// For [`GlintRequest::ThemeUpdate`].
    ThemeUpdated(Box<ThemeUpdateReply>),
    /// For [`GlintRequest::PermissionList`].
    PermissionList(PermissionListReply),
    /// For [`GlintRequest::PermissionRevoke`].
    PermissionRevoked(PermissionRevokeReply),
}

/// The core's status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct StatusReply {
    /// The lifecycle state name.
    pub lifecycle: String,
    /// The daemon service's status.
    pub daemon: String,
    /// The core process's ID.
    pub pid: u32,
    /// The current sequence number.
    pub sequence: u64,
    /// Connections the server refused or gave up on since it started
    /// (COR-009). Absent from a server that does not count them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connections: Option<ConnectionCounts>,
}

impl StatusReply {
    /// A status.
    pub fn new(
        lifecycle: impl Into<String>,
        daemon: impl Into<String>,
        pid: u32,
        sequence: u64,
    ) -> Self {
        Self {
            lifecycle: lifecycle.into(),
            daemon: daemon.into(),
            pid,
            sequence,
            connections: None,
        }
    }

    /// With these connection counts.
    #[must_use]
    pub fn with_connections(mut self, connections: ConnectionCounts) -> Self {
        self.connections = Some(connections);
        self
    }
}

/// How many connections a server refused or gave up on since it started.
/// Counts only: nothing about who connected or what they sent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct ConnectionCounts {
    /// Refused because the server was at its connection limit.
    pub refused_busy: u64,
    /// Refused because the client process was at its own limit.
    pub refused_client_limit: u64,
    /// Refused because the client acted as another user, or the OS did not
    /// say which (it may have died meanwhile).
    pub refused_user: u64,
    /// Dropped because the client stalled inside a frame, stayed silent or
    /// stopped reading.
    pub timed_out: u64,
}

/// A snapshot and the sequence number it reflects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct SnapshotReply {
    /// The last delta applied to `snapshot`. The next delta on a stream
    /// carries `sequence + 1`.
    pub sequence: u64,
    /// The state.
    pub snapshot: CoreSnapshot,
}

impl SnapshotReply {
    /// A reply.
    pub fn new(sequence: u64, snapshot: CoreSnapshot) -> Self {
        Self { sequence, snapshot }
    }
}

/// The answer to a shutdown request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ShutdownReply {
    /// `false` when a shutdown had already been requested (the first reason
    /// is kept).
    pub initiated: bool,
}

/// One event on a subscription stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
#[non_exhaustive]
pub enum StreamEvent {
    /// The next change; `sequence` is always the previous one plus one.
    Delta {
        /// This delta's sequence number.
        sequence: u64,
        /// The change.
        delta: Delta,
    },
    /// A full snapshot replacing the client's: sent when the server dropped
    /// deltas this subscriber was too slow to take.
    Snapshot {
        /// The sequence number it reflects.
        sequence: u64,
        /// Why it was sent (`lagged`).
        reason: String,
        /// The state.
        snapshot: Box<CoreSnapshot>,
    },
    /// Nothing changed for a while; `sequence` is the last one sent. Lets
    /// both sides notice a dead peer.
    Heartbeat {
        /// The last sequence number.
        sequence: u64,
    },
    /// The stream ends (the core is stopping); the server closes the
    /// connection after this.
    Closed {
        /// The last sequence number.
        sequence: u64,
        /// Why (not stable).
        reason: String,
    },
}
