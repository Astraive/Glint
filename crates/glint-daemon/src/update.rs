//! Updating an installed theme (INS-008, PRF-007): look, then switch.
//!
//! The client asks the theme's source and hands over what it found, or asks to
//! go back to the release the last update replaced. Without an approval this
//! only stages the package and says what would change: permissions, what the
//! host lacks, and every surface of every profile that uses the theme. With one
//! the newer release is installed beside the old one, the user's consent is
//! recorded for exactly that release, and the profiles are locked to it in one
//! transaction. Nothing of the old release changes, and it stays installed.
//!
//! The way back is the same switch the other way. Consent belongs to one
//! release, so the earlier one still has what it was allowed: a permission that
//! was taken back from the newer one stays off, and one that the newer one did
//! not ask for is allowed again only with an approval.

use std::collections::BTreeSet;
use std::path::PathBuf;

use glint_installer::{
    InstallError, InstalledPackage, Installer, ReleaseSwitch, SAFE_MODE_PROFILE, package_origin,
};
use glint_permissions::{GrantTarget, PermissionError, UpdateReview as Delta};
use glint_platform::CapabilitySnapshot;
use glint_profiles::{SurfaceChange, compare, generate_lock};
use glint_schema::{PackageOrigin, PackageRelease, Profile, ProfileLock, ThemeRef};
use glint_sources::{
    LocalSource, PackageSource, RemoteOrigin, StagedPackage, ThemeSource, stage_download,
};

use crate::error::DaemonError;
use crate::operations::{
    BUNDLED_DEFAULT_THEME, ThemeOutcome, ThemeReview, absolute, review_installed, review_staged,
};
use crate::profiles;
use crate::resolution::{Staged, look};

/// A request to update a theme, or to go back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateRequest {
    /// `ID`, `ID@VERSION` or a digest: the installed release to replace. To go
    /// back, the theme that was updated.
    pub theme: String,
    /// What it would become.
    pub to: UpdateTo,
    /// The user's answer; `None` only looks and changes nothing.
    pub approval: Option<UpdateApproval>,
}

/// The release that takes the place of the installed one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateTo {
    /// The archive the client downloaded from the theme's own source.
    Package {
        /// Its absolute path.
        path: PathBuf,
        /// Where it came from. Another origin than the installed one's is
        /// refused.
        origin: RemoteOrigin,
    },
    /// The release that the last update replaced.
    Previous,
}

/// What the user agreed to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateApproval {
    /// Digest of the release that was shown; any other one is refused.
    pub digest: String,
    /// The permissions the release may have, out of those that were shown as
    /// `added`, `kept` or `restored`. Every one of `added` must be here.
    pub permissions: Vec<String>,
}

/// What an update changes.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct UpdateReview {
    /// The release that is replaced.
    pub from: ThemeReview,
    /// The release that takes its place.
    pub to: ThemeReview,
    /// Permissions it asks for that `from` did not, or that are required now.
    /// The update needs the user's approval for each. Always empty on the way
    /// back: the earlier release has the permissions it had.
    pub added: Vec<&'static str>,
    /// Permissions it no longer asks for.
    pub removed: Vec<String>,
    /// Permissions the user allowed `from` in some profile and `to` asks for
    /// too. Approving the update allows them again, in the same profiles. On the
    /// way back, those that `to` was allowed there as well.
    pub kept: Vec<String>,
    /// Only on the way back: permissions `to` was allowed in some profile and
    /// `from` never asked for, so that nobody has them now. Those not approved
    /// stay off; once applied, those that are allowed again. One that was taken
    /// back from `from` is not here: it stays off.
    pub restored: Vec<String>,
    /// The profiles that use `from`, ordered by ID.
    pub profiles: Vec<ProfileUpdate>,
    /// Whether it was done.
    pub applied: bool,
    /// Profile files that could not be written, or that were kept aside.
    pub warnings: Vec<String>,
}

