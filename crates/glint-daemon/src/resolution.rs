//! Selecting what to present: the active profile, its lock and the installed
//! releases through the composition resolver (COR-005, COR-011, PRF-003).
//!
//! Every release the profile names is verified against its content address
//! before anything of it is used. A release that is missing, tampered with,
//! refused by the capability gate or not the pinned one is unavailable to
//! the resolver, which falls back per surface to the base theme and then to
//! the bundled default theme. Nothing here changes state, and every failure
//! ends in the bundled default theme with a reason.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glint_installer::{
    InstallError, InstalledPackage, Installer, ProfileState, StoredProfile, store_digest,
};
use glint_platform::{
    ActivationRefusal, Availability, CapabilityError, CapabilityErrorCode, CapabilityId,
    CapabilitySnapshot, evaluate_manifest, registry,
};
use glint_profiles::{
    Diagnostic, HostEnvironment, HostFacts, LockedThemes, ResolvedPlan, SurfaceReport,
    SurfaceStatus, ThemeInput, ThemeLookup, ThemeProvider, ThemeSet, Unavailable,
    WORKSPACES_CAPABILITY, check_lock, generate_lock, inspect, resolve,
};
use glint_schema::{
    MAX_TOKENS_BYTES, PackageKey, PackageKind, PackageOrigin, PackageRelease, Profile, ProfileLock,
    Sha256Digest, ThemeManifest, ThemeRef, TokenFile, parse_theme_manifest, parse_tokens,
};
use glint_storage::ActiveTheme;
use glint_surfaces::{
    PlacementKind, PolicyRefusal, SurfaceContent, SurfaceGrants, SurfacePlacement, check_surface,
    parse_surface_id,
};

use crate::contents;
use crate::daemon::{BUNDLED_DEFAULT_MANIFEST, read_bounded, read_manifest};
use crate::error::DaemonError;
use crate::operations::BUNDLED_DEFAULT_THEME;
use crate::profiles::ProfileView;
use crate::service::{FallbackReason, SkippedSurface, ThemeOrigin, ThemeSelection};

/// The bundled default theme's tokens, embedded like its manifest.
const BUNDLED_DEFAULT_TOKENS: &str = include_str!("../../../themes/default/theme/tokens.json");

/// Code of the warning for a token file that does not parse.
const TOKENS_INVALID: &str = "GLINT_DAEMON_WARN_TOKENS_INVALID";

/// Something about the active profile the user should know: a profile file
/// that was not used, or drift between profile, lock and installed releases.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ProfileWarning {
    /// Stable code (`GLINT_PROFILE_*`, `GLINT_LOCK_*`, `GLINT_DAEMON_WARN_*`).
    pub code: &'static str,
    /// Human-readable detail (not stable).
    pub message: String,
}

/// One pin a migration would change.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct LockChange {
    /// The theme.
    pub key: PackageKey,
    /// The release the lock pins now.
    pub pinned: Option<PackageRelease>,
    /// The installed release it would pin.
    pub installed: Option<PackageRelease>,
}

/// An offer to lock the profile to what is installed now. Glint never does
/// this by itself: until the user activates the profile again, the pinned
/// releases stay the only ones used.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct LockMigration {
    /// The profile.
    pub profile_id: String,
    /// What would change, ordered by theme.
    pub changes: Vec<LockChange>,
}

/// How the selected profile resolved.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct ProfileResolution {
    /// One report per surface, shown or not, ordered by surface ID.
    pub surfaces: Vec<SurfaceReport>,
    /// The resolver's findings.
    pub diagnostics: Vec<Diagnostic>,
    /// Profile file and lock findings.
    pub warnings: Vec<ProfileWarning>,
    /// Set when the lock drifted and the installed releases could replace
    /// the pinned ones.
    pub migration: Option<LockMigration>,
}

/// A profile to resolve, active or about to be.
pub(crate) struct Candidate {
    pub(crate) state: ProfileState,
    pub(crate) revision: u64,
}

/// A selection and the hard capability refusals behind its fallbacks.
pub(crate) struct Resolved {
    pub(crate) selection: ThemeSelection,
    /// The gate's verdict per named theme that requires something the host
    /// cannot offer: the base theme first, then overrides by surface.
    pub(crate) refusals: Vec<ActivationRefusal>,
}

