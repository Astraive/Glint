//! Planning and committing a profile apply (COR-006).
//!
//! [`plan`] turns an [`ApplyRequest`] into a [`DesiredState`]: the surfaces
//! that will be presented, the native preferences that would change, and the
//! exact profile and lock to commit. It verifies the named releases and runs
//! the capability gate, so a missing hard capability fails here, before any
//! OS state could change. [`commit`] runs the plan as one journalled
//! transaction ([`Installer::apply`]).

use glint_installer::{
    Activated, ApplyError, ApplyPlan, DEFAULT_ALIAS, DEFAULT_THEME_ID, ErrorCode as InstallCode,
    InstallError, InstalledPackage, Installer, NativeAdapter, NativeChange, SAFE_MODE_PROFILE,
    SettingRef, SurfaceHost, store_digest,
};
use glint_platform::{ActivationRefusal, CapabilitySnapshot, evaluate_manifest};
use glint_schema::{Profile, ThemeRef, parse_theme_manifest};

use crate::daemon::BUNDLED_DEFAULT_MANIFEST;
use crate::error::DaemonError;
use crate::operations::{BUNDLED_DEFAULT_THEME, ThemeOutcome};
use crate::profiles;
use crate::resolution::{Candidate, LockChange, lock_changes, select};
use crate::service::ThemeSelection;
use crate::update::{self, Ready, UpdateRequest};

/// What to activate.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ApplyTarget {
    /// An installed release (`ID`, `ID@VERSION`, a digest or `default`) as
    /// the base theme of the current profile; the rest of the profile stays.
    Theme(String),
    /// The bundled default theme in the safe-mode profile.
    SafeMode,
    /// A whole profile, replacing the stored one with the same ID.
    Profile(Box<Profile>),
    /// The stored profile with this ID.
    Stored(String),
    /// The profile and base theme that were active before the present ones
    /// (CLI-004).
    Previous,
    /// An approved theme update, or the way back from one, that the active
    /// profile takes part in (INS-008). Every other profile that uses the theme
    /// moves in the same commit.
    Update(UpdateRequest),
    /// A stored profile with one surface from another theme (PRF-004).
    Surface {
        /// The profile.
        profile: String,
        /// The surface that changes.
        surface: String,
        /// Where it comes from; `None` for the profile's base theme.
        theme: Option<String>,
    },
}

/// A request to change what Glint presents.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ApplyRequest {
    /// What to activate.
    pub target: ApplyTarget,
    /// Native preferences to set with it. The v1 profile has no native
    /// integration fields, so the caller names them.
    pub native: Vec<NativeChange>,
    /// Accept missing hard capabilities and surfaces that cannot open: what
    /// works is applied, the rest falls back and is reported.
    pub partial: bool,
}

impl ApplyRequest {
    /// Activate `target`, all or nothing, changing no native preference.
    pub fn new(target: ApplyTarget) -> Self {
        Self {
            target,
            native: Vec::new(),
            partial: false,
        }
    }

    /// Also change this native preference.
    #[must_use]
    pub fn with_native(mut self, change: NativeChange) -> Self {
        self.native.push(change);
        self
    }

    /// Explicitly choose partial mode.
    #[must_use]
    pub fn allow_partial(mut self) -> Self {
        self.partial = true;
        self
    }
}

/// The setting name that every native adapter uses for hiding the system's
/// taskbar, dock or panel. Such a change is planned only when the adapter can
/// undo it, and like every native change it waits for the user's approval
/// (SRF-005). A theme cannot ask for it.
pub const TASKBAR_SETTING: &str = "taskbar.visibility";

/// A native preference the plan would change.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct NativePreference {
    /// The setting.
    pub setting: SettingRef,
    /// Its value now, when the adapter can read it.
    pub current: Option<String>,
    /// The value it would get.
    pub desired: String,
    /// Whether the adapter can put the current value back.
    pub reversible: bool,
}

/// The state an apply would reach. Making a plan changes nothing the user
/// sees; the bundled default theme may be added to the package store.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct DesiredState {
    /// What will be presented. Its profile revision is the one the apply is
    /// expected to commit.
    pub selection: ThemeSelection,
    /// Native preferences that would change. Empty when none was asked for
    /// or all have the wanted value already. Applying needs the user's
    /// approval whenever this is not empty.
    pub native: Vec<NativePreference>,
    /// Hard capabilities the host lacks, tolerated in partial mode.
    pub refusals: Vec<ActivationRefusal>,
    /// Pins of the current lock this apply replaces.
    pub lock_changes: Vec<LockChange>,
    /// Partial mode was explicitly chosen.
    pub partial: bool,
    pub(crate) plan: ApplyPlan,
    pub(crate) package: InstalledPackage,
    pub(crate) update: Option<Ready>,
}

