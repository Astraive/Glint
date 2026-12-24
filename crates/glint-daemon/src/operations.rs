//! Typed theme operations on the daemon's installer (CLI-006).
//!
//! While the core runs, the daemon holds the installer lock, so a client
//! (the CLI, the manager) cannot open the store itself. It asks the core
//! over IPC instead, and the core runs the request here, on the only
//! holder of the installer: the single-writer rule holds for every client.
//! Each operation is exactly what the offline CLI does with its own
//! installer (`apps/cli/src/commands/theme.rs`), so both paths produce the
//! same state.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use glint_installer::{
    Activated, ApplyError, BundledTheme, ExportedPackage, Grant, Imported, InstallError,
    InstalledPackage, Installer, NativeAdapter, ProfileExport, Removed, RollbackReport,
    StoredProfile, package_origin, signing_name,
};
use glint_platform::{
    ActivationRefusal, ActivationReport, CapabilitySnapshot, evaluate_manifest, gate_activation,
    registry,
};
use glint_schema::{Author, Platform, Profile, ThemeManifest, parse_theme_manifest};
use glint_sources::{
    LocalSource, PackageSource, RemoteOrigin, StagedPackage, ThemeSource, stage_download,
};
use glint_storage::ActiveTheme;

use crate::daemon::{BUNDLED_DEFAULT_MANIFEST, HEADLESS_ADAPTER, read_manifest};
use crate::error::DaemonError;
use crate::profiles::{self, ProfileView};
use crate::update::{self, UpdateRequest, UpdateReview};

/// The bundled default theme archive, packed from `themes/default` at build
/// time (`build.rs`), for `theme-use default` and `safe-mode`.
pub const BUNDLED_DEFAULT_THEME: BundledTheme = BundledTheme::new(include_bytes!(concat!(
    env!("OUT_DIR"),
    "/default-theme.glint"
)));

/// One theme operation a client asked the core for.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ThemeOperation {
    /// Every installed release and the active profile.
    List,
    /// Stage the archive or directory at `path` (absolute) and install it
    /// without activating.
    Import {
        /// Absolute path of a `.glint` or a theme directory.
        path: PathBuf,
        /// Digest of the package the user reviewed; any other one is
        /// refused.
        reviewed: Option<String>,
        /// Where the client downloaded it, for its provenance record; `None`
        /// for a package of the user's own.
        origin: Option<RemoteOrigin>,
    },
    /// What a package is and asks for, before it is installed or used
    /// (MGR-004). Nothing is installed and no permission is granted.
    Review(ReviewTarget),
    /// Keep an installed release, or stop keeping it (INS-009).
    Pin {
        /// `ID`, `ID@VERSION` or a digest.
        theme: String,
        /// Whether to keep it.
        pinned: bool,
    },
    /// Activate an installed release (`default`: the bundled theme).
    Use {
        /// `ID`, `ID@VERSION`, a digest or `default`.
        theme: String,
    },
    /// Remove a release no profile uses.
    Remove {
        /// `ID`, `ID@VERSION` or a digest.
        theme: String,
        /// Also when profiles use it: they get the bundled default theme
        /// first (INS-009).
        fallback: bool,
    },
    /// Export a release to `destination` (absolute).
    Export {
        /// `ID`, `ID@VERSION` or a digest.
        theme: String,
        /// Absolute path of the archive to write.
        destination: PathBuf,
    },
    /// Activate the bundled default theme in the `safe-mode` profile.
    SafeMode,
    /// Roll back an interrupted apply ([`recover_apply`]).
    RecoverApply,
    /// Every stored profile (PRF-004).
    ProfileList,
    /// Create a profile without activating it.
    ProfileCreate {
        /// Its ID; an existing profile is never replaced.
        profile: String,
        /// Its base theme: `ID`, `ID@VERSION`, a digest or `default`, which
        /// is also what `None` means.
        theme: Option<String>,
    },
    /// Give one surface of a profile to another theme and lock the profile
    /// again. Every other surface stays.
    ProfileSetSurface {
        /// The profile.
        profile: String,
        /// The surface ID.
        surface: String,
        /// `ID`, `ID@VERSION`, a digest or `default`; `None` gives the
        /// surface back to the profile's base theme.
        theme: Option<String>,
    },
    /// What a profile gives, as it is stored or as `edited` (MGR-007). Changes
    /// nothing.
    ProfileInspect {
        /// The profile.
        profile: String,
        /// Look at this version of it instead of the stored one.
        edited: Option<Box<Profile>>,
    },
    /// Replace a stored profile and lock it again (MGR-007).
    ProfileSave {
        /// The whole profile.
        profile: Box<Profile>,
        /// The revision it was made from; another one is refused.
        revision: u64,
    },
    /// Activate a stored profile.
    ProfileUse {
        /// The profile.
        profile: String,
    },
    /// Write a profile to a package for somebody else (PRF-006).
    ProfileExport {
        /// The profile.
        profile: String,
        /// Store digests of the themes the user agreed to embed.
        embed: Vec<String>,
        /// Absolute path of the package to write; `None` only says what it
        /// would be.
        destination: Option<PathBuf>,
    },
    /// Go back to the theme that was active before the present one
    /// (CLI-004).
    Revert,
    /// Replace a theme by a newer release from its source, or go back
    /// (INS-008). Without an approval it only says what would change.
    Update(UpdateRequest),
    /// Every capability granted to an installed release (CLI-004).
    PermissionList,
    /// Take one granted capability back. The theme stays installed.
    PermissionRevoke {
        /// `ID`, `ID@VERSION` or a digest.
        theme: String,
        /// The capability ID.
        capability: String,
        /// The profile it counts in; `None` for the one a theme change
        /// applies to now.
        profile: Option<String>,
    },
}