/// Select what the active profile presents, or the bundled default theme
/// with the reason.
pub(crate) fn select_active(
    installer: &Installer,
    snapshot: &CapabilitySnapshot,
) -> Result<ThemeSelection, DaemonError> {
    let unusable = |error: InstallError| FallbackReason::ProfileUnusable {
        detail: error.to_string(),
    };
    let candidate = match installer.active_theme() {
        Ok(None) => Err(FallbackReason::NoActiveTheme),
        Ok(Some(active)) => active_candidate(installer, &active),
        Err(error) => Err(unusable(error)),
    };
    let reason = match candidate {
        Err(reason) => reason,
        Ok(candidate) => match select(installer, snapshot, &candidate) {
            Ok(resolved) => return Ok(resolved.selection),
            Err(DaemonError::State(error)) => unusable(error),
            Err(error) => return Err(error),
        },
    };
    bundled_default(snapshot, reason)
}

fn active_candidate(
    installer: &Installer,
    active: &ActiveTheme,
) -> Result<Candidate, FallbackReason> {
    match installer.profile_state(&active.profile_id) {
        Ok(Some(state)) => Ok(Candidate {
            state,
            revision: active.revision,
        }),
        // Opening the installer gives every active profile whose base
        // release is indexed its documents.
        Ok(None) => Err(match installer.package(&active.package_digest) {
            Ok(None) => FallbackReason::NotInstalled {
                digest: active.package_digest.clone(),
            },
            Ok(Some(_)) => FallbackReason::ProfileUnusable {
                detail: format!("{:?} has no profile document", active.profile_id),
            },
            Err(error) => FallbackReason::ProfileUnusable {
                detail: error.to_string(),
            },
        }),
        Err(error) => Err(FallbackReason::ProfileUnusable {
            detail: error.to_string(),
        }),
    }
}

/// The bundled default theme alone.
pub(crate) fn bundled_default(
    snapshot: &CapabilitySnapshot,
    reason: FallbackReason,
) -> Result<ThemeSelection, DaemonError> {
    let default_theme = default_input()?;
    let profile = Profile::new("default", "Default")
        .map_err(|error| DaemonError::DefaultThemeInvalid(error.to_string()))?;
    let plan = resolve(
        &profile,
        &ThemeSet::new(),
        &default_theme,
        &environment(snapshot),
    );
    let facts = Facts {
        snapshot,
        contents: contents::collect(&plan, &default_theme, None, &BTreeMap::new())?,
        grants: BTreeMap::new(),
    };
    let resolution = ProfileResolution {
        surfaces: inspect(&profile, &plan, &facts),
        diagnostics: plan.diagnostics.clone(),
        ..ProfileResolution::default()
    };
    selection(
        ThemeOrigin::BundledDefault { reason },
        &default_theme.manifest,
        &plan,
        &facts,
        resolution,
    )
}

/// A package that is staged but not installed, to resolve a profile with it.
pub(crate) struct Staged {
    pub(crate) release: PackageRelease,
    /// Its extracted tree.
    pub(crate) root: PathBuf,
}

/// Resolve a profile through `lock` only to look at the plan (PRF-007). Nothing
/// is presented and nothing changes. `staged` counts as installed.
pub(crate) fn look(
    installer: &Installer,
    snapshot: &CapabilitySnapshot,
    profile: &Profile,
    lock: &ProfileLock,
    staged: Option<&Staged>,
) -> Result<ResolvedPlan, DaemonError> {
    let themes = Themes::load(installer, snapshot, profile, staged)?;
    Ok(resolve(
        profile,
        &LockedThemes::new(lock, &themes.set),
        &default_input()?,
        &environment(snapshot),
    ))
}