/// One profile before and after an update.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ProfileUpdate {
    /// Its ID.
    pub profile_id: String,
    /// It is the active one.
    pub active: bool,
    /// Its surfaces.
    pub surfaces: Vec<SurfaceChange>,
}

/// An update that is installed and approved, but not switched to.
#[derive(Debug, Clone)]
pub(crate) struct Ready {
    pub(crate) review: UpdateReview,
    /// The active profile as it would be, when it uses the theme.
    pub(crate) active: Option<Profile>,
    pub(crate) switch: ReleaseSwitch,
    /// The new release was not installed before.
    fresh: bool,
    target: GrantTarget,
    /// What the new release was allowed before, by profile.
    allowed_before: Vec<(String, BTreeSet<String>)>,
}

impl Ready {
    /// Take the new release out again after the switch failed, or its consent
    /// if it was there already. The profiles still use the old one.
    pub(crate) fn abandon(&self, installer: &mut Installer) {
        // If this fails too, a release or a consent that nobody uses stays
        // behind.
        if self.fresh {
            let _ = installer.remove(&self.switch.to);
            return;
        }
        for (profile, allowed) in &self.allowed_before {
            let allowed: Vec<&str> = allowed.iter().map(String::as_str).collect();
            let _ = self
                .target
                .record_consent(installer.storage_mut(), profile, &allowed);
        }
    }

    pub(crate) fn done(self, warnings: Vec<String>) -> ThemeOutcome {
        ThemeOutcome::Updated(Box::new(UpdateReview {
            applied: true,
            warnings,
            ..self.review
        }))
    }
}

/// A profile that uses the old release.
struct Edit {
    edited: Profile,
    active: bool,
    /// The shown permissions that the user allowed in it before, for one
    /// release or the other.
    known: BTreeSet<String>,
}

struct Prepared {
    review: UpdateReview,
    from: InstalledPackage,
    to_digest: String,
    /// The package, unless it is the installed earlier release.
    package: Option<StagedPackage>,
    target: GrantTarget,
    edits: Vec<Edit>,
}

fn permission_error(error: PermissionError) -> DaemonError {
    match error {
        PermissionError::Storage(error) => DaemonError::State(error.into()),
        other => DaemonError::InvalidRequest(other.to_string()),
    }
}

fn release_of(package: &InstalledPackage) -> Result<PackageRelease, DaemonError> {
    package.release().ok_or_else(|| {
        DaemonError::State(InstallError::StoreCorrupt {
            digest: package.digest.clone(),
            reason: "its index entry does not name a valid release",
        })
    })
}

/// The installed `package` and what it declares, from the bytes that were
/// installed, through the same reader, never from its index entry.
fn installed_target(
    installer: &Installer,
    package: &InstalledPackage,
) -> Result<(StagedPackage, GrantTarget), DaemonError> {
    installer.verify(&package.digest)?;
    let staged = LocalSource::new()
        .stage(
            &ThemeSource::LocalArchive {
                path: package.archive_path.clone(),
            },
            &installer.staging_root(),
        )
        .map_err(DaemonError::Source)?;
    let origin = PackageOrigin::parse(&package.origin)
        .map_err(|_| InstallError::InvalidOrigin(format!("{} has no usable origin", package.id)))?;
    let target =
        GrantTarget::from_candidate(&staged.candidate, &origin).map_err(permission_error)?;
    Ok((staged, target))
}