/// The package to review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewTarget {
    /// The archive or directory at this absolute path.
    Path(PathBuf),
    /// An installed release: `ID`, `ID@VERSION` or a digest.
    Installed(String),
}

/// What a user should know about a package before installing or using it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ThemeReview {
    /// Manifest `id`.
    pub id: String,
    /// Manifest `version`.
    pub version: String,
    /// Display name, in the author's words.
    pub name: String,
    /// Description, in the author's words.
    pub description: Option<String>,
    /// Who the manifest says made it. Nothing verifies this.
    pub author: Author,
    /// License expression.
    pub license: String,
    /// Operating systems the author supports.
    pub platforms: Vec<Platform>,
    /// The surfaces it has, by ID.
    pub surfaces: Vec<String>,
    /// Capabilities it cannot run without.
    pub required: Vec<String>,
    /// Capabilities it uses when it may.
    pub optional: Vec<String>,
    /// Content digest of the archive.
    pub digest: String,
    /// Archive size in bytes.
    pub size: u64,
    /// ADR 0006 origin.
    pub origin: String,
    /// Source kind (`local-archive`, ...).
    pub source_kind: String,
    /// Canonical source location.
    pub source_locator: String,
    /// Signing status (`unsigned` until SEC-005).
    pub signing: String,
    /// The installed release, when this very package is installed.
    pub installed: Option<InstalledPackage>,
    /// The profile a theme change applies to now.
    pub profile_id: String,
    /// Capabilities granted to this release in that profile.
    pub granted: BTreeSet<String>,
    /// What this host offers of the capabilities it declares.
    pub advisory: Result<ActivationReport, ActivationRefusal>,
}

impl ThemeOperation {
    /// A short stable name (`theme-use`, `safe-mode`, ...).
    pub const fn name(&self) -> &'static str {
        match self {
            ThemeOperation::List => "theme-list",
            ThemeOperation::Import { .. } => "theme-import",
            ThemeOperation::Review(_) => "theme-review",
            ThemeOperation::Pin { .. } => "theme-pin",
            ThemeOperation::Use { .. } => "theme-use",
            ThemeOperation::Remove { .. } => "theme-remove",
            ThemeOperation::Export { .. } => "theme-export",
            ThemeOperation::SafeMode => "safe-mode",
            ThemeOperation::RecoverApply => "recover-apply",
            ThemeOperation::ProfileList => "profile-list",
            ThemeOperation::ProfileCreate { .. } => "profile-create",
            ThemeOperation::ProfileSetSurface { .. } => "profile-set-surface",
            ThemeOperation::ProfileInspect { .. } => "profile-inspect",
            ThemeOperation::ProfileSave { .. } => "profile-save",
            ThemeOperation::ProfileUse { .. } => "profile-use",
            ThemeOperation::ProfileExport { .. } => "profile-export",
            ThemeOperation::Revert => "theme-revert",
            ThemeOperation::Update(_) => "theme-update",
            ThemeOperation::PermissionList => "permission-list",
            ThemeOperation::PermissionRevoke { .. } => "permission-revoke",
        }
    }

    /// True when the operation can change the store or the active theme.
    pub const fn changes_state(&self) -> bool {
        matches!(
            self,
            ThemeOperation::Import { .. }
                | ThemeOperation::Pin { .. }
                | ThemeOperation::Use { .. }
                | ThemeOperation::Remove { .. }
                | ThemeOperation::SafeMode
                | ThemeOperation::RecoverApply
                | ThemeOperation::ProfileCreate { .. }
                | ThemeOperation::ProfileSetSurface { .. }
                | ThemeOperation::ProfileSave { .. }
                | ThemeOperation::ProfileUse { .. }
                | ThemeOperation::Revert
                | ThemeOperation::Update(UpdateRequest {
                    approval: Some(_),
                    ..
                })
                | ThemeOperation::PermissionRevoke { .. }
        )
    }
}