impl DesiredState {
    /// The profile the apply activates.
    pub fn profile_id(&self) -> &str {
        &self.plan.profile_id
    }

    fn is_safe_mode(&self) -> bool {
        self.plan.profile_id == SAFE_MODE_PROFILE
    }
}

fn is_default_alias(query: &str) -> bool {
    query == DEFAULT_ALIAS || query == DEFAULT_THEME_ID
}

/// The bundled default theme, once the host can run it.
fn bundled(
    installer: &mut Installer,
    snapshot: &CapabilitySnapshot,
) -> Result<InstalledPackage, DaemonError> {
    let manifest = parse_theme_manifest(BUNDLED_DEFAULT_MANIFEST)
        .map_err(|error| DaemonError::DefaultThemeInvalid(error.to_string()))?;
    evaluate_manifest(&manifest, snapshot)
        .map_err(|refusal| DaemonError::ActivationRefused(Box::new(refusal)))?;
    installer
        .ensure_bundled(&BUNDLED_DEFAULT_THEME)
        .map_err(DaemonError::Operation)
}

/// The base release of `profile`: the installed release it names, or the
/// bundled default theme when it names none.
fn base_of(
    installer: &mut Installer,
    snapshot: &CapabilitySnapshot,
    profile: &Profile,
) -> Result<InstalledPackage, DaemonError> {
    match &profile.base_theme {
        None => bundled(installer, snapshot),
        Some(base) => installer
            .find(&format!("{}@{}", base.key.id(), base.version))
            .map_err(DaemonError::Operation),
    }
}

/// What to activate to go back: the base release of before, in the profile
/// that was active then. The rest of that profile is as it is now.
fn previous(
    installer: &mut Installer,
    snapshot: &CapabilitySnapshot,
) -> Result<ApplyTarget, DaemonError> {
    let before = installer.previous_theme()?;
    if before.profile_id == SAFE_MODE_PROFILE {
        return Ok(ApplyTarget::SafeMode);
    }
    let package = installer.find(&before.package_digest)?;
    let mut profile = installer.editable_profile(&before.profile_id)?;
    // A present release that is gone allows nothing, and cannot be compared.
    if let Ok(present) = base_of(installer, snapshot, &profile) {
        update::refuse_unseen(installer, &before.profile_id, &present, &package)?;
    }
    let release = package
        .release()
        .ok_or_else(|| InstallError::StoreCorrupt {
            digest: package.digest.clone(),
            reason: "its index entry does not name a valid release",
        })?;
    profile.base_theme = Some(ThemeRef::new(release.key, release.version));
    Ok(ApplyTarget::Profile(Box::new(profile)))
}

/// Plan `request` against the current state.
pub(crate) fn plan(
    installer: &mut Installer,
    snapshot: &CapabilitySnapshot,
    adapters: &mut [Box<dyn NativeAdapter>],
    mut request: ApplyRequest,
) -> Result<DesiredState, DaemonError> {
    let ApplyTarget::Update(update) = &request.target else {
        return plan_target(installer, snapshot, adapters, request, None);
    };
    let mut ready = update::begin(installer, snapshot, update)?;
    let result = match ready.active.take() {
        Some(profile) => {
            request.target = ApplyTarget::Profile(Box::new(profile));
            let theme = Some(ready.review.to.id.as_str());
            plan_target(installer, snapshot, adapters, request, theme)
        }
        None => Err(DaemonError::InvalidRequest(
            "the active profile does not use this theme".to_owned(),
        )),
    };
    match result {
        Ok(mut desired) => {
            desired.plan.switch = Some(ready.switch.clone());
            desired.update = Some(ready);
            Ok(desired)
        }
        Err(error) => {
            ready.abandon(installer);
            Err(error)
        }
    }
}

