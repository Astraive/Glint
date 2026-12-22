//! The shell's service contract and its in-process implementation.

use std::fmt;

use glint_surfaces::{
    PlacementKind, ReservationDecision, ReservationDeferral, SurfaceDefinition, plan_reservation,
};

use crate::{BackendError, BackendErrorKind, SurfaceBackend};

/// What the shell is asked to present: a theme's resolved surfaces. Plain
/// data, so the request crosses a process boundary unchanged after COR-007.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PresentRequest {
    /// Manifest `id` of the theme.
    pub theme_id: String,
    /// Manifest `version`.
    pub version: String,
    /// Surfaces to open, in order. The daemon has already removed surfaces
    /// whose required capability is unusable.
    pub surfaces: Vec<SurfaceDefinition>,
}

impl PresentRequest {
    /// A request.
    pub fn new(
        theme_id: impl Into<String>,
        version: impl Into<String>,
        surfaces: Vec<SurfaceDefinition>,
    ) -> Self {
        Self {
            theme_id: theme_id.into(),
            version: version.into(),
            surfaces,
        }
    }
}

/// A surface that failed to open or close.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SurfaceFailure {
    /// The surface ID.
    pub id: String,
    /// The backend's error.
    pub error: BackendError,
}

/// A non-reserving placement suggested after an observed conflict. An offer
/// is not a reservation, a user choice, or a change to the requested placement.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReservationOffer {
    /// ID of the surface whose original reservation was not attempted.
    pub id: String,
    /// Non-reserving candidate; it still needs user selection and validation.
    pub alternative: PlacementKind,
}

/// What [`ShellService::present`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PresentReport {
    /// The backend's name.
    pub backend: String,
    /// Surfaces opened, in order.
    pub opened: Vec<String>,
    /// Surfaces holding a work-area reservation.
    pub reservations: usize,
    /// Alternatives offered before allocation. Each offered surface is also
    /// reported as unavailable for its requested reserving placement.
    pub reservation_offers: Vec<ReservationOffer>,
    /// Per-surface failures. If showing and rollback both fail, both errors
    /// are listed in order and the hidden allocation is retained for cleanup.
    pub failed: Vec<SurfaceFailure>,
}

/// What [`ShellService::close_all`] released.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct CloseReport {
    /// Surfaces closed, in reverse opening order.
    pub closed: Vec<String>,
    /// Work-area reservations released.
    pub reservations_released: usize,
    /// Surfaces the backend failed to close.
    pub failed: Vec<SurfaceFailure>,
}

impl CloseReport {
    /// True when every surface and reservation was released.
    pub fn is_complete(&self) -> bool {
        self.failed.is_empty()
    }
}

/// Where the shell is in its lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ShellStatus {
    /// Nothing presented.
    Idle,
    /// Surfaces are presented.
    Presenting,
    /// Closed for good.
    Closed,
}

/// Every way a shell call can fail.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ShellError {
    /// The call does not fit the shell's status.
    InvalidState {
        /// The call.
        step: &'static str,
        /// The status it found.
        status: ShellStatus,
    },
    /// Some surfaces or reservations could not be released.
    CloseIncomplete(CloseReport),
}

impl ShellError {
    /// A stable code (`GLINT_SHELL_*`).
    pub const fn code(&self) -> &'static str {
        match self {
            ShellError::InvalidState { .. } => "GLINT_SHELL_INVALID_STATE",
            ShellError::CloseIncomplete(_) => "GLINT_SHELL_CLOSE_INCOMPLETE",
        }
    }
}

impl fmt::Display for ShellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ShellError::InvalidState { step, status } => {
                write!(f, "{step} is not allowed while the shell is {status:?}")
            }
            ShellError::CloseIncomplete(report) => {
                let ids: Vec<&str> = report.failed.iter().map(|f| f.id.as_str()).collect();
                write!(f, "surfaces not released: {}", ids.join(", "))
            }
        }
    }
}

impl std::error::Error for ShellError {}

/// The shell's typed contract, driven by the core. In the MVP the core
/// holds a [`Shell`] directly; after the process split (COR-007) an IPC
/// client implements the same trait.
pub trait ShellService {
    /// Open a theme's surfaces. A surface the backend cannot open is
    /// reported in [`PresentReport::failed`], not returned as an error.
    ///
    /// # Errors
    ///
    /// [`ShellError::InvalidState`] unless the shell is idle.
    fn present(&mut self, request: PresentRequest) -> Result<PresentReport, ShellError>;

    /// Where the shell is in its lifecycle.
    fn status(&self) -> ShellStatus;