/// What a theme operation did.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ThemeOutcome {
    /// For [`ThemeOperation::List`].
    Listed {
        /// Installed releases, each with the profiles that use it.
        packages: Vec<(InstalledPackage, Vec<String>)>,
        /// The active profile.
        active: Option<ActiveTheme>,
    },
    /// For [`ThemeOperation::Import`].
    Imported {
        /// The installed release.
        imported: Imported,
        /// Informational only: import never activates or grants a capability.
        advisory: Result<ActivationReport, ActivationRefusal>,
        /// The active profile (unchanged by an import).
        active: Option<ActiveTheme>,
    },
    /// For [`ThemeOperation::Use`] and [`ThemeOperation::SafeMode`].
    Activated {
        /// The activation.
        activated: Activated,
        /// The exact preflight verdict that authorized the write.
        report: ActivationReport,
        /// Activated in the `safe-mode` profile.
        safe_mode: bool,
    },
    /// For [`ThemeOperation::Review`].
    Reviewed(Box<ThemeReview>),
    /// For [`ThemeOperation::Pin`].
    Pinned {
        /// The release as it is now.
        package: InstalledPackage,
        /// The profiles that use it.
        profiles: Vec<String>,
    },
    /// For [`ThemeOperation::Remove`].
    Removed(Removed),
    /// For [`ThemeOperation::Export`].
    Exported {
        /// The written archive.
        exported: ExportedPackage,
    },
    /// For [`ThemeOperation::RecoverApply`].
    Recovered {
        /// What was restored; `None` when no apply was interrupted.
        rollback: Option<RollbackReport>,
        /// The active profile, which the interrupted apply never changed.
        active: Option<ActiveTheme>,
    },
    /// For [`ThemeOperation::ProfileList`].
    ProfilesListed(Vec<StoredProfile>),
    /// For [`ThemeOperation::ProfileInspect`].
    ProfileInspected(Box<ProfileView>),
    /// For [`ThemeOperation::ProfileCreate`], [`ThemeOperation::ProfileSave`]
    /// and [`ThemeOperation::ProfileSetSurface`].
    ProfileChanged {
        /// The profile as it is stored now.
        profile: Box<StoredProfile>,
        /// Files that could not be written, or that were kept aside.
        warnings: Vec<String>,
    },
    /// For [`ThemeOperation::ProfileExport`].
    ProfileExported(ProfileExport),
    /// For [`ThemeOperation::Update`].
    Updated(Box<UpdateReview>),
    /// For [`ThemeOperation::PermissionList`].
    PermissionsListed(Vec<Grant>),
    /// For [`ThemeOperation::PermissionRevoke`].
    PermissionRevoked {
        /// The release that no longer has it.
        package: Box<InstalledPackage>,
        /// The profile it counted in.
        profile: String,
        /// The registered capability ID.
        capability: &'static str,
        /// Whether it was granted before.
        revoked: bool,
    },
}