/// Plan anything but an update. `updated` names the theme whose release alone
/// changes: what is wrong with the profile's other themes was so before.
fn plan_target(
    installer: &mut Installer,
    snapshot: &CapabilitySnapshot,
    adapters: &mut [Box<dyn NativeAdapter>],
    request: ApplyRequest,
    updated: Option<&str>,
) -> Result<DesiredState, DaemonError> {
    let mut whole_profile = None;
    let target = match request.target {
        ApplyTarget::Previous => previous(installer, snapshot)?,
        ApplyTarget::Stored(id) => ApplyTarget::Profile(Box::new(installer.editable_profile(&id)?)),
        ApplyTarget::Surface {
            profile,
            surface,
            theme,
        } => ApplyTarget::Profile(Box::new(profiles::with_surface(
            installer,
            &profile,
            &surface,
            theme.as_deref(),
        )?)),
        target => target,
    };
    let (profile_id, package) = match target {
        ApplyTarget::SafeMode => (SAFE_MODE_PROFILE.to_owned(), bundled(installer, snapshot)?),
        ApplyTarget::Theme(query) => {
            let package = if is_default_alias(&query) {
                bundled(installer, snapshot)?
            } else {
                installer.find(&query).map_err(DaemonError::Operation)?
            };
            (installer.target_profile()?, package)
        }
        ApplyTarget::Profile(profile) => {
            let package = base_of(installer, snapshot, &profile)?;
            let id = profile.id.clone();
            whole_profile = Some(*profile);
            (id, package)
        }
        ApplyTarget::Stored(_)
        | ApplyTarget::Surface { .. }
        | ApplyTarget::Previous
        | ApplyTarget::Update(_) => {
            unreachable!("turned into a whole profile above")
        }
    };
    let mut plan = ApplyPlan::new(profile_id, package.digest.clone());
    plan.profile = whole_profile;

    // 1. Validate the installed packages. The base release always; every
    // other pinned one when the whole profile was asked for. A theme change
    // leaves the profile's other releases to per-surface fallback.
    let desired = installer
        .planned_profile(&plan)
        .map_err(DaemonError::Operation)?;
    let concerns = |theme: &str| updated.is_none_or(|updated| updated == theme);
    if concerns(&package.id) {
        installer
            .verify(&package.digest)
            .map_err(DaemonError::Operation)?;
    }
    if plan.profile.is_some() && !request.partial {
        for release in &desired.lock.packages {
            if !concerns(release.key.id()) {
                continue;
            }
            installer
                .verify(store_digest(&release.digest))
                .map_err(DaemonError::Operation)?;
        }
    }
    let whole = plan.profile.is_some();
    if !whole && plan.profile_id != SAFE_MODE_PROFILE {
        // Commit exactly what is approved, not an edit of `profile.json`
        // made in the meantime (that file is then kept aside).
        plan.profile = Some(desired.profile.clone());
    }
    let previous = match installer.profile_state(&plan.profile_id) {
        Ok(previous) => previous,
        // The apply replaces a damaged committed copy.
        Err(error) if error.code() == InstallCode::ProfileInvalid => None,
        Err(error) => return Err(DaemonError::Operation(error)),
    };
    let lock_changes = previous.map_or_else(Vec::new, |previous| {
        lock_changes(&previous.lock, &desired.lock)
    });
    let revision = installer
        .active_theme()?
        .filter(|active| active.profile_id == plan.profile_id)
        .map_or(1, |active| active.revision.saturating_add(1));

    // 2. The capability gate, before an adapter is even asked for a value.
    let resolved = select(
        installer,
        snapshot,
        &Candidate {
            state: desired,
            revision,
        },
    )?;
    if !request.partial {
        if let Some(refusal) = resolved.refusals.iter().find(|refusal| {
            (whole || refusal.theme_id() == package.id) && concerns(refusal.theme_id())
        }) {
            return Err(DaemonError::ActivationRefused(Box::new(refusal.clone())));
        }
        if resolved.selection.is_fallback() && concerns(&package.id) {
            return Err(DaemonError::Operation(InstallError::StoreCorrupt {
                digest: package.digest,
                reason: "unusable installed manifest",
            }));
        }
    }

    // 3. The native preferences that would change.
    let mut native = Vec::new();
    for change in request.native {
        if let Some(preference) = compare(adapters, &change)? {
            native.push(preference);
            plan.native.push(change);
        }
    }
    Ok(DesiredState {
        selection: resolved.selection,
        native,
        refusals: resolved.refusals,
        lock_changes,
        partial: request.partial,
        plan,
        package,
        update: None,
    })
}

