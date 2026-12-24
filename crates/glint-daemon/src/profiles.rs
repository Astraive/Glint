//! Creating and composing profiles (PRF-004): the edits behind
//! `glint profile` and the manager's Customize page. An edit changes only the
//! surface it names and locks the profile to exact releases again; the active
//! profile is changed through the apply transaction ([`crate::apply`]).

use std::collections::BTreeMap;

use glint_installer::{
    ApplyPlan, DEFAULT_ALIAS, DEFAULT_THEME_ID, InstallError, InstalledPackage, Installer,
    StoredProfile, SurfaceHost,
};
use glint_platform::CapabilitySnapshot;
use glint_profiles::{ResolvedPlan, SurfaceReport};
use glint_schema::{Profile, ThemeRef};

use crate::apply::{self, ApplyRequest, ApplyTarget};
use crate::daemon::{HEADLESS_ADAPTER, as_operation};
use crate::error::DaemonError;
use crate::operations::{
    self, BUNDLED_DEFAULT_THEME, ThemeOperation, ThemeOutcome, installed_manifest,
};
use crate::resolution;
use crate::update;

/// The installed release `query` names; the bundled default theme is
/// installed or repaired first.
fn release(installer: &mut Installer, query: &str) -> Result<InstalledPackage, InstallError> {
    if query == DEFAULT_ALIAS || query == DEFAULT_THEME_ID {
        installer.ensure_bundled(&BUNDLED_DEFAULT_THEME)
    } else {
        installer.find(query)
    }
}

/// The base release of `profile`.
pub(crate) fn base(
    installer: &mut Installer,
    profile: &Profile,
) -> Result<InstalledPackage, InstallError> {
    match &profile.base_theme {
        Some(theme) => installer.find(&format!("{}@{}", theme.key.id(), theme.version)),
        None => installer.ensure_bundled(&BUNDLED_DEFAULT_THEME),
    }
}

/// Create `profile` with `theme` (or the bundled default theme) as its base.
pub(crate) fn create(
    installer: &mut Installer,
    profile: &str,
    theme: Option<&str>,
) -> Result<ThemeOutcome, DaemonError> {
    let package = release(installer, theme.unwrap_or(DEFAULT_ALIAS))?;
    let warnings = installer.create_profile(profile, &package.digest)?;
    changed(installer, profile, warnings)
}

/// `profile` with `surface` from `theme`, or from its base theme again
/// (`None`). Everything else stays as it is. Stores nothing.
pub(crate) fn with_surface(
    installer: &mut Installer,
    profile: &str,
    surface: &str,
    theme: Option<&str>,
) -> Result<Profile, DaemonError> {
    let mut edited = installer.editable_profile(profile)?;
    let Some(theme) = theme else {
        if edited.surfaces.remove(surface).is_none() {
            return Err(DaemonError::InvalidRequest(format!(
                "{surface} of profile {profile} already comes from its base theme"
            )));
        }
        return Ok(edited);
    };
    let package = release(installer, theme)?;
    let manifest = installed_manifest(&package)?;
    if !manifest.surfaces.contains_key(surface) {
        let offered: Vec<&str> = manifest.surfaces.keys().map(String::as_str).collect();
        return Err(DaemonError::InvalidRequest(format!(
            "{} {} has no surface {surface:?}; it has {}",
            package.id,
            package.version,
            offered.join(", ")
        )));
    }
    let release = package
        .release()
        .ok_or_else(|| InstallError::StoreCorrupt {
            digest: package.digest.clone(),
            reason: "its index entry does not name a valid release",
        })?;
    edited.surfaces.insert(
        surface.to_owned(),
        ThemeRef::new(release.key, release.version),
    );
    Ok(edited)
}

/// Change one surface of a profile that is not active.
pub(crate) fn set_surface(
    installer: &mut Installer,
    profile: &str,
    surface: &str,
    theme: Option<&str>,
) -> Result<ThemeOutcome, DaemonError> {
    let edited = with_surface(installer, profile, surface, theme)?;
    let base = base(installer, &edited)?;
    let warnings = installer.save_profile(edited, &base.digest)?;
    changed(installer, profile, warnings)
}

/// What a profile gives on this computer now.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ProfileView {
    /// The profile that was looked at, with the lock it has or would get.
    pub profile: StoredProfile,
    /// Its surfaces, tokens and wallpaper, each with the layer that won.
    pub plan: ResolvedPlan,
    /// One report per surface, as in the diagnostics.
    pub surfaces: Vec<SurfaceReport>,
    /// The surfaces of every theme it names, by `id@version`.
    pub offered: BTreeMap<String, Vec<String>>,
}

/// Resolve `profile` as it is stored, or as `edited`, without storing anything.
pub(crate) fn inspect(
    installer: &mut Installer,
    snapshot: &CapabilitySnapshot,
    profile: &str,
    edited: Option<Profile>,
) -> Result<ProfileView, DaemonError> {
    let stored = stored(installer.profiles()?, profile)?;
    let wanted = match edited {
        Some(edited) => named(edited, profile)?,
        None => installer.editable_profile(profile)?,
    };
    let base = base(installer, &wanted)?;
    let mut plan = ApplyPlan::new(profile, base.digest);
    plan.profile = Some(wanted);
    let state = installer.planned_profile(&plan)?;
    resolution::view(installer, snapshot, stored, state)
}