/// Accept the recovery startup offers for an interrupted apply (INS-005):
/// restore every native preference it may have changed, as far as `adapters`
/// can, and clear its journal, so that themes can be changed again. `None`
/// when no apply was interrupted.
///
/// # Errors
///
/// [`DaemonError::Apply`] with [`ApplyError::RecoveryIncomplete`] when
/// something could not be restored; its report says what. The journal is
/// cleared then too: nothing here could do better on another try.
/// [`DaemonError::Operation`] when the state database failed; the journal is
/// kept.
pub fn recover_apply(
    installer: &mut Installer,
    adapters: &mut [Box<dyn NativeAdapter>],
) -> Result<Option<RollbackReport>, DaemonError> {
    let rollback = installer
        .recover_apply(adapters)
        .map_err(DaemonError::Operation)?;
    match rollback {
        Some(rollback) if !rollback.is_complete() => Err(DaemonError::Apply(Box::new(
            ApplyError::RecoveryIncomplete {
                rollback: Box::new(rollback),
            },
        ))),
        rollback => Ok(rollback),
    }
}

pub(crate) fn absolute(path: &Path, what: &'static str) -> Result<(), DaemonError> {
    if path.is_absolute() {
        Ok(())
    } else {
        Err(DaemonError::InvalidRequest(format!(
            "{what} must be an absolute path, got {}",
            path.display()
        )))
    }
}

/// Which user-requested activation to perform.
#[derive(Debug, Clone, Copy)]
pub enum ActivationTarget<'a> {
    /// A digest, installed release, or the official default alias.
    Use(&'a str),
    /// Explicitly enter the bundled recovery profile.
    SafeMode,
}

impl ActivationTarget<'_> {
    /// Run offline with no discovered capabilities, never guessed capabilities.
    pub fn offline(
        self,
        installer: &mut Installer,
    ) -> Result<(Activated, ActivationReport), DaemonError> {
        self.activate(installer, &CapabilitySnapshot::empty(HEADLESS_ADAPTER))
    }

    fn activate(
        self,
        installer: &mut Installer,
        snapshot: &CapabilitySnapshot,
    ) -> Result<(Activated, ActivationReport), DaemonError> {
        let installed = match self {
            Self::Use(query)
                if query != glint_installer::DEFAULT_ALIAS
                    && query != glint_installer::DEFAULT_THEME_ID =>
            {
                Some(installer.find(query).map_err(DaemonError::Operation)?)
            }
            _ => None,
        };
        let manifest = match &installed {
            Some(package) => installed_manifest(package)?,
            None => parse_theme_manifest(BUNDLED_DEFAULT_MANIFEST)
                .map_err(|error| DaemonError::DefaultThemeInvalid(error.to_string()))?,
        };
        // No installer mutation (not even installing the bundled default) before
        // the gate passes. No fallback is substituted for the requested release.
        gate_activation(&manifest, snapshot, |report| {
            let activated = match self {
                Self::SafeMode => installer.safe_mode(&BUNDLED_DEFAULT_THEME),
                Self::Use(_) => {
                    let package = match installed {
                        Some(package) => package,
                        None => installer.ensure_bundled(&BUNDLED_DEFAULT_THEME)?,
                    };
                    installer.use_theme(&package.digest)
                }
            }?;
            Ok((activated, report.clone()))
        })
        .map_err(|refusal| DaemonError::ActivationRefused(Box::new(refusal)))?
        .map_err(DaemonError::Operation)
    }

    fn outcome(
        self,
        installer: &mut Installer,
        snapshot: &CapabilitySnapshot,
    ) -> Result<ThemeOutcome, DaemonError> {
        let (activated, report) = self.activate(installer, snapshot)?;
        Ok(ThemeOutcome::Activated {
            activated,
            report,
            safe_mode: matches!(self, Self::SafeMode),
        })
    }
}

/// Read the package at `path` through the strict reader into private staging.
fn stage(installer: &Installer, path: PathBuf) -> Result<StagedPackage, DaemonError> {
    absolute(&path, "the package path")?;
    let source = if path.is_dir() {
        ThemeSource::LocalDirectory { path }
    } else {
        ThemeSource::LocalArchive { path }
    };
    LocalSource::new()
        .stage(&source, &installer.staging_root())
        .map_err(DaemonError::Source)
}

/// Describe a package without installing it. A path is staged and dropped
/// again, so an import has to read it once more: it names the digest it
/// expects ([`ThemeOperation::Import`]).
fn review(
    installer: &Installer,
    snapshot: &CapabilitySnapshot,
    target: ReviewTarget,
) -> Result<ThemeReview, DaemonError> {
    match target {
        ReviewTarget::Path(path) => review_staged(installer, snapshot, &stage(installer, path)?),
        ReviewTarget::Installed(query) => {
            review_installed(installer, snapshot, installer.find(&query)?)
        }
    }
}

