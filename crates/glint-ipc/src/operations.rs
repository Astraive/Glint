//! Typed theme operations (CLI-006): the wire types of the state-changing
//! requests `theme-import`, `theme-use`, `theme-remove`, `safe-mode`,
//! `recover-apply` and the store reads `theme-list` and `theme-export`, and
//! of the profile requests `profile-*` (PRF-004).
//!
//! These are additive API version 1 request types (ADR 0010, evolution):
//! a server without them answers `GLINT_IPC_UNKNOWN_REQUEST`, one whose
//! host does not perform operations `GLINT_IPC_OPERATION_UNSUPPORTED`. The
//! server never touches state itself: it hands each request to the host's
//! [`Control::operate`](crate::Control::operate), and the core runs it on
//! the daemon, the only holder of the installer, so the single-writer rule
//! holds for every client (CLI, manager).
//!
//! A failed operation is an [`IpcError`](crate::IpcError) with code
//! `GLINT_IPC_OPERATION_FAILED` and an [`OperationFailure`] carrying the
//! component's own stable code (`GLINT_INSTALL_*`, `GLINT_PACKAGE_*`, ...)
//! and an [`OperationErrorKind`]; never a success body.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::snapshot::SurfaceResolution;

/// One installed release, as `theme-list` and the operation replies report
/// it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PackageInfo {
    /// Manifest `id`.
    pub id: String,
    /// Manifest `version`.
    pub version: String,
    /// Content digest (lowercase hex SHA-256 of the archive).
    pub digest: String,
    /// ADR 0006 origin (`local`, `registry:<url>`, ...).
    pub origin: String,
    /// Source kind recorded at install (`local-archive`, ...).
    pub source_kind: String,
    /// Canonical source location recorded at install.
    pub source_locator: String,
    /// The commit of a theme from Git, in lowercase hexadecimal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// Archive size in bytes.
    pub size: u64,
    /// Unix time of installation.
    pub installed_at: i64,
    /// Whether this is the bundled default theme.
    pub bundled: bool,
    /// The user keeps this release: it cannot be removed (INS-009).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// The profiles that use it, for `theme-list` and `theme-pin`; removal
    /// needs a fallback while there is one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<String>,
    /// The version that the last update to it replaced, while a `theme-update`
    /// can go back to it (INS-008).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_from: Option<String>,
}

impl PackageInfo {
    /// With the version that the last update to it replaced.
    #[must_use]
    pub fn with_updated_from(mut self, version: Option<String>) -> Self {
        self.updated_from = version;
        self
    }

    /// With whether the user keeps it and which profiles use it.
    #[must_use]
    pub fn with_use(mut self, pinned: bool, profiles: Vec<String>) -> Self {
        self.pinned = pinned;
        self.profiles = profiles;
        self
    }

    /// With the commit it was read from.
    #[must_use]
    pub fn with_commit(mut self, commit: Option<String>) -> Self {
        self.commit = commit;
        self
    }

    /// A package description.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: impl Into<String>,
        version: impl Into<String>,
        digest: impl Into<String>,
        origin: impl Into<String>,
        source_kind: impl Into<String>,
        source_locator: impl Into<String>,
        size: u64,
        installed_at: i64,
        bundled: bool,
    ) -> Self {
        Self {
            id: id.into(),
            version: version.into(),
            digest: digest.into(),
            origin: origin.into(),
            source_kind: source_kind.into(),
            source_locator: source_locator.into(),
            commit: None,
            size,
            installed_at,
            bundled,
            pinned: false,
            profiles: Vec::new(),
            updated_from: None,
        }
    }
}

/// The active profile and the release its base theme uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ActiveInfo {
    /// The active profile.
    pub profile_id: String,
    /// The base theme's digest.
    pub digest: String,
    /// The profile revision.
    pub revision: u64,
}

impl ActiveInfo {
    /// An active profile.
    pub fn new(profile_id: impl Into<String>, digest: impl Into<String>, revision: u64) -> Self {
        Self {
            profile_id: profile_id.into(),
            digest: digest.into(),
            revision,
        }
    }
}