/// Stage the package and compare it with the installed release.
fn compare_packages(
    installer: &Installer,
    from: &InstalledPackage,
    path: &std::path::Path,
    origin: &RemoteOrigin,
) -> Result<(StagedPackage, GrantTarget, Vec<&'static str>), DaemonError> {
    absolute(path, "the package path")?;
    let staged =
        stage_download(path, origin, &installer.staging_root()).map_err(DaemonError::Source)?;
    let (installed, old) = installed_target(installer, from)?;
    let to_origin = package_origin(&staged.origin)?;
    let new =
        GrantTarget::from_candidate(&staged.candidate, &to_origin).map_err(permission_error)?;
    let manifest = &staged.candidate.manifest;
    let added = match old.review_update(&new) {
        Delta::NoExpansion => Vec::new(),
        Delta::Reconsent(added) => added,
        Delta::DifferentInstallation => {
            return Err(DaemonError::NotAnUpdate(format!(
                "{} from {} is not an update of {} from {}",
                manifest.id,
                to_origin.as_str(),
                from.id,
                from.origin
            )));
        }
    };
    if manifest.version <= installed.candidate.manifest.version {
        return Err(DaemonError::NotAnUpdate(format!(
            "{} {} is not newer than the installed {}",
            manifest.id, manifest.version, from.version
        )));
    }
    installer.check_identity(&staged.candidate, &staged.origin)?;
    Ok((staged, new, added))
}

fn prepare(
    installer: &Installer,
    snapshot: &CapabilitySnapshot,
    request: &UpdateRequest,
) -> Result<Prepared, DaemonError> {
    // The profiles that an update moved; the way back moves no other.
    let mut moved = None;
    let (from, to, release, package, target, added) = match &request.to {
        UpdateTo::Package { path, origin } => {
            let from = installer.find(&request.theme)?;
            let (staged, target, added) = compare_packages(installer, &from, path, origin)?;
            let to = review_staged(installer, snapshot, &staged)?;
            let old = release_of(&from)?;
            let release = PackageRelease::new(
                old.key,
                old.origin,
                staged.candidate.manifest.version.clone(),
                glint_schema::Sha256Digest::from_bytes(staged.candidate.sha256),
            );
            (from, to, release, Some(staged), target, added)
        }
        UpdateTo::Previous => {
            let last = installer
                .last_update(&request.theme)?
                .ok_or_else(|| DaemonError::NoEarlierRelease(request.theme.clone()))?;
            let (_, target) = installed_target(installer, &last.replaced)?;
            let release = release_of(&last.replaced)?;
            let to = review_installed(installer, snapshot, last.replaced)?;
            moved = Some(last.profiles);
            (last.newer, to, release, None, target, Vec::new())
        }
    };
    if let Some(approval) = &request.approval
        && approval.digest != to.digest
    {
        return Err(DaemonError::State(InstallError::NotAsReviewed {
            reviewed: approval.digest.clone(),
            found: to.digest,
        }));
    }
    let old = release_of(&from)?;
    let from_review = review_installed(installer, snapshot, from.clone())?;
    let declares = |id: &String| to.required.contains(id) || to.optional.contains(id);

    let staged = package.as_ref().map(|staged: &StagedPackage| Staged {
        release: release.clone(),
        root: staged.candidate.staging_dir().join("root"),
    });
    let mut releases = installer.releases()?;
    if !releases.contains(&release) {
        releases.push(release.clone());
    }
    let mut kept = BTreeSet::new();
    let mut restored = BTreeSet::new();
    let mut edits = Vec::new();
    let mut profiles = Vec::new();
    for stored in installer.profiles()? {
        let id = stored.profile.id;
        // Safe mode has the bundled theme, which no source updates.
        if id == SAFE_MODE_PROFILE || moved.as_ref().is_some_and(|moved| !moved.contains(&id)) {
            continue;
        }
        let Some(state) = installer.profile_state(&id)? else {
            continue;
        };
        let Some(edited) = replaced(&state.profile, &old, &release) else {
            continue;
        };
        let lock = lock(&edited, &releases, &state.lock)?;
        let before = look(installer, snapshot, &state.profile, &state.lock, None)?;
        let after = look(installer, snapshot, &edited, &lock, staged.as_ref())?;
        profiles.push(ProfileUpdate {
            profile_id: id.clone(),
            active: stored.active,
            surfaces: compare(&before, &after),
        });
        let mut known = installer.granted_capabilities(&id, &from.digest)?;
        known.retain(&declares);
        if moved.is_some() {
            let earlier = installer.granted_capabilities(&id, &to.digest)?;
            known.retain(|id| earlier.contains(id));
            kept.extend(known.iter().cloned());
            let back = earlier.into_iter().filter(|id| {
                !from_review.required.contains(id) && !from_review.optional.contains(id)
            });
            for id in back {
                restored.insert(id.clone());
                known.insert(id);
            }
        } else {
            kept.extend(known.iter().cloned());
        }
        edits.push(Edit {
            edited,
            active: stored.active,
            known,
        });
    }
    let removed = from_review
        .required
        .iter()
        .chain(&from_review.optional)
        .filter(|id| !declares(id))
        .cloned()
        .collect();
    Ok(Prepared {
        to_digest: to.digest.clone(),
        review: UpdateReview {
            from: from_review,
            to,
            added,
            removed,
            kept: kept.into_iter().collect(),
            restored: restored.into_iter().collect(),
            profiles,
            applied: false,
            warnings: Vec::new(),
        },
        from,
        package,
        target,
        edits,
    })
}