pub(crate) fn review_staged(
    installer: &Installer,
    snapshot: &CapabilitySnapshot,
    staged: &StagedPackage,
) -> Result<ThemeReview, DaemonError> {
    let profile_id = installer.target_profile()?;
    let digest = staged.candidate.sha256_hex();
    let provenance = &staged.origin;
    Ok(ThemeReview {
        size: staged.candidate.archive_size,
        origin: package_origin(provenance)?.as_str().to_owned(),
        source_kind: provenance.kind.to_string(),
        source_locator: provenance.locator.clone(),
        signing: signing_name(provenance.signing).to_owned(),
        installed: installer.package(&digest)?,
        granted: installer.granted_capabilities(&profile_id, &digest)?,
        digest,
        profile_id,
        ..declared(&staged.candidate.manifest, snapshot)
    })
}

pub(crate) fn review_installed(
    installer: &Installer,
    snapshot: &CapabilitySnapshot,
    package: InstalledPackage,
) -> Result<ThemeReview, DaemonError> {
    let profile_id = installer.target_profile()?;
    let manifest = installed_manifest(&package)?;
    Ok(ThemeReview {
        digest: package.digest.clone(),
        size: package.archive_size,
        origin: package.origin.clone(),
        source_kind: package.source_kind.clone(),
        source_locator: package.source_locator.clone(),
        signing: package.signing.clone(),
        granted: installer.granted_capabilities(&profile_id, &package.digest)?,
        installed: Some(package),
        profile_id,
        ..declared(&manifest, snapshot)
    })
}

/// What the manifest itself says, with the rest still empty.
fn declared(manifest: &ThemeManifest, snapshot: &CapabilitySnapshot) -> ThemeReview {
    ThemeReview {
        id: manifest.id.clone(),
        version: manifest.version.to_string(),
        name: manifest.name.clone(),
        description: manifest.description.clone(),
        author: manifest.author.clone(),
        license: manifest.license.clone(),
        platforms: manifest.compatibility.platforms.clone(),
        surfaces: manifest.surfaces.keys().cloned().collect(),
        advisory: evaluate_manifest(manifest, snapshot),
        required: manifest.required_capabilities.clone(),
        optional: manifest.optional_capabilities.clone(),
        digest: String::new(),
        size: 0,
        origin: String::new(),
        source_kind: String::new(),
        source_locator: String::new(),
        signing: String::new(),
        installed: None,
        profile_id: String::new(),
        granted: BTreeSet::new(),
    }
}

/// The manifest of an installed release, from its store entry.
pub(crate) fn installed_manifest(package: &InstalledPackage) -> Result<ThemeManifest, DaemonError> {
    let path = package.path.join("glint.json");
    read_manifest(&path).map_err(|source| {
        DaemonError::Operation(if source.kind() == std::io::ErrorKind::InvalidData {
            InstallError::StoreCorrupt {
                digest: package.digest.clone(),
                reason: "unusable installed manifest",
            }
        } else {
            InstallError::Io {
                context: "read installed manifest",
                path,
                source,
            }
        })
    })
}