/// The answer to `theme-list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ThemeListReply {
    /// Every installed release, sorted by ID, version and digest.
    pub packages: Vec<PackageInfo>,
    /// The active profile, if any.
    pub active: Option<ActiveInfo>,
}

impl ThemeListReply {
    /// A reply.
    pub fn new(packages: Vec<PackageInfo>, active: Option<ActiveInfo>) -> Self {
        Self { packages, active }
    }
}

/// Where a package that the client downloaded came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ImportOrigin {
    /// A direct link.
    ArtifactUrl {
        /// The `https` URL.
        url: String,
    },
    /// An entry of a registry.
    Registry {
        /// The registry's name on this computer.
        name: String,
        /// The registry's `https` URL.
        url: String,
    },
    /// A directory of a Git repository.
    Git {
        /// The repository's `https` URL.
        url: String,
        /// The branch, tag or commit that was asked for.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
        /// The directory; without one it is the root.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subpath: Option<String>,
        /// The commit that was read.
        commit: String,
    },
}

/// The answer to `theme-import`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ThemeImportReply {
    /// The installed release.
    pub package: PackageInfo,
    /// The release was installed already and intact; nothing changed.
    pub already_installed: bool,
    /// Advisory only. Older v1 replies omit this field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capability_notices: Vec<CapabilityNotice>,
    /// The active profile after the import (imports never activate).
    pub active: Option<ActiveInfo>,
}

impl ThemeImportReply {
    /// A reply.
    pub fn new(package: PackageInfo, already_installed: bool, active: Option<ActiveInfo>) -> Self {
        Self {
            package,
            already_installed,
            capability_notices: Vec::new(),
            active,
        }
    }
}

/// The manifest role, not a permission grant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CapabilityNoticeRole {
    /// Required by the theme.
    Required,
    /// Optional for the theme.
    Optional,
}

impl CapabilityNoticeRole {
    /// The wire and human-facing name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Required => "required",
            Self::Optional => "optional",
        }
    }
}

/// Action a client should take for a degraded capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CapabilityNoticeStatus {
    /// This requirement prevents activation, not import.
    Blocking,
    /// The optional control is disabled.
    Disabled,
    /// The control is read-only or experimental.
    Limited,
    /// A declared fallback provides the capability.
    Fallback,
}

impl CapabilityNoticeStatus {
    /// The stable user-facing status.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Blocking => "blocking",
            Self::Disabled => "disabled",
            Self::Limited => "limited",
            Self::Fallback => "fallback",
        }
    }
}

/// One degraded capability from the activation preflight (CAP-003).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityNotice {
    /// Manifest capability ID.
    pub id: String,
    /// Required or optional in the manifest.
    pub role: CapabilityNoticeRole,
    /// What the client should present.
    pub status: CapabilityNoticeStatus,
    /// Stable error code, availability limit or fallback capability ID.
    pub reason: String,
}

/// The answer to `theme-use` and `safe-mode`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ThemeActivationReply {
    /// The release that is now the active base theme.
    pub package: PackageInfo,
    /// The new active profile.
    pub active: ActiveInfo,
    /// What was active before, if anything.
    pub previous: Option<ActiveInfo>,
    /// Activated in the `safe-mode` profile.
    pub safe_mode: bool,
    /// Non-available capabilities; absent on replies from older servers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capability_notices: Vec<CapabilityNotice>,
    /// Files of the committed activation that could not be written, or that
    /// were kept aside; absent on replies from older servers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl ThemeActivationReply {
    /// A reply.
    pub fn new(
        package: PackageInfo,
        active: ActiveInfo,
        previous: Option<ActiveInfo>,
        safe_mode: bool,
    ) -> Self {
        Self {
            package,
            active,
            previous,
            safe_mode,
            capability_notices: Vec::new(),
            warnings: Vec::new(),
        }
    }
}