/// Resolve `candidate` through its lock.
pub(crate) fn select(
    installer: &Installer,
    snapshot: &CapabilitySnapshot,
    candidate: &Candidate,
) -> Result<Resolved, DaemonError> {
    let ProfileState { profile, lock, .. } = &candidate.state;
    let default_theme = default_input()?;
    let themes = Themes::load(installer, snapshot, profile, None)?;
    let locked = LockedThemes::new(lock, &themes.set);
    let plan = resolve(profile, &locked, &default_theme, &environment(snapshot));

    let mut warnings: Vec<ProfileWarning> = candidate
        .state
        .notices
        .iter()
        .map(|notice| ProfileWarning {
            code: notice.code.as_str(),
            message: notice.message.clone(),
        })
        .collect();
    let releases = installer.releases()?;
    let report = check_lock(profile, lock, &releases);
    warnings.extend(report.problems.iter().map(|problem| ProfileWarning {
        code: problem.code.as_str(),
        message: format!("{} (at {})", problem.message, problem.pointer),
    }));
    warnings.extend(report.drift.iter().map(|issue| ProfileWarning {
        code: issue.code.as_str(),
        message: format!("{} (at {})", issue.message, issue.pointer),
    }));
    warnings.extend(themes.warnings);

    let installed = (installer, &themes.set);
    let facts = Facts::of(installed, snapshot, profile, &plan, &default_theme)?;
    let resolution = ProfileResolution {
        surfaces: inspect(profile, &plan, &facts),
        diagnostics: plan.diagnostics.clone(),
        warnings,
        migration: if report.is_clean() {
            None
        } else {
            migration(profile, lock, &releases)
        },
    };

    let base = base_origin(installer, candidate, &locked, &themes.failures)?;
    let (origin, manifest) = match &base {
        Ok((origin, Some(input))) => (origin.clone(), &input.manifest),
        Ok((origin, None)) => (origin.clone(), &default_theme.manifest),
        Err(reason) => (
            ThemeOrigin::BundledDefault {
                reason: reason.clone(),
            },
            &default_theme.manifest,
        ),
    };
    Ok(Resolved {
        selection: selection(origin, manifest, &plan, &facts, resolution)?,
        refusals: themes.refusals,
    })
}

/// What `state`, the version of `stored` to look at, gives on this computer.
/// The active profile resolves the same way ([`select`]).
pub(crate) fn view(
    installer: &Installer,
    snapshot: &CapabilitySnapshot,
    stored: StoredProfile,
    state: ProfileState,
) -> Result<ProfileView, DaemonError> {
    let ProfileState { profile, lock, .. } = state;
    let default_theme = default_input()?;
    let themes = Themes::load(installer, snapshot, &profile, None)?;
    let locked = LockedThemes::new(&lock, &themes.set);
    let plan = resolve(&profile, &locked, &default_theme, &environment(snapshot));
    let installed = (installer, &themes.set);
    let facts = Facts::of(installed, snapshot, &profile, &plan, &default_theme)?;
    let mut offered = BTreeMap::new();
    let surfaces = |input: &ThemeInput| input.manifest.surfaces.keys().cloned().collect();
    offered.insert(default_theme.label(), surfaces(&default_theme));
    for (_, theme) in profile.theme_refs() {
        if let ThemeLookup::Available(input) = locked.lookup(theme) {
            offered.insert(input.label(), surfaces(input));
        }
    }
    let mut shown = stored;
    shown.locked.clone_from(&lock.packages);
    let surfaces = inspect(&profile, &plan, &facts);
    shown.profile = profile;
    Ok(ProfileView {
        profile: shown,
        plan,
        surfaces,
        offered,
    })
}

type Base<'a> = Result<(ThemeOrigin, Option<&'a ThemeInput>), FallbackReason>;