/// An edit keeps the ID: another one would be another profile.
fn named(edited: Profile, profile: &str) -> Result<Profile, DaemonError> {
    if edited.id == profile {
        return Ok(edited);
    }
    Err(DaemonError::InvalidRequest(format!(
        "the edited profile is called {:?}, not {profile:?}",
        edited.id
    )))
}

/// Refuse an edit that was made from another version of the profile: it would
/// undo what changed in the meantime.
pub(crate) fn check_revision(
    installer: &Installer,
    profile: &str,
    revision: u64,
) -> Result<(), DaemonError> {
    let now = stored(installer.profiles()?, profile)?.revision;
    if now == revision {
        return Ok(());
    }
    Err(DaemonError::InvalidRequest(format!(
        "{profile} was changed meanwhile (revision {now}, not {revision}); nothing was saved"
    )))
}

/// Replace a profile that is not active.
pub(crate) fn save(
    installer: &mut Installer,
    edited: Profile,
    revision: u64,
) -> Result<ThemeOutcome, DaemonError> {
    check_revision(installer, &edited.id, revision)?;
    installer.editable_profile(&edited.id)?;
    let id = edited.id.clone();
    let base = base(installer, &edited)?;
    let warnings = installer.save_profile(edited, &base.digest)?;
    changed(installer, &id, warnings)
}

/// The outcome of a change to `profile`: what is stored now.
pub(crate) fn changed(
    installer: &Installer,
    profile: &str,
    warnings: Vec<String>,
) -> Result<ThemeOutcome, DaemonError> {
    let profile = stored(installer.profiles()?, profile)?;
    Ok(ThemeOutcome::ProfileChanged {
        profile: Box::new(profile),
        warnings,
    })
}

fn stored(profiles: Vec<StoredProfile>, profile: &str) -> Result<StoredProfile, InstallError> {
    profiles
        .into_iter()
        .find(|stored| stored.profile.id == profile)
        .ok_or_else(|| InstallError::ProfileNotFound(profile.to_owned()))
}

/// No shell is there to show anything while no core runs.
struct NoSurfaces;

impl SurfaceHost for NoSurfaces {
    fn stage(&mut self, _profile_id: &str, _digest: &str) -> Result<(), String> {
        Ok(())
    }
    fn promote(&mut self) {}
    fn discard(&mut self) {}
}

/// Run an operation on the caller's own locked installer while no core runs.
/// No capability is assumed to be there, so a theme that requires one is
/// refused, as `theme use` does offline.
///
/// # Errors
///
/// As [`DaemonService::theme_operation`](crate::DaemonService::theme_operation).
pub fn offline_operation(
    installer: &mut Installer,
    operation: ThemeOperation,
) -> Result<ThemeOutcome, DaemonError> {
    let snapshot = CapabilitySnapshot::empty(HEADLESS_ADAPTER);
    let run = |installer: &mut Installer| match operation {
        ThemeOperation::ProfileUse { profile } => {
            activate(installer, &snapshot, ApplyTarget::Stored(profile))
        }
        ThemeOperation::Revert => activate(installer, &snapshot, ApplyTarget::Previous),
        ThemeOperation::ProfileSetSurface {
            profile,
            surface,
            theme,
        } if is_active(installer, &profile)? => {
            let outcome = activate(
                installer,
                &snapshot,
                ApplyTarget::Surface {
                    profile: profile.clone(),
                    surface,
                    theme,
                },
            )?;
            changed(installer, &profile, warnings(outcome))
        }
        ThemeOperation::ProfileSave { profile, revision } if is_active(installer, &profile.id)? => {
            check_revision(installer, &profile.id, revision)?;
            let id = profile.id.clone();
            let outcome = activate(installer, &snapshot, ApplyTarget::Profile(profile))?;
            changed(installer, &id, warnings(outcome))
        }
        ThemeOperation::Update(request)
            if request.approval.is_some()
                && update::review(installer, &snapshot, &request)?
                    .profiles
                    .iter()
                    .any(|profile| profile.active) =>
        {
            activate(installer, &snapshot, ApplyTarget::Update(request))
        }
        other => operations::run(installer, &snapshot, &mut [], other),
    };
    run(installer).map_err(as_operation)
}

fn is_active(installer: &Installer, profile: &str) -> Result<bool, DaemonError> {
    Ok(installer
        .active_theme()?
        .is_some_and(|active| active.profile_id == profile))
}

fn activate(
    installer: &mut Installer,
    snapshot: &CapabilitySnapshot,
    target: ApplyTarget,
) -> Result<ThemeOutcome, DaemonError> {
    let desired = apply::plan(installer, snapshot, &mut [], ApplyRequest::new(target))?;
    apply::commit(installer, &mut [], desired, false, &mut NoSurfaces)
}

/// What an activation had to say about files.
fn warnings(outcome: ThemeOutcome) -> Vec<String> {
    match outcome {
        ThemeOutcome::Activated { activated, .. } => activated.warnings,
        _ => Vec::new(),
    }
}