/// The answer to `recover-apply` (INS-005). A recovery that could not restore
/// everything is an error (`GLINT_APPLY_ROLLBACK_INCOMPLETE`) that names what
/// is left, never this reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ApplyRecoveryReply {
    /// False when no apply was interrupted, so there was nothing to do.
    pub recovered: bool,
    /// The native preferences put back, as `adapter/setting`.
    pub restored: Vec<String>,
    /// The active profile, which the interrupted apply never changed.
    pub active: Option<ActiveInfo>,
}

impl ApplyRecoveryReply {
    /// A reply.
    pub fn new(recovered: bool, restored: Vec<String>, active: Option<ActiveInfo>) -> Self {
        Self {
            recovered,
            restored,
            active,
        }
    }
}

/// The answer to `theme-remove`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ThemeRemoveReply {
    /// Manifest `id`.
    pub id: String,
    /// Manifest `version`.
    pub version: String,
    /// The removed release's digest.
    pub digest: String,
    /// Profiles that no longer use it (INS-009): the default theme is their
    /// base theme now, or a surface went back to the base theme they have.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moved_profiles: Vec<String>,
    /// Profile files that could not be written, or that were kept aside.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl ThemeRemoveReply {
    /// A reply.
    pub fn new(
        id: impl Into<String>,
        version: impl Into<String>,
        digest: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            version: version.into(),
            digest: digest.into(),
            moved_profiles: Vec::new(),
            warnings: Vec::new(),
        }
    }

    /// With the profiles that no longer use it, and what to know about their
    /// files.
    #[must_use]
    pub fn with_fallback(mut self, moved_profiles: Vec<String>, warnings: Vec<String>) -> Self {
        self.moved_profiles = moved_profiles;
        self.warnings = warnings;
        self
    }
}

/// A theme a profile names, at its exact version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileTheme {
    /// Manifest `id`.
    pub id: String,
    /// Manifest `version`.
    pub version: String,
}

/// A release a profile is locked to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedTheme {
    /// Manifest `id`.
    pub id: String,
    /// Manifest `version`.
    pub version: String,
    /// Content digest.
    pub digest: String,
}

/// One stored profile (PRF-004).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ProfileInfo {
    /// The profile's ID.
    pub id: String,
    /// Its display name.
    pub name: String,
    /// Whether it is the active one.
    pub active: bool,
    /// Counts its changes.
    pub revision: u64,
    /// The theme every surface comes from that has none of its own; `null`
    /// for the bundled default theme.
    pub base_theme: Option<ProfileTheme>,
    /// The surfaces that come from another theme, by surface ID.
    pub surfaces: BTreeMap<String, ProfileTheme>,
    /// The exact releases it is locked to.
    pub locked: Vec<LockedTheme>,
}

impl ProfileInfo {
    /// A profile without a composition yet.
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        active: bool,
        revision: u64,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            active,
            revision,
            base_theme: None,
            surfaces: BTreeMap::new(),
            locked: Vec::new(),
        }
    }
}

/// The answer to `profile-list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ProfileListReply {
    /// Every stored profile, ordered by ID.
    pub profiles: Vec<ProfileInfo>,
}

impl ProfileListReply {
    /// A reply.
    pub fn new(profiles: Vec<ProfileInfo>) -> Self {
        Self { profiles }
    }
}

/// The answer to `profile-inspect` (MGR-007).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ProfileInspectReply {
    /// The profile, with the locks it has or would get.
    pub profile: ProfileInfo,
    /// Its `profile.json`, to edit and send back.
    pub document: serde_json::Value,
    /// The resolved plan: every token, surface and the wallpaper with the layer
    /// that won, and the resolver's findings
    /// (`docs/architecture/profile-format.md`).
    pub plan: serde_json::Value,
    /// Per-surface diagnostics (PRF-003).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resolution: Vec<SurfaceResolution>,
    /// The surfaces of every theme it names, by `id@version`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub offered: BTreeMap<String, Vec<String>>,
}

impl ProfileInspectReply {
    /// A reply without diagnostics.
    pub fn new(profile: ProfileInfo, document: serde_json::Value, plan: serde_json::Value) -> Self {
        Self {
            profile,
            document,
            plan,
            resolution: Vec::new(),
            offered: BTreeMap::new(),
        }
    }
}