/// Where the profile's own theme comes from, or why the bundled default
/// stands in for it. A profile without a base theme uses the installed copy
/// of the default theme.
fn base_origin<'a, P: ThemeProvider + ?Sized>(
    installer: &Installer,
    candidate: &Candidate,
    locked: &'a LockedThemes<'_, P>,
    failures: &BTreeMap<String, FallbackReason>,
) -> Result<Base<'a>, DaemonError> {
    let ProfileState { profile, lock, .. } = &candidate.state;
    let origin = |package: InstalledPackage| ThemeOrigin::Installed {
        profile_id: profile.id.clone(),
        digest: package.digest,
        revision: candidate.revision,
        root: package.path,
    };
    let Some(base) = &profile.base_theme else {
        let digest = BUNDLED_DEFAULT_THEME.digest();
        return Ok(
            match (installer.package(&digest)?, installer.verify(&digest)) {
                (Some(package), Ok(())) => Ok((origin(package), None)),
                (None, _) => Err(FallbackReason::NotInstalled { digest }),
                (Some(_), Err(error)) => Err(unverified(digest, error)),
            },
        );
    };
    let pinned = lock
        .find(&base.key)
        .map(|release| store_digest(&release.digest).to_owned());
    Ok(match locked.lookup(base) {
        ThemeLookup::Available(input) => {
            let digest = store_digest(&input.release.digest);
            match installer.package(digest)? {
                Some(package) => Ok((origin(package), Some(input))),
                None => Err(FallbackReason::NotInstalled {
                    digest: digest.to_owned(),
                }),
            }
        }
        ThemeLookup::Unavailable(Unavailable::Missing) => Err(match pinned {
            Some(digest) => FallbackReason::NotInstalled { digest },
            None => FallbackReason::LockDrift {
                detail: format!("{} is neither installed nor pinned", label(base)),
            },
        }),
        ThemeLookup::Unavailable(
            reason @ (Unavailable::Corrupt { .. } | Unavailable::Refused { .. }),
        ) => Err(failures.get(&label(base)).cloned().unwrap_or_else(|| {
            FallbackReason::ProfileUnusable {
                detail: format!("{}: {reason}", label(base)),
            }
        })),
        ThemeLookup::Unavailable(reason) => Err(FallbackReason::LockDrift {
            detail: format!("{}: {reason}", label(base)),
        }),
        _ => Err(FallbackReason::ProfileUnusable {
            detail: format!("{} cannot be looked up", label(base)),
        }),
    })
}

/// Why a release that failed [`Installer::verify`] is not used.
fn unverified(digest: String, error: InstallError) -> FallbackReason {
    match error {
        InstallError::StoreCorrupt { reason, .. } => FallbackReason::IntegrityFailed {
            digest,
            detail: reason.to_owned(),
        },
        other => FallbackReason::Unreadable {
            digest,
            detail: other.to_string(),
        },
    }
}

fn label(theme: &ThemeRef) -> String {
    format!("{}@{}", theme.key.id(), theme.version)
}