/// `profile` with every mention of the release `old` naming `new`; `None` when
/// it does not use it.
fn replaced(profile: &Profile, old: &PackageRelease, new: &PackageRelease) -> Option<Profile> {
    let named = |theme: &ThemeRef| theme.key == old.key && theme.version == old.version;
    let mut edited = profile.clone();
    let mut found = false;
    for theme in edited
        .base_theme
        .iter_mut()
        .chain(edited.surfaces.values_mut())
        .filter(|theme| named(theme))
    {
        *theme = ThemeRef::new(new.key.clone(), new.version.clone());
        found = true;
    }
    found.then_some(edited)
}

/// The lock `profile` would get. A pinned release that is gone keeps its pin.
fn lock(
    profile: &Profile,
    releases: &[PackageRelease],
    present: &ProfileLock,
) -> Result<ProfileLock, DaemonError> {
    let mut releases = releases.to_vec();
    for pin in &present.packages {
        if !releases
            .iter()
            .any(|release| release.key == pin.key && release.version == pin.version)
        {
            releases.push(pin.clone());
        }
    }
    generate_lock(profile, &releases).map_err(|issues| {
        let missing = issues.first().map_or_else(String::new, |issue| {
            format!(
                "{} (named by profile {} at {})",
                issue.key.id(),
                profile.id,
                issue.pointer
            )
        });
        DaemonError::State(InstallError::NotInstalled(missing))
    })
}

/// Refuse to give `profile` the release `to` in place of `from` when that
/// switches a permission on again that `from` does not have there: only an
/// update and its way back show that and ask. Another theme is another choice.
pub(crate) fn refuse_unseen(
    installer: &Installer,
    profile: &str,
    from: &InstalledPackage,
    to: &InstalledPackage,
) -> Result<(), DaemonError> {
    if (&from.kind, &from.id, &from.origin) != (&to.kind, &to.id, &to.origin) {
        return Ok(());
    }
    let present = installer.granted_capabilities(profile, &from.digest)?;
    let again: Vec<&'static str> = installer
        .granted_capabilities(profile, &to.digest)?
        .difference(&present)
        .filter_map(|id| glint_platform::registry::lookup(id))
        .map(|spec| spec.id)
        .collect();
    if again.is_empty() {
        Ok(())
    } else {
        Err(DaemonError::PermissionNotApproved(again))
    }
}

/// What the update would change. Changes nothing.
pub(crate) fn review(
    installer: &Installer,
    snapshot: &CapabilitySnapshot,
    request: &UpdateRequest,
) -> Result<UpdateReview, DaemonError> {
    Ok(prepare(installer, snapshot, request)?.review)
}