/// Compare a requested native preference with the host; `None` when it has
/// the wanted value already.
fn compare(
    adapters: &mut [Box<dyn NativeAdapter>],
    change: &NativeChange,
) -> Result<Option<NativePreference>, DaemonError> {
    let adapter = adapters
        .iter_mut()
        .find(|adapter| adapter.id() == change.adapter)
        .ok_or_else(|| apply_error(ApplyError::UnknownAdapter(change.adapter.clone())))?;
    let setting = SettingRef {
        adapter: change.adapter.clone(),
        setting: change.setting.clone(),
    };
    let semantics = adapter.semantics();
    if change.setting == TASKBAR_SETTING && !semantics.is_reversible() {
        // Not even with approval: the user could not get it back.
        return Err(DaemonError::InvalidRequest(format!(
            "{} cannot bring the taskbar back, so Glint does not hide it",
            change.adapter
        )));
    }
    let current = if semantics.can_snapshot {
        Some(adapter.snapshot(&change.setting).map_err(|error| {
            apply_error(ApplyError::SnapshotFailed {
                setting: setting.clone(),
                error,
            })
        })?)
    } else {
        None
    };
    if current.as_ref() == Some(&change.value) {
        return Ok(None);
    }
    Ok(Some(NativePreference {
        setting,
        current,
        desired: change.value.clone(),
        reversible: semantics.is_reversible(),
    }))
}

/// Commit a plan. `approved` is the user's answer to the native changes the
/// plan lists, irreversible ones included.
pub(crate) fn commit(
    installer: &mut Installer,
    adapters: &mut [Box<dyn NativeAdapter>],
    mut desired: DesiredState,
    approved: bool,
    surfaces: &mut dyn SurfaceHost,
) -> Result<ThemeOutcome, DaemonError> {
    let update = desired.update.take();
    let result = commit_plan(installer, adapters, desired, approved, surfaces);
    match (update, result) {
        (None, result) => result,
        (Some(update), Ok(ThemeOutcome::Activated { activated, .. })) => {
            Ok(update.done(activated.warnings))
        }
        (Some(_), Ok(other)) => Ok(other),
        (Some(update), Err(error)) => {
            update.abandon(installer);
            Err(error)
        }
    }
}

fn commit_plan(
    installer: &mut Installer,
    adapters: &mut [Box<dyn NativeAdapter>],
    mut desired: DesiredState,
    approved: bool,
    surfaces: &mut dyn SurfaceHost,
) -> Result<ThemeOutcome, DaemonError> {
    if !desired.native.is_empty() && !approved {
        return Err(DaemonError::NativeNotApproved(
            desired
                .native
                .into_iter()
                .map(|preference| preference.setting)
                .collect(),
        ));
    }
    desired.plan.approve_irreversible = approved;
    let safe_mode = desired.is_safe_mode();
    let activated = if safe_mode && installer.pending_apply()?.is_some() {
        // An interrupted apply that needs an absent adapter still holds the
        // journal. Safe mode changes no native preference, so it does not
        // need one.
        safe_mode_beside_journal(installer, surfaces)?
    } else {
        let outcome = installer
            .apply(&desired.plan, surfaces, adapters)
            .map_err(apply_error)?;
        Activated::from_apply(desired.package, outcome)
    };
    Ok(ThemeOutcome::Activated {
        activated,
        report: desired.selection.activation,
        safe_mode,
    })
}

fn safe_mode_beside_journal(
    installer: &mut Installer,
    surfaces: &mut dyn SurfaceHost,
) -> Result<Activated, DaemonError> {
    if let Err(message) = surfaces.stage(SAFE_MODE_PROFILE, &BUNDLED_DEFAULT_THEME.digest()) {
        surfaces.discard();
        return Err(apply_error(ApplyError::RendererStartFailed {
            message,
            rollback: Box::default(),
        }));
    }
    match installer.safe_mode(&BUNDLED_DEFAULT_THEME) {
        Ok(activated) => {
            surfaces.promote();
            Ok(activated)
        }
        Err(error) => {
            surfaces.discard();
            Err(DaemonError::Operation(error))
        }
    }
}

/// Keep an installer failure's own code; everything else is an apply error.
fn apply_error(error: ApplyError) -> DaemonError {
    match error {
        ApplyError::Install(error) => DaemonError::Operation(error),
        other => DaemonError::Apply(Box::new(other)),
    }
}