fn selection(
    origin: ThemeOrigin,
    manifest: &ThemeManifest,
    plan: &glint_profiles::ResolvedPlan,
    facts: &Facts<'_>,
    resolution: ProfileResolution,
) -> Result<ThemeSelection, DaemonError> {
    let snapshot = facts.snapshot;
    let own = BUNDLED_DEFAULT_THEME.digest();
    // A base theme the gate refuses never gets here, so a refusal can only
    // be the bundled default theme's.
    let activation = evaluate_manifest(manifest, snapshot)
        .map_err(|refusal| DaemonError::DefaultThemeInvalid(refusal.to_string()))?;
    let mut surfaces = Vec::new();
    let mut skipped = Vec::new();
    let mut grants = BTreeMap::new();
    let mut places = BTreeMap::new();
    let mut contents = BTreeMap::new();
    for surface in plan.surfaces.values() {
        let digest = store_digest(&surface.theme.digest);
        // The default theme fills in what the user's theme does not have. Where
        // the system cannot show that, nothing of the user's theme is missing.
        let filler = digest == own
            && surface.fallback.is_none()
            && !matches!(origin, ThemeOrigin::BundledDefault { .. });
        let allowed = if digest == own {
            SurfaceGrants::ALL
        } else {
            facts
                .grants
                .get(digest)
                .map_or_else(SurfaceGrants::default, |consented| {
                    SurfaceGrants::from_consent(&surface.definition.kind, consented)
                })
        };
        let blocker = match &surface.status {
            SurfaceStatus::Active => None,
            SurfaceStatus::Blocked { capability } => surface
                .definition
                .capabilities
                .required
                .iter()
                .find(|id| id.as_str() == capability),
            _ => surface.definition.capabilities.required.first(),
        };
        // A host that says it has no desktop layer cannot show it either.
        let desktop_layer = (surface.definition.placement.kind == PlacementKind::Desktop)
            .then(|| capability("host.desktop-layer"))
            .flatten()
            .filter(|id| snapshot.get(id).is_some());
        let blocker = blocker.or(desktop_layer.as_ref());
        match blocker.and_then(|id| snapshot.require(id).err().map(|error| (id, error))) {
            // The shell refuses it too. Leaving it out here lets the rest of the
            // theme work, and says what is missing.
            None => match check_surface(&surface.definition, allowed, true) {
                Err(PolicyRefusal::NeedsConsent(id)) => {
                    if let Some(capability) = capability(&id) {
                        skipped.push(SkippedSurface {
                            id: surface.id.clone(),
                            error: CapabilityError::new(
                                CapabilityErrorCode::PermissionDenied,
                                Some(capability.clone()),
                                "you have not allowed this theme to use it",
                            ),
                            capability,
                        });
                    }
                }
                _ => {
                    grants.insert(surface.id.clone(), allowed);
                    if let Some(content) = facts.contents.get(digest) {
                        contents.insert(surface.id.clone(), content.clone());
                    }
                    // Every place of it has room for the user's text size.
                    let needs = snapshot.accessibility();
                    let grown = |place: &SurfacePlacement| place.with_room(|px| needs.room(px));
                    let mut definition = surface.definition.clone();
                    definition.placement = grown(&definition.placement);
                    if !surface.monitors.is_empty() || !surface.workspaces.is_empty() {
                        let mut own = surface.places();
                        for place in own.monitors.values_mut().chain(own.workspaces.values_mut()) {
                            place.placement = place.placement.as_ref().map(grown);
                        }
                        places.insert(surface.id.clone(), own);
                    }
                    surfaces.push(definition);
                }
            },
            Some(_) if filler => {}
            Some((capability, error)) => skipped.push(SkippedSurface {
                id: surface.id.clone(),
                capability: capability.clone(),
                error,
            }),
        }
    }
    Ok(ThemeSelection {
        origin,
        theme_id: manifest.id.clone(),
        version: manifest.version.to_string(),
        activation,
        surfaces,
        grants,
        places,
        contents,
        skipped,
        resolution,
    })
}

/// What re-locking `profile` to the installed releases would change, when
/// every theme it names is installed.
fn migration(
    profile: &Profile,
    lock: &ProfileLock,
    releases: &[PackageRelease],
) -> Option<LockMigration> {
    let proposed = generate_lock(profile, releases).ok()?;
    let changes = lock_changes(lock, &proposed);
    (!changes.is_empty()).then(|| LockMigration {
        profile_id: profile.id.clone(),
        changes,
    })
}

/// The pins that differ between two locks, ordered by theme.
pub(crate) fn lock_changes(from: &ProfileLock, to: &ProfileLock) -> Vec<LockChange> {
    let keys: BTreeSet<&PackageKey> = from
        .packages
        .iter()
        .chain(&to.packages)
        .map(|release| &release.key)
        .collect();
    keys.into_iter()
        .filter(|key| from.find(key) != to.find(key))
        .map(|key| LockChange {
            key: key.clone(),
            pinned: from.find(key).cloned(),
            installed: to.find(key).cloned(),
        })
        .collect()
}

/// The bundled default theme as resolver input.
fn default_input() -> Result<ThemeInput, DaemonError> {
    let defect = |detail: String| DaemonError::DefaultThemeInvalid(detail);
    let manifest = parse_theme_manifest(BUNDLED_DEFAULT_MANIFEST)
        .map_err(|error| defect(error.to_string()))?;
    let tokens = parse_tokens(BUNDLED_DEFAULT_TOKENS).map_err(|error| defect(error.to_string()))?;
    let key = PackageKey::new(PackageKind::Theme, &manifest.id)
        .map_err(|error| defect(error.message().to_owned()))?;
    let digest = Sha256Digest::parse(&format!("sha256:{}", BUNDLED_DEFAULT_THEME.digest()))
        .map_err(|error| defect(error.message().to_owned()))?;
    let release = PackageRelease::new(
        key,
        PackageOrigin::local(),
        manifest.version.clone(),
        digest,
    );
    ThemeInput::new(release, manifest, Some(tokens)).map_err(|error| defect(error.to_string()))
}