/// Check the approval, install the new release and record the consent. The
/// profiles still use the old release.
pub(crate) fn begin(
    installer: &mut Installer,
    snapshot: &CapabilitySnapshot,
    request: &UpdateRequest,
) -> Result<Ready, DaemonError> {
    let approved = request
        .approval
        .as_ref()
        .map_or(&[][..], |approval| &approval.permissions);
    let Prepared {
        mut review,
        from,
        to_digest,
        package,
        target,
        edits,
    } = prepare(installer, snapshot, request)?;
    let missing: Vec<&'static str> = review
        .added
        .iter()
        .copied()
        .filter(|id| !approved.iter().any(|approved| approved == id))
        .collect();
    if !missing.is_empty() {
        return Err(DaemonError::PermissionNotApproved(missing));
    }
    if let Some(other) = approved.iter().find(|id| {
        !review.kept.contains(id)
            && !review.restored.contains(id)
            && !review.added.iter().any(|added| added == id)
    }) {
        return Err(DaemonError::InvalidRequest(format!(
            "{other} is not a permission this update asks about"
        )));
    }

    review.restored.retain(|id| approved.contains(id));
    // `profile use` would refuse it later, for a profile that is not active too.
    if let Err(refusal) = &review.to.advisory
        && !edits.is_empty()
    {
        return Err(DaemonError::ActivationRefused(Box::new(refusal.clone())));
    }

    let mut fresh = false;
    if let Some(staged) = package {
        let imported = installer.import(staged.candidate, staged.origin, &BUNDLED_DEFAULT_THEME)?;
        fresh = !imported.already_installed;
    }
    let mut ready = Ready {
        switch: ReleaseSwitch {
            from: from.digest,
            to: to_digest,
            profiles: Vec::new(),
        },
        active: None,
        fresh,
        target,
        allowed_before: Vec::new(),
        review,
    };
    match fill(installer, &mut ready, edits, approved) {
        Ok(()) => Ok(ready),
        Err(error) => {
            ready.abandon(installer);
            Err(error)
        }
    }
}

/// Record the consent per profile and find the base release of each.
fn fill(
    installer: &mut Installer,
    ready: &mut Ready,
    edits: Vec<Edit>,
    approved: &[String],
) -> Result<(), DaemonError> {
    for edit in edits {
        // What was allowed in one profile is not allowed in another by an
        // update; what is new was approved for all of them.
        let allowed: Vec<&str> = approved
            .iter()
            .map(String::as_str)
            .filter(|id| edit.known.contains(*id) || ready.review.added.contains(id))
            .collect();
        let before = installer.granted_capabilities(&edit.edited.id, &ready.switch.to)?;
        ready.allowed_before.push((edit.edited.id.clone(), before));
        ready
            .target
            .record_consent(installer.storage_mut(), &edit.edited.id, &allowed)
            .map_err(permission_error)?;
        if edit.active {
            ready.active = Some(edit.edited);
        } else {
            let base = profiles::base(installer, &edit.edited)?;
            ready.switch.profiles.push((edit.edited, base.digest));
        }
    }
    Ok(())
}

/// Update a theme that the active profile does not use.
pub(crate) fn run(
    installer: &mut Installer,
    snapshot: &CapabilitySnapshot,
    request: &UpdateRequest,
) -> Result<ThemeOutcome, DaemonError> {
    if request.approval.is_none() {
        return Ok(ThemeOutcome::Updated(Box::new(review(
            installer, snapshot, request,
        )?)));
    }
    let ready = begin(installer, snapshot, request)?;
    let result = if ready.active.is_some() {
        // Needs the shell: the core applies it as a transaction
        // (`ApplyTarget::Update`).
        Err(DaemonError::OperationUnsupported("theme-update"))
    } else {
        installer
            .switch_release(&ready.switch)
            .map_err(DaemonError::from)
    };
    match result {
        Ok(warnings) => Ok(ready.done(warnings)),
        Err(error) => {
            ready.abandon(installer);
            Err(error)
        }
    }
}
