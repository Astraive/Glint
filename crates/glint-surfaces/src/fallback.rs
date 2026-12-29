//! Portable selection and backend recovery for one requested surface.

use std::fmt;

use crate::{
    BackendError, BackendErrorKind, BackendSurface, ReservationDecision, ReservationDeferral,
    SurfaceBackend, SurfaceDefinition, SurfaceGrants, check_surface, plan_reservation,
};

/// The package supplying a selected surface, kept separate from its entry path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceSource {
    /// The selected theme.
    Theme,
    /// The built-in default theme.
    Default,
}

/// The result of selecting a surface without touching the backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceSelection<'a> {
    /// A compatible surface from its original package.
    Selected {
        /// Which package supplies the definition.
        source: SurfaceSource,
        /// The validated surface definition.
        definition: &'a SurfaceDefinition,
    },
    /// Neither package can supply this optional surface.
    Absent,
}

/// Neither package supplied a compatible definition for a required surface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequiredSurfaceUnavailable {
    /// The requested surface ID.
    pub surface_id: String,
    /// Why a supplied theme definition was rejected; none if missing.
    pub theme_error: Option<BackendError>,
    /// Why a supplied default definition was rejected; none if missing.
    pub default_error: Option<BackendError>,
}

impl fmt::Display for RequiredSurfaceUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "no compatible surface for {:?}", self.surface_id)
    }
}

impl std::error::Error for RequiredSurfaceUnavailable {}

fn by_id<'a>(id: &str, definitions: &'a [SurfaceDefinition]) -> Option<&'a SurfaceDefinition> {
    definitions.iter().find(|definition| definition.id == id)
}

/// Select the requested ID from the active theme, then the default theme.
///
/// The definitions must come from separately validated manifests. The caller
/// supplies a read-only compatibility check for each candidate and its source;
/// identical relative paths can belong to different packages. This does not
/// grant permissions or override the package-level capability gate. Optional
/// surface absence is distinct from a required surface being unavailable.
///
/// # Errors
///
/// Returns both rejection reasons if the required surface cannot be selected.
pub fn select_surface<'a>(
    id: &str,
    theme: &'a [SurfaceDefinition],
    defaults: &'a [SurfaceDefinition],
    optional: bool,
    compatible: impl Fn(SurfaceSource, &SurfaceDefinition) -> Result<(), BackendError>,
) -> Result<SurfaceSelection<'a>, RequiredSurfaceUnavailable> {
    let mut reasons = [None, None];
    for (index, (source, definitions)) in [
        (SurfaceSource::Theme, theme),
        (SurfaceSource::Default, defaults),
    ]
    .into_iter()
    .enumerate()
    {
        if let Some(definition) = by_id(id, definitions) {
            match compatible(source, definition) {
                Ok(()) => return Ok(SurfaceSelection::Selected { source, definition }),
                Err(error) => reasons[index] = Some(error),
            }
        }
    }

    if optional {
        Ok(SurfaceSelection::Absent)
    } else {
        let [theme_error, default_error] = reasons;
        Err(RequiredSurfaceUnavailable {
            surface_id: id.to_owned(),
            theme_error,
            default_error,
        })
    }
}

/// A single recovery attempt triggered by a renderer crash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashDiagnostic {
    /// The surface ID reported by the crash handler.
    pub surface_id: String,
    /// The state reached by recovery, including any backend failures.
    pub outcome: RecoveryOutcome,
}

/// What happened to the backend allocation during crash recovery.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RecoveryOutcome {
    /// A compatible default backend allocation is visible.
    Recovered(BackendSurface),
    /// The default itself crashed; its allocation was released, not reopened.
    DefaultCrashed,
    /// The crashed allocation was released but there was no usable default.
    /// Carries the rejection for an existing candidate, or none when missing.
    NoCompatibleDefault(Option<BackendError>),
    /// Releasing the crashed allocation failed, so no replacement was tried.
    UnmountFailed(BackendError),
    /// Creating or showing the default failed.
    RecoveryFailed {
        /// The create or show failure.
        error: BackendError,
        /// A failed cleanup after show failed; the hidden allocation still exists.
        cleanup_error: Option<BackendError>,
    },
}