/// The capability snapshot as host restrictions: every surface capability
/// that is not usable now, and what the user needs to see the desktop.
fn environment(snapshot: &CapabilitySnapshot) -> HostEnvironment {
    registry::registered_ids()
        .filter(|id| id.starts_with("surface.") || *id == WORKSPACES_CAPABILITY)
        .filter(|id| capability(id).is_none_or(|id| !snapshot.availability(&id).is_usable()))
        .fold(
            HostEnvironment::new().with_accessibility(snapshot.accessibility()),
            |host, id| host.with_unusable_capability(id),
        )
}

fn capability(id: &str) -> Option<CapabilityId> {
    registry::lookup(id).map(|spec| spec.capability_id())
}

/// Host facts for the per-surface reports.
struct Facts<'a> {
    snapshot: &'a CapabilitySnapshot,
    /// Granted capabilities by store digest.
    grants: BTreeMap<String, BTreeSet<String>>,
    /// The releases that supply surfaces, by store digest.
    contents: BTreeMap<String, Arc<SurfaceContent>>,
}

impl<'a> Facts<'a> {
    fn of(
        installed: (&Installer, &ThemeSet),
        snapshot: &'a CapabilitySnapshot,
        profile: &Profile,
        plan: &glint_profiles::ResolvedPlan,
        default_theme: &ThemeInput,
    ) -> Result<Self, DaemonError> {
        let mut grants = BTreeMap::new();
        for surface in plan.surfaces.values() {
            let digest = store_digest(&surface.theme.digest);
            if !grants.contains_key(digest) {
                let granted = installed.0.granted_capabilities(&profile.id, digest)?;
                grants.insert(digest.to_owned(), granted);
            }
        }
        Ok(Self {
            snapshot,
            contents: contents::collect(plan, default_theme, Some(installed), &grants)?,
            grants,
        })
    }
}

impl HostFacts for Facts<'_> {
    fn host(&self, id: &str) -> String {
        let adapter = self.snapshot.adapter();
        capability(id)
            .and_then(|id| self.snapshot.get(&id))
            .and_then(|capability| capability.scope.as_deref())
            .map_or_else(|| adapter.to_owned(), |scope| format!("{adapter}.{scope}"))
    }

    fn capability(&self, id: &str) -> String {
        let Some(id) = capability(id) else {
            return "unknown-capability".to_owned();
        };
        match self.snapshot.availability(&id) {
            Availability::Supported => "supported",
            Availability::ReadOnly => "read-only",
            Availability::Experimental => "experimental",
            Availability::PermissionRequired => "permission-required",
            Availability::Unavailable { reason } => reason.kind().code().as_str(),
            _ => "unknown-capability",
        }
        .to_owned()
    }

    fn is_granted(&self, release: &PackageRelease, capability: &str) -> bool {
        self.grants
            .get(store_digest(&release.digest))
            .is_some_and(|granted| granted.contains(capability))
    }
}

/// The releases a profile names, loaded from the store.
#[derive(Default)]
struct Themes {
    set: ThemeSet,
    /// Why a release cannot be used, by `id@version`.
    failures: BTreeMap<String, FallbackReason>,
    refusals: Vec<ActivationRefusal>,
    warnings: Vec<ProfileWarning>,
}

impl Themes {
    fn load(
        installer: &Installer,
        snapshot: &CapabilitySnapshot,
        profile: &Profile,
        staged: Option<&Staged>,
    ) -> Result<Self, DaemonError> {
        let mut themes = Self::default();
        let installed = installer.installed()?;
        let mut seen = BTreeSet::new();
        for (_, theme) in profile.theme_refs() {
            if !seen.insert(label(theme)) {
                continue;
            }
            let named = |release: &PackageRelease| {
                release.key == theme.key && release.version == theme.version
            };
            if let Some(staged) = staged.filter(|staged| named(&staged.release)) {
                // The reader accepted it a moment ago.
                themes.add(
                    snapshot,
                    profile,
                    theme,
                    &staged.root,
                    staged.release.clone(),
                );
                continue;
            }
            let Some((package, release)) = installed
                .iter()
                .find_map(|package| Some((package, package.release().filter(named)?)))
            else {
                continue; // the resolver reports it as missing
            };
            if let Err(error) = installer.verify(&package.digest) {
                themes.corrupt(theme, unverified(package.digest.clone(), error));
                continue;
            }
            themes.add(snapshot, profile, theme, &package.path, release);
        }
        Ok(themes)
    }