/// The answer to `profile-create`, `profile-save` and `profile-set-surface`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ProfileChangeReply {
    /// The profile as it is stored now.
    pub profile: ProfileInfo,
    /// Profile files that could not be written, or that were kept aside.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl ProfileChangeReply {
    /// A reply.
    pub fn new(profile: ProfileInfo, warnings: Vec<String>) -> Self {
        Self { profile, warnings }
    }
}

/// A capability granted to one release in one profile (CLI-004).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantInfo {
    /// The profile it counts in.
    pub profile_id: String,
    /// The theme's manifest `id`.
    pub id: String,
    /// Its manifest `version`.
    pub version: String,
    /// The release's content digest.
    pub digest: String,
    /// The registered capability ID.
    pub capability: String,
}

/// The answer to `permission-list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PermissionListReply {
    /// Every grant, ordered by profile, theme and capability.
    pub grants: Vec<GrantInfo>,
}

impl PermissionListReply {
    /// A reply.
    pub fn new(grants: Vec<GrantInfo>) -> Self {
        Self { grants }
    }
}

/// A theme of an exported profile (PRF-006).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ProfileExportTheme {
    /// The release.
    pub theme: LockedTheme,
    /// The license its manifest names.
    pub license: String,
    /// Whether that license lets it be embedded.
    pub redistributable: bool,
    /// It is the default theme, which is part of Glint.
    pub bundled: bool,
    /// The package has a full copy of it.
    pub embedded: bool,
}

impl ProfileExportTheme {
    /// A theme.
    pub fn new(
        theme: LockedTheme,
        license: impl Into<String>,
        redistributable: bool,
        bundled: bool,
        embedded: bool,
    ) -> Self {
        Self {
            theme,
            license: license.into(),
            redistributable,
            bundled,
            embedded,
        }
    }
}

/// The package `profile-export` wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ProfileExportArchive {
    /// Where it is (the absolute destination asked for).
    pub path: String,
    /// Its lowercase hex SHA-256.
    pub digest: String,
    /// Its size in bytes.
    pub size: u64,
}

impl ProfileExportArchive {
    /// An archive.
    pub fn new(path: impl Into<String>, digest: impl Into<String>, size: u64) -> Self {
        Self {
            path: path.into(),
            digest: digest.into(),
            size,
        }
    }
}

/// The answer to `profile-export`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ProfileExportReply {
    /// The profile's ID.
    pub profile: String,
    /// Every theme it uses.
    pub themes: Vec<ProfileExportTheme>,
    /// JSON Pointers of the values of `profile.json` that were left out.
    pub removed: Vec<String>,
    /// The package; absent when nothing was to be written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive: Option<ProfileExportArchive>,
}

impl ProfileExportReply {
    /// A reply.
    pub fn new(
        profile: impl Into<String>,
        themes: Vec<ProfileExportTheme>,
        removed: Vec<String>,
        archive: Option<ProfileExportArchive>,
    ) -> Self {
        Self {
            profile: profile.into(),
            themes,
            removed,
            archive,
        }
    }
}

/// The answer to `permission-revoke`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PermissionRevokeReply {
    /// What is not granted any more.
    pub grant: GrantInfo,
    /// False when it was not granted before either.
    pub revoked: bool,
}

impl PermissionRevokeReply {
    /// A reply.
    pub fn new(grant: GrantInfo, revoked: bool) -> Self {
        Self { grant, revoked }
    }
}

/// The answer to `theme-pin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ThemePinReply {
    /// The release as it is now.
    pub package: PackageInfo,
}

impl ThemePinReply {
    /// A reply.
    pub fn new(package: PackageInfo) -> Self {
        Self { package }
    }
}

/// What `theme-review` looks at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReviewTarget {
    /// A package that is not installed: the absolute path of an archive or
    /// a theme directory.
    Path(String),
    /// An installed release: `ID`, `ID@VERSION` or a digest.
    Theme(String),
}