/// Run on the daemon's installer using its latest discovered capabilities.
pub(crate) fn run(
    installer: &mut Installer,
    snapshot: &CapabilitySnapshot,
    adapters: &mut [Box<dyn NativeAdapter>],
    operation: ThemeOperation,
) -> Result<ThemeOutcome, DaemonError> {
    match operation {
        ThemeOperation::List => {
            let mut packages = Vec::new();
            for package in installer.installed()? {
                let profiles = installer.profiles_using(&package.digest)?;
                packages.push((package, profiles));
            }
            Ok(ThemeOutcome::Listed {
                packages,
                active: installer.active_theme()?,
            })
        }
        ThemeOperation::Review(target) => review(installer, snapshot, target)
            .map(|review| ThemeOutcome::Reviewed(Box::new(review))),
        ThemeOperation::Pin { theme, pinned } => {
            let package = installer.find(&theme)?;
            let package = installer.set_pinned(&package.digest, pinned)?;
            let profiles = installer.profiles_using(&package.digest)?;
            Ok(ThemeOutcome::Pinned { package, profiles })
        }
        ThemeOperation::Import {
            path,
            reviewed,
            origin,
        } => {
            let staged = match origin {
                None => stage(installer, path)?,
                Some(origin) => {
                    absolute(&path, "the package path")?;
                    stage_download(&path, &origin, &installer.staging_root())
                        .map_err(DaemonError::Source)?
                }
            };
            let found = staged.candidate.sha256_hex();
            if let Some(reviewed) = reviewed
                && reviewed != found
            {
                return Err(InstallError::NotAsReviewed { reviewed, found }.into());
            }
            let advisory = evaluate_manifest(&staged.candidate.manifest, snapshot);
            let imported =
                installer.import(staged.candidate, staged.origin, &BUNDLED_DEFAULT_THEME)?;
            Ok(ThemeOutcome::Imported {
                imported,
                advisory,
                active: installer.active_theme()?,
            })
        }
        ThemeOperation::Use { theme } => ActivationTarget::Use(&theme).outcome(installer, snapshot),
        ThemeOperation::Remove { theme, fallback } => {
            let package = installer.find(&theme)?;
            let removed = if fallback {
                installer.remove_with_fallback(&package.digest, &BUNDLED_DEFAULT_THEME)?
            } else {
                installer.remove(&package.digest)?;
                Removed::unused(package)
            };
            Ok(ThemeOutcome::Removed(removed))
        }
        ThemeOperation::Export { theme, destination } => {
            absolute(&destination, "the export destination")?;
            let package = installer.find(&theme)?;
            Ok(ThemeOutcome::Exported {
                exported: installer.export(&package.digest, &destination)?,
            })
        }
        ThemeOperation::SafeMode => ActivationTarget::SafeMode.outcome(installer, snapshot),
        ThemeOperation::RecoverApply => Ok(ThemeOutcome::Recovered {
            rollback: recover_apply(installer, adapters)?,
            active: installer.active_theme()?,
        }),
        ThemeOperation::ProfileList => Ok(ThemeOutcome::ProfilesListed(installer.profiles()?)),
        ThemeOperation::ProfileCreate { profile, theme } => {
            profiles::create(installer, &profile, theme.as_deref())
        }
        ThemeOperation::ProfileSetSurface {
            profile,
            surface,
            theme,
        } => profiles::set_surface(installer, &profile, &surface, theme.as_deref()),
        ThemeOperation::ProfileInspect { profile, edited } => {
            profiles::inspect(installer, snapshot, &profile, edited.map(|edited| *edited))
                .map(|view| ThemeOutcome::ProfileInspected(Box::new(view)))
        }
        ThemeOperation::ProfileSave { profile, revision } => {
            profiles::save(installer, *profile, revision)
        }
        // Needs the shell: the core applies it as a transaction
        // (`ApplyTarget::Stored`).
        ThemeOperation::ProfileUse { .. } => Err(DaemonError::OperationUnsupported("profile-use")),
        ThemeOperation::ProfileExport {
            profile,
            embed,
            destination,
        } => Ok(ThemeOutcome::ProfileExported(installer.export_profile(
            &profile,
            &embed,
            destination.as_deref(),
        )?)),
        ThemeOperation::Revert => Err(DaemonError::OperationUnsupported("theme-revert")),
        ThemeOperation::Update(request) => update::run(installer, snapshot, &request),
        ThemeOperation::PermissionList => Ok(ThemeOutcome::PermissionsListed(installer.grants()?)),
        ThemeOperation::PermissionRevoke {
            theme,
            capability,
            profile,
        } => {
            let capability = registry::lookup(&capability)
                .ok_or_else(|| {
                    DaemonError::InvalidRequest(format!("there is no permission {capability:?}"))
                })?
                .id;
            let package = installer.find(&theme)?;
            let profile = match profile {
                Some(profile) => profile,
                None => installer.target_profile()?,
            };
            if !installer
                .profiles()?
                .iter()
                .any(|stored| stored.profile.id == profile)
            {
                return Err(InstallError::ProfileNotFound(profile).into());
            }
            let revoked = installer.revoke_capability(&profile, &package.digest, capability)?;
            Ok(ThemeOutcome::PermissionRevoked {
                package: Box::new(package),
                profile,
                capability,
                revoked,
            })
        }
    }
}