/// Release a crashed allocation and, for a non-default source, try its
/// compatible default once. Always returns a typed diagnostic for the caller.
///
/// Call with the source recorded at selection time and the validated bundled
/// definitions. The caller owns renderer/package handling and diagnostic
/// routing; this function only drives the backend's surface lifecycle.
/// A default that reserves work area must pass reservation preflight before
/// allocation. Recovery never applies a non-reserving alternative on its own.
pub fn recover_surface(
    backend: &mut impl SurfaceBackend,
    id: &str,
    crashed_source: SurfaceSource,
    defaults: &[SurfaceDefinition],
    compatible: impl Fn(SurfaceSource, &SurfaceDefinition) -> Result<(), BackendError>,
) -> CrashDiagnostic {
    let outcome = recover(backend, id, crashed_source, defaults, compatible);
    CrashDiagnostic {
        surface_id: id.to_owned(),
        outcome,
    }
}

fn recover(
    backend: &mut impl SurfaceBackend,
    id: &str,
    crashed_source: SurfaceSource,
    defaults: &[SurfaceDefinition],
    compatible: impl Fn(SurfaceSource, &SurfaceDefinition) -> Result<(), BackendError>,
) -> RecoveryOutcome {
    if let Err(error) = backend.destroy(id) {
        return RecoveryOutcome::UnmountFailed(error);
    }
    if crashed_source == SurfaceSource::Default {
        return RecoveryOutcome::DefaultCrashed;
    }
    let Some(default) = by_id(id, defaults) else {
        return RecoveryOutcome::NoCompatibleDefault(None);
    };
    // The default theme is part of Glint, so the user need not allow it.
    let layer = match check_surface(default, SurfaceGrants::ALL, backend.marks_surfaces())
        .map_err(|refusal| BackendError::new(refusal.kind(), refusal.to_string()))
        .and_then(|layer| {
            backend.check_placement(default.placement.kind)?;
            compatible(SurfaceSource::Default, default)?;
            check_recovery_reservation(backend, default)?;
            Ok(layer)
        }) {
        Ok(layer) => layer,
        Err(error) => return RecoveryOutcome::NoCompatibleDefault(Some(error)),
    };
    if let Err(error) = backend.create(default, layer, None) {
        return RecoveryOutcome::RecoveryFailed {
            error,
            cleanup_error: None,
        };
    }
    match backend.show(id) {
        Ok(surface) => RecoveryOutcome::Recovered(surface),
        Err(error) => RecoveryOutcome::RecoveryFailed {
            error,
            cleanup_error: backend.destroy(id).err(),
        },
    }
}

fn check_recovery_reservation(
    backend: &dyn SurfaceBackend,
    default: &SurfaceDefinition,
) -> Result<(), BackendError> {
    if !default.behavior.reserve_work_area {
        return Ok(());
    }
    let observation = backend.observe_reservation(default)?;
    let (kind, detail) = match plan_reservation(default, observation, backend) {
        ReservationDecision::MayAttempt => return Ok(()),
        ReservationDecision::Offer(alternative) => {
            return Err(BackendError::new(
                BackendErrorKind::Unavailable,
                format!(
                    "work-area conflict; non-reserving {alternative} requires explicit selection"
                ),
            ));
        }
        ReservationDecision::Deferred(ReservationDeferral::ObservationUnavailable) => (
            BackendErrorKind::Unavailable,
            "work-area reservation availability could not be observed",
        ),
        ReservationDecision::Deferred(ReservationDeferral::RequestedPlacementUnsupported) => (
            BackendErrorKind::Unsupported,
            "requested reserving placement is unsupported",
        ),
        ReservationDecision::Deferred(ReservationDeferral::NoSafeAlternative) => (
            BackendErrorKind::Unavailable,
            "work-area conflict; no non-reserving alternative is available",
        ),
        ReservationDecision::NotRequested => (
            BackendErrorKind::Unavailable,
            "work-area policy did not permit a reservation attempt",
        ),
    };
    Err(BackendError::new(kind, detail))
}