/// Who a manifest says made the theme. Nothing verifies this.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Publisher {
    /// Name.
    pub name: String,
    /// Contact e-mail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// Home page; never opened by Glint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// One permission a theme declares.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionInfo {
    /// Capability ID of the v1 registry.
    pub id: String,
    /// Required or optional in the manifest.
    pub role: CapabilityNoticeRole,
    /// `read`, `write` or `present`.
    pub access: String,
    /// `low`, `moderate` or `high`.
    pub sensitivity: String,
    /// True when using it changes a setting of the operating system.
    pub os_setting: bool,
    /// What a theme needs it for. Glint's own text from the capability
    /// registry, never the author's.
    pub reason: String,
    /// The user granted it to this exact release in the reviewed profile.
    pub granted: bool,
}

/// The answer to `theme-review`: everything a user should know before
/// installing or using a theme (MGR-004).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeReviewReply {
    /// The surfaces it has, by ID. Older v1 cores omit them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub surfaces: Vec<String>,
    /// Manifest `id`.
    pub id: String,
    /// Manifest `version`.
    pub version: String,
    /// Display name.
    pub name: String,
    /// Description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Who the manifest says made it.
    pub publisher: Publisher,
    /// License expression.
    pub license: String,
    /// Content digest; `theme-import` takes it as `reviewed`.
    pub digest: String,
    /// Archive size in bytes.
    pub size: u64,
    /// ADR 0006 origin.
    pub origin: String,
    /// Source kind (`local-archive`, ...).
    pub source_kind: String,
    /// Canonical source location.
    pub source_locator: String,
    /// `unsigned`, or `unknown`. No signature is verified before SEC-005.
    pub signing: String,
    /// Operating systems the author supports: `windows`, `linux`, `macos`.
    pub platforms: Vec<String>,
    /// The operating system the core runs on.
    pub host: String,
    /// Every declared permission, required ones first.
    pub permissions: Vec<PermissionInfo>,
    /// What the host does not offer of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capability_notices: Vec<CapabilityNotice>,
    /// The profile a theme change applies to now; `granted` is about it.
    pub profile_id: String,
    /// This very package is installed.
    pub installed: bool,
}

/// The package of a `theme-update`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdatePackage {
    /// Absolute path of the downloaded archive.
    pub path: String,
    /// Where it came from: the source of the installed theme, or the update is
    /// refused.
    pub origin: ImportOrigin,
}

/// The user's answer to what a `theme-update` without one said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateApproval {
    /// Digest of the release that was shown ([`ThemeUpdateReply::to`]); any
    /// other one is refused.
    pub digest: String,
    /// What the release may have, out of `added`, `kept` and `restored`. Without
    /// every one of `added` the update is refused.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permissions: Vec<String>,
}

/// One surface before and after a `theme-update`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurfaceChange {
    /// The surface ID.
    pub surface: String,
    /// The release that supplies it now, `id@version`.
    pub before: Option<String>,
    /// The release that would supply it; absent when nothing does.
    pub after: Option<String>,
    /// `unchanged`, `updated`, `replaced` (the theme no longer has it, so
    /// another one supplies it), `added` or `removed`.
    pub effect: String,
    /// Its place or size changes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub moved: bool,
    /// The capability this host lacks, when it would not be shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<String>,
}

/// One profile in a `theme-update`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileUpdate {
    /// The profile's ID.
    pub id: String,
    /// It is the active one.
    pub active: bool,
    /// Its surfaces, ordered by ID.
    pub surfaces: Vec<SurfaceChange>,
}