    /// Take the verified release in the directory `root`.
    fn add(
        &mut self,
        snapshot: &CapabilitySnapshot,
        profile: &Profile,
        theme: &ThemeRef,
        root: &Path,
        release: PackageRelease,
    ) {
        let digest = store_digest(&release.digest).to_owned();
        let loaded = read_manifest(&root.join("glint.json"))
            .map_err(|error| error.to_string())
            .and_then(|manifest| {
                let tokens = self.tokens(theme, root, &manifest);
                ThemeInput::new(release, manifest, tokens).map_err(|error| error.to_string())
            });
        let input = match loaded {
            Ok(input) => input,
            Err(detail) => {
                self.corrupt(theme, FallbackReason::ManifestUnusable { digest, detail });
                return;
            }
        };
        let refusal = if profile.base_theme.as_ref() == Some(theme) {
            evaluate_manifest(&input.manifest, snapshot).err()
        } else {
            // An override supplies named surfaces only: the package's other
            // surfaces do not have to be possible here. Whether its own
            // surface is, the resolver decides (it is then not shown).
            let surfaces: BTreeSet<&str> = profile
                .surfaces
                .iter()
                .filter(|(_, named)| *named == theme)
                .filter_map(|(id, _)| parse_surface_id(id).ok())
                .map(|kind| kind.capability())
                .collect();
            let named = |id: &str| !id.starts_with("surface.") || surfaces.contains(id);
            if let Some(refusal) = gate(&input.manifest, snapshot, named) {
                self.refusals.push(refusal);
            }
            gate(&input.manifest, snapshot, |id| !id.starts_with("surface."))
        };
        match refusal {
            None => self.set.insert(input),
            Some(refusal) => {
                self.set.mark_unusable(
                    theme.key.id(),
                    theme.version.clone(),
                    Unavailable::Refused {
                        detail: refusal.to_string(),
                    },
                );
                if profile.base_theme.as_ref() == Some(theme) {
                    self.refusals.push(refusal.clone());
                }
                self.failures.insert(
                    label(theme),
                    FallbackReason::Refused {
                        digest,
                        refusal: Box::new(refusal),
                    },
                );
            }
        }
    }

    fn corrupt(&mut self, theme: &ThemeRef, reason: FallbackReason) {
        self.set
            .mark_corrupt(theme.key.id(), theme.version.clone(), reason.to_string());
        self.failures.insert(label(theme), reason);
    }

    /// The release's tokens. A token file that does not parse is reported
    /// and the default palette applies, as for a theme without one.
    fn tokens(
        &mut self,
        theme: &ThemeRef,
        root: &Path,
        manifest: &ThemeManifest,
    ) -> Option<TokenFile> {
        let file = manifest.tokens.as_ref()?;
        let path = file
            .split('/')
            .fold(root.to_path_buf(), |path, part| path.join(part));
        let parsed = read_bounded(&path, MAX_TOKENS_BYTES)
            .map_err(|error| error.to_string())
            .and_then(|text| parse_tokens(&text).map_err(|error| error.to_string()));
        match parsed {
            Ok(tokens) => Some(tokens),
            Err(detail) => {
                self.warnings.push(ProfileWarning {
                    code: TOKENS_INVALID,
                    message: format!(
                        "the token file of {} is not used ({detail}); the default palette applies",
                        label(theme)
                    ),
                });
                None
            }
        }
    }
}

/// The capability gate over the required capabilities `keep` selects.
fn gate(
    manifest: &ThemeManifest,
    snapshot: &CapabilitySnapshot,
    keep: impl Fn(&str) -> bool,
) -> Option<ActivationRefusal> {
    let mut narrowed = manifest.clone();
    narrowed.required_capabilities.retain(|id| keep(id));
    evaluate_manifest(&narrowed, snapshot).err()
}