    /// Close every surface in reverse order and release every work-area
    /// reservation. Safe to call in any status; the shell is closed after.
    ///
    /// # Errors
    ///
    /// [`ShellError::CloseIncomplete`] listing what stayed open.
    fn close_all(&mut self) -> Result<CloseReport, ShellError>;
}

#[derive(Debug, Clone)]
struct OpenSurface {
    id: String,
    reserves_work_area: bool,
}

/// The shell over a [`SurfaceBackend`].
#[derive(Debug)]
pub struct Shell<B> {
    backend: B,
    open: Vec<OpenSurface>,
    status: ShellStatus,
}

impl<B: SurfaceBackend> Shell<B> {
    /// A shell presenting through `backend`.
    pub fn new(backend: B) -> Self {
        Self {
            backend,
            open: Vec::new(),
            status: ShellStatus::Idle,
        }
    }

    /// The backend.
    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// IDs of allocations still owned, including pending cleanup, in creation order.
    pub fn open_surfaces(&self) -> Vec<&str> {
        self.open
            .iter()
            .map(|surface| surface.id.as_str())
            .collect()
    }
}

// Observe only explicit reservation requests, before create/show. The planner
// can recommend a different placement but must not silently apply it.
fn check_reservation(
    backend: &dyn SurfaceBackend,
    definition: &SurfaceDefinition,
    offers: &mut Vec<ReservationOffer>,
) -> Result<(), BackendError> {
    if !definition.behavior.reserve_work_area {
        return Ok(());
    }
    let observation = backend.observe_reservation(definition)?;
    let (kind, detail) = match plan_reservation(definition, observation, backend) {
        ReservationDecision::MayAttempt | ReservationDecision::NotRequested => return Ok(()),
        ReservationDecision::Offer(alternative) => {
            offers.push(ReservationOffer {
                id: definition.id.clone(),
                alternative,
            });
            (
                BackendErrorKind::Unavailable,
                "work-area conflict; a non-reserving alternative was offered",
            )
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
        _ => (
            BackendErrorKind::Unavailable,
            "work-area policy did not approve a reservation attempt",
        ),
    };
    Err(BackendError::new(kind, detail))
}

impl<B: SurfaceBackend> ShellService for Shell<B> {
    fn present(&mut self, request: PresentRequest) -> Result<PresentReport, ShellError> {
        if self.status != ShellStatus::Idle {
            return Err(ShellError::InvalidState {
                step: "present",
                status: self.status,
            });
        }
        let mut report = PresentReport {
            backend: self.backend.name().to_owned(),
            opened: Vec::new(),
            reservations: 0,
            reservation_offers: Vec::new(),
            failed: Vec::new(),
        };
        for definition in &request.surfaces {
            let id = &definition.id;
            if let Err(error) =
                check_reservation(&self.backend, definition, &mut report.reservation_offers)
                    .and_then(|()| self.backend.check_placement(definition.placement.kind))
                    .and_then(|()| self.backend.create(definition))
            {
                report.failed.push(SurfaceFailure {
                    id: id.clone(),
                    error,
                });
                continue;
            }
            let reserves_work_area = match self.backend.show(id) {
                Ok(surface) => {
                    report.opened.push(id.clone());
                    report.reservations += usize::from(surface.reserves_work_area);
                    surface.reserves_work_area
                }
                Err(error) => {
                    report.failed.push(SurfaceFailure {
                        id: id.clone(),
                        error,
                    });
                    match self.backend.destroy(id) {
                        Ok(()) => continue,
                        Err(error) => report.failed.push(SurfaceFailure {
                            id: id.clone(),
                            error,
                        }),
                    }
                    false // create allocated a hidden surface; show did not succeed
                }
            };
            self.open.push(OpenSurface {
                id: id.clone(),
                reserves_work_area,
            });
        }
        self.status = ShellStatus::Presenting;
        Ok(report)
    }

    fn status(&self) -> ShellStatus {
        self.status
    }

    fn close_all(&mut self) -> Result<CloseReport, ShellError> {
        let mut report = CloseReport::default();
        let mut pending = Vec::new();
        while let Some(surface) = self.open.pop() {
            match self.backend.destroy(&surface.id) {
                Ok(()) => {
                    report.reservations_released += usize::from(surface.reserves_work_area);
                    report.closed.push(surface.id);
                }
                Err(error) => {
                    report.failed.push(SurfaceFailure {
                        id: surface.id.clone(),
                        error,
                    });
                    pending.push(surface);
                }
            }
        }
        pending.reverse();
        self.open = pending;
        self.status = ShellStatus::Closed;
        if report.is_complete() {
            Ok(report)
        } else {
            Err(ShellError::CloseIncomplete(report))
        }
    }
}