/// The answer to `theme-update`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeUpdateReply {
    /// The installed release that is replaced. It stays installed.
    pub from: ThemeReviewReply,
    /// The release that takes its place.
    pub to: ThemeReviewReply,
    /// Permissions that need the user's approval: `to` asks for them and
    /// `from` did not, or did not require them.
    pub added: Vec<String>,
    /// Permissions it no longer asks for.
    pub removed: Vec<String>,
    /// Permissions the user allowed `from` that `to` asks for too, and on the
    /// way back was allowed too.
    pub kept: Vec<String>,
    /// On the way back: permissions `to` was allowed and `from` never asked
    /// for. Those that are not approved stay off; once applied, those that are
    /// allowed again.
    pub restored: Vec<String>,
    /// Every profile that uses `from`.
    pub profiles: Vec<ProfileUpdate>,
    /// False when this only said what would change.
    pub applied: bool,
    /// Profile files that could not be written, or that were kept aside.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// The answer to `theme-export`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ThemeExportReply {
    /// Manifest `id`.
    pub id: String,
    /// Manifest `version`.
    pub version: String,
    /// The exported release's digest.
    pub installed_digest: String,
    /// Where the archive was written (the absolute destination asked for).
    pub path: String,
    /// Lowercase hex SHA-256 of the written archive.
    pub digest: String,
    /// Its size in bytes.
    pub size: u64,
    /// Files in it.
    pub files: u64,
}

impl ThemeExportReply {
    /// A reply.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: impl Into<String>,
        version: impl Into<String>,
        installed_digest: impl Into<String>,
        path: impl Into<String>,
        digest: impl Into<String>,
        size: u64,
        files: u64,
    ) -> Self {
        Self {
            id: id.into(),
            version: version.into(),
            installed_digest: installed_digest.into(),
            path: path.into(),
            digest: digest.into(),
            size,
            files,
        }
    }

    /// True when the export is byte-identical to the installed archive.
    pub fn is_canonical(&self) -> bool {
        self.digest == self.installed_digest
    }
}

/// What kind of failure an operation hit. Clients map it to their own
/// classes (the CLI to its exit codes) without parsing component codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum OperationErrorKind {
    /// A named theme, file or directory does not exist.
    NotFound,
    /// The request's arguments are unusable (an ambiguous theme ID, a
    /// relative path, an export destination that is a directory).
    InvalidRequest,
    /// A package or manifest failed validation.
    InvalidPackage,
    /// The OS refused access.
    PermissionDenied,
    /// The operation is not supported here.
    Unsupported,
    /// Anything else (a release in use, an identity conflict, I/O).
    Failure,
}

impl OperationErrorKind {
    /// A stable kebab-case name.
    pub const fn as_str(self) -> &'static str {
        match self {
            OperationErrorKind::NotFound => "not-found",
            OperationErrorKind::InvalidRequest => "invalid-request",
            OperationErrorKind::InvalidPackage => "invalid-package",
            OperationErrorKind::PermissionDenied => "permission-denied",
            OperationErrorKind::Unsupported => "unsupported",
            OperationErrorKind::Failure => "failure",
        }
    }
}

impl fmt::Display for OperationErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why an operation failed: the component's most specific stable code, its
/// kind and machine-readable context (the code chain, candidates, the
/// profiles using a release, a JSON Pointer).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct OperationFailure {
    /// The most specific stable code (`GLINT_INSTALL_*`,
    /// `GLINT_IDENTITY_*`, `GLINT_PACKAGE_*`, `GLINT_MANIFEST_*`,
    /// `GLINT_SOURCE_*`, `GLINT_STORAGE_*`, `GLINT_DAEMON_*`).
    pub code: String,
    /// The failure class.
    pub kind: OperationErrorKind,
    /// Context: `taxonomy` (the class in the installer error taxonomy,
    /// INS-006), `installCode`, `packageCode`, `sourceCode`, `candidates`,
    /// `profiles`, `pointer`, ...
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub details: BTreeMap<String, serde_json::Value>,
}

impl OperationFailure {
    /// A failure without details.
    pub fn new(code: impl Into<String>, kind: OperationErrorKind) -> Self {
        Self {
            code: code.into(),
            kind,
            details: BTreeMap::new(),
        }
    }

    /// Add one detail.
    #[must_use]
    pub fn with_detail(
        mut self,
        key: impl Into<String>,
        value: impl Into<serde_json::Value>,
    ) -> Self {
        self.details.insert(key.into(), value.into());
        self
    }
}
