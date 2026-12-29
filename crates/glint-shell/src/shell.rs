//! The shell's service contract and its in-process implementation.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use glint_surfaces::{
    DesktopContext, DisplayPlace, FullscreenPolicy, MAX_SURFACES, PlacementKind, PolicyRefusal,
    ReservationDecision, ReservationDeferral, SurfaceContent, SurfaceDefinition, SurfaceEvent,
    SurfaceGrants, SurfaceLayer, SurfacePlaces, check_surface, plan_reservation,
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
    /// What the user allowed each surface, by ID. A surface without an entry
    /// may neither stay above other windows nor take the keyboard.
    pub grants: BTreeMap<String, SurfaceGrants>,
    /// The user's places for single monitors and workspaces, by surface ID
    /// (PRF-005). They count while the host says which monitors there are.
    pub places: BTreeMap<String, SurfacePlaces>,
    /// The release behind each surface's page, by ID. Only a host that shows
    /// pages needs it.
    pub contents: BTreeMap<String, Arc<SurfaceContent>>,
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
            grants: BTreeMap::new(),
            places: BTreeMap::new(),
            contents: BTreeMap::new(),
        }
    }

    /// With the user's grants, by surface ID.
    #[must_use]
    pub fn with_grants(mut self, grants: BTreeMap<String, SurfaceGrants>) -> Self {
        self.grants = grants;
        self
    }

    /// With the user's places for single monitors and workspaces, by surface ID.
    #[must_use]
    pub fn with_places(mut self, places: BTreeMap<String, SurfacePlaces>) -> Self {
        self.places = places;
        self
    }

    /// With the releases behind the pages, by surface ID.
    #[must_use]
    pub fn with_contents(mut self, contents: BTreeMap<String, Arc<SurfaceContent>>) -> Self {
        self.contents = contents;
        self
    }

    fn places_of(&self, id: &str) -> SurfacePlaces {
        self.places.get(id).cloned().unwrap_or_default()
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

impl SurfaceFailure {
    /// `error` for the surface with this ID.
    pub fn new(id: impl Into<String>, error: BackendError) -> Self {
        Self {
            id: id.into(),
            error,
        }
    }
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
    /// Surfaces opened, in order. Those that can be dismissed are ready but
    /// hidden until somebody asks for them.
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
    /// Switched off by the user (SRF-005): nothing is open and nothing opens
    /// until [`ShellService::resume`].
    Disabled,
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
    /// A staged presentation could not open every surface. The staged
    /// surfaces were released and the presented ones are shown as before.
    StageFailed(PresentReport),
}

impl ShellError {
    /// A stable code (`GLINT_SHELL_*`).
    pub const fn code(&self) -> &'static str {
        match self {
            ShellError::InvalidState { .. } => "GLINT_SHELL_INVALID_STATE",
            ShellError::CloseIncomplete(_) => "GLINT_SHELL_CLOSE_INCOMPLETE",
            ShellError::StageFailed(_) => "GLINT_SHELL_STAGE_FAILED",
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
            ShellError::StageFailed(report) => {
                let failures: Vec<String> = report
                    .failed
                    .iter()
                    .map(|f| format!("{} ({})", f.id, f.error))
                    .collect();
                write!(f, "surfaces not opened: {}", failures.join(", "))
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

    /// Open the surfaces of `request` beside the presented ones, which stay
    /// allocated until [`promote`](Self::promote). All new surfaces are
    /// allocated hidden first; presented ones that hold a work-area
    /// reservation are hidden just before the new ones show, so both never
    /// compete for the same edge.
    ///
    /// Unless `partial`, one surface that cannot open fails the stage and
    /// undoes it. With `partial`, failures are reported and the rest open.
    /// While the shell is [disabled](Self::disable) nothing is opened and the
    /// report is empty, so the user can still change the theme; it is shown by
    /// the next [`present`](Self::present).
    ///
    /// # Errors
    ///
    /// [`ShellError::StageFailed`], or [`ShellError::InvalidState`] when the
    /// shell is closed or already holds a stage.
    fn stage(
        &mut self,
        request: PresentRequest,
        partial: bool,
    ) -> Result<PresentReport, ShellError>;

    /// Make the staged surfaces the presented ones and close the previous
    /// ones. A previous surface that cannot be closed is reported and kept
    /// for [`close_all`](Self::close_all). Does nothing without a stage.
    fn promote(&mut self) -> CloseReport;

    /// Close the staged surfaces and show the previous ones as before.
    /// Returns what failed. Does nothing without a stage.
    fn discard(&mut self) -> Vec<SurfaceFailure>;

    /// Where the shell is in its lifecycle.
    fn status(&self) -> ShellStatus;

    /// Follow the user's choice for applications that fill the screen.
    /// Returns surfaces that failed to hide or show.
    fn set_fullscreen_policy(&mut self, policy: FullscreenPolicy) -> Vec<SurfaceFailure>;

    /// The host saw the desktop change. Hides every surface, and gives its
    /// reservation back, while the policy says so or the session is locked, and
    /// shows them again after. Returns those that failed; the next call tries
    /// them again.
    ///
    /// Where the host names its monitors, every surface is put on those that
    /// the profile gives it for this workspace (PRF-005), and hidden while that
    /// is none. A monitor that is unplugged takes nothing with it.
    fn desktop_changed(&mut self, desktop: DesktopContext) -> Vec<SurfaceFailure>;

    /// Theme code asks for one of its surfaces. Only a surface that is part of
    /// the presentation is shown; no request creates a window.
    ///
    /// # Errors
    ///
    /// `permission-denied` for a surface the theme does not declare or that was
    /// not opened, or the backend's error.
    fn show_surface(&mut self, id: &str) -> Result<(), BackendError>;

    /// Theme code closes one of its surfaces, or Escape does. The window stays
    /// allocated and hidden.
    ///
    /// # Errors
    ///
    /// As [`show_surface`](Self::show_surface).
    fn hide_surface(&mut self, id: &str) -> Result<(), BackendError>;

    /// Show a surface, or hide it when it is wanted already.
    ///
    /// # Errors
    ///
    /// As [`show_surface`](Self::show_surface).
    fn toggle_surface(&mut self, id: &str) -> Result<(), BackendError>;

    /// The renderer of a presented surface died (RND-004). Its window and
    /// reservation are released at once; the surface stays part of the
    /// presentation until [`reload_surface`](Self::reload_surface). Returns
    /// `false` when it was lost already: one more report of the same death.
    ///
    /// # Errors
    ///
    /// As [`show_surface`](Self::show_surface).
    fn renderer_lost(&mut self, id: &str) -> Result<bool, BackendError>;

    /// Open a surface again whose renderer was [lost](Self::renderer_lost), as
    /// it was wanted then. Does nothing for any other surface.
    ///
    /// # Errors
    ///
    /// The backend's error; the surface stays closed.
    fn reload_surface(&mut self, id: &str) -> Result<(), BackendError>;

    /// The user's emergency switch: close everything and open nothing until
    /// [`resume`](Self::resume). A surface that does not close is
    /// reported and tried again by [`close_all`](Self::close_all).
    fn disable(&mut self) -> CloseReport;

    /// End [`disable`](Self::disable); the caller presents again. Does nothing
    /// otherwise.
    fn resume(&mut self);

    /// Close every surface in reverse order and release every work-area
    /// reservation. Safe to call in any status; the shell is closed after.
    ///
    /// # Errors
    ///
    /// [`ShellError::CloseIncomplete`] listing what stayed open.
    fn close_all(&mut self) -> Result<CloseReport, ShellError>;

    /// What happened to the surfaces since the last call, in order.
    fn events(&mut self) -> Vec<SurfaceEvent>;

    /// The surface that a window named in an event belongs to, and the release
    /// behind it. `None` once it is closed.
    fn page(&self, page: &str) -> Option<(&str, &Arc<SurfaceContent>)>;

    /// Load the document that a window asked for, with a script of the host.
    ///
    /// # Errors
    ///
    /// The backend's error.
    fn load_page(&mut self, page: &str, script: &str) -> Result<(), BackendError>;

    /// Give a page a text.
    fn post(&mut self, page: &str, text: String);

    /// Why this host shows the bundled default theme only, if it does.
    fn bundled_only(&self) -> Option<String>;
}

#[derive(Debug, Clone)]
struct OpenSurface {
    id: String,
    /// The backend's allocation key: `id`, or `id#2` while a surface of the
    /// same ID is still allocated.
    key: String,
    reserves_work_area: bool,
    /// Hidden while a stage takes over its reservation or the desktop calls
    /// for it.
    suspended: bool,
    /// Wanted by the user. A surface that closes on Escape, on a click beside
    /// it or by itself starts out hidden and is shown when somebody asks for it.
    wanted: bool,
    /// What to allocate again after its renderer died.
    definition: SurfaceDefinition,
    layer: SurfaceLayer,
    /// Its renderer died, so nothing is allocated for it.
    lost: bool,
    /// The user's places for it on single monitors and workspaces.
    places: SurfacePlaces,
    /// The monitors the backend has it on; empty until it was told.
    placed: Vec<DisplayPlace>,
    content: Option<Arc<SurfaceContent>>,
}

/// Put `surface` where it belongs on the desktop as it is now. `false` when that
/// is nowhere, so it is not to be shown.
fn arrange(
    backend: &mut dyn SurfaceBackend,
    desktop: &DesktopContext,
    surface: &mut OpenSurface,
) -> Result<bool, BackendError> {
    if desktop.displays.displays.is_empty() {
        return Ok(true);
    }
    let wanted = surface
        .places
        .on(
            &surface.definition.placement,
            &desktop.displays,
            desktop.workspace,
        )
        .map_err(|error| BackendError::new(error.kind(), error.to_string()))?;
    if wanted.is_empty() {
        return Ok(false);
    }
    if wanted != surface.placed {
        backend.place(&surface.key, &wanted)?;
        surface.placed = wanted;
    }
    Ok(true)
}

/// Whether a surface is there from the start: a panel is; a launcher, and a
/// message that hides itself again, are not.
fn starts_shown(definition: &SurfaceDefinition) -> bool {
    definition.behavior.dismiss_on.is_empty() && definition.behavior.auto_hide_ms.is_none()
}

/// The shell over a [`SurfaceBackend`].
#[derive(Debug)]
pub struct Shell<B> {
    backend: B,
    open: Vec<OpenSurface>,
    staged: Option<Vec<OpenSurface>>,
    status: ShellStatus,
    policy: FullscreenPolicy,
    desktop: DesktopContext,
}

impl<B: SurfaceBackend> Shell<B> {
    /// A shell presenting through `backend`.
    pub fn new(backend: B) -> Self {
        Self {
            backend,
            open: Vec::new(),
            staged: None,
            status: ShellStatus::Idle,
            policy: FullscreenPolicy::default(),
            desktop: DesktopContext::default(),
        }
    }

    fn hidden(&self) -> bool {
        self.policy.hides(&self.desktop)
    }

    /// Hide or show every open surface that is not as the desktop wants it.
    fn follow_desktop(&mut self) -> Vec<SurfaceFailure> {
        let hide = self.hidden();
        let mut failed = Vec::new();
        for surface in &mut self.open {
            if surface.lost {
                continue;
            }
            let mut hide = hide || !surface.wanted;
            if !hide {
                hide = match arrange(&mut self.backend, &self.desktop, surface) {
                    Ok(somewhere) => !somewhere,
                    Err(error) => {
                        failed.push(SurfaceFailure {
                            id: surface.id.clone(),
                            error,
                        });
                        true
                    }
                };
            }
            if surface.suspended == hide {
                continue;
            }
            let shown = if hide {
                self.backend.hide(&surface.key).map(|()| false)
            } else {
                self.backend
                    .show(&surface.key)
                    .map(|shown| shown.reserves_work_area)
            };
            match shown {
                Ok(reserves_work_area) => {
                    surface.suspended = hide;
                    surface.reserves_work_area = reserves_work_area;
                }
                Err(error) => failed.push(SurfaceFailure {
                    id: surface.id.clone(),
                    error,
                }),
            }
        }
        failed
    }

    /// The rules every surface has to pass before it is allocated, and the
    /// layer it may have.
    fn admit<'r>(
        &self,
        request: &'r PresentRequest,
        definition: &'r SurfaceDefinition,
        seen: &mut BTreeSet<&'r str>,
    ) -> Result<SurfaceLayer, BackendError> {
        let grants = request.grants.get(&definition.id).copied();
        let allowed = if !seen.insert(&definition.id) {
            Err(PolicyRefusal::Duplicate)
        } else if seen.len() > MAX_SURFACES {
            Err(PolicyRefusal::TooMany)
        } else {
            check_surface(
                definition,
                grants.unwrap_or_default(),
                self.backend.marks_surfaces(),
            )
        };
        allowed.map_err(|refusal| BackendError::new(refusal.kind(), refusal.to_string()))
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

    /// An allocation key for `id` that no open surface uses.
    fn free_key(&self, id: &str) -> String {
        let taken = |key: &str| self.open.iter().any(|surface| surface.key == key);
        if !taken(id) {
            return id.to_owned();
        }
        (2u32..)
            .map(|n| format!("{id}#{n}"))
            .find(|key| !taken(key))
            .unwrap_or_else(|| id.to_owned())
    }

    fn release_all(&mut self) -> CloseReport {
        let mut surfaces = std::mem::take(&mut self.open);
        surfaces.extend(self.staged.take().unwrap_or_default());
        let (report, pending) = self.destroy(surfaces);
        self.open = pending;
        report
    }

    /// Destroy `surfaces` in reverse order. Those the backend cannot destroy
    /// are reported and come back in opening order.
    fn destroy(&mut self, mut surfaces: Vec<OpenSurface>) -> (CloseReport, Vec<OpenSurface>) {
        let mut report = CloseReport::default();
        let mut pending = Vec::new();
        while let Some(surface) = surfaces.pop() {
            if surface.lost {
                continue;
            }
            match self.backend.destroy(&surface.key) {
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
        (report, pending)
    }
}

fn undeclared() -> BackendError {
    let refusal = PolicyRefusal::Undeclared;
    BackendError::new(refusal.kind(), refusal.to_string())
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
        let hidden = self.hidden();
        let mut seen = BTreeSet::new();
        for definition in &request.surfaces {
            let id = &definition.id;
            let layer = match self
                .admit(&request, definition, &mut seen)
                .and_then(|layer| {
                    check_reservation(&self.backend, definition, &mut report.reservation_offers)?;
                    self.backend.check_placement(definition.placement.kind)?;
                    self.backend
                        .create(definition, layer, request.contents.get(id))?;
                    Ok(layer)
                }) {
                Ok(layer) => layer,
                Err(error) => {
                    report.failed.push(SurfaceFailure {
                        id: id.clone(),
                        error,
                    });
                    continue;
                }
            };
            let wanted = starts_shown(definition);
            let mut surface = OpenSurface {
                id: id.clone(),
                key: id.clone(),
                reserves_work_area: false,
                suspended: true,
                wanted,
                definition: definition.clone(),
                layer,
                lost: false,
                places: request.places_of(id),
                placed: Vec::new(),
                content: request.contents.get(id).cloned(),
            };
            let somewhere = if hidden || !wanted {
                Ok(false)
            } else {
                arrange(&mut self.backend, &self.desktop, &mut surface)
            };
            if somewhere == Ok(false) {
                report.opened.push(id.clone());
                self.open.push(surface);
                continue;
            }
            surface.suspended = false;
            surface.reserves_work_area = match somewhere.and_then(|_| self.backend.show(id)) {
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
            self.open.push(surface);
        }
        self.status = ShellStatus::Presenting;
        Ok(report)
    }

    fn status(&self) -> ShellStatus {
        self.status
    }

    fn stage(
        &mut self,
        request: PresentRequest,
        partial: bool,
    ) -> Result<PresentReport, ShellError> {
        if self.status == ShellStatus::Closed || self.staged.is_some() {
            return Err(ShellError::InvalidState {
                step: "stage",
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
        if self.status == ShellStatus::Disabled {
            // The change goes through; the user's switch keeps the screen empty.
            self.staged = Some(Vec::new());
            return Ok(report);
        }
        // 1. Allocate everything hidden: a failure here touches nothing the
        // user sees.
        let mut hidden = Vec::new();
        let mut seen = BTreeSet::new();
        for definition in &request.surfaces {
            let mut allocation = definition.clone();
            allocation.id = self.free_key(&definition.id);
            match self
                .admit(&request, definition, &mut seen)
                .and_then(|layer| {
                    self.backend.check_placement(allocation.placement.kind)?;
                    self.backend.create(
                        &allocation,
                        layer,
                        request.contents.get(&definition.id),
                    )?;
                    Ok(layer)
                }) {
                Ok(layer) => hidden.push((definition, allocation.id, layer)),
                Err(error) => report.failed.push(SurfaceFailure {
                    id: definition.id.clone(),
                    error,
                }),
            }
        }
        let allocated = |definition: &SurfaceDefinition, key: &str, layer| OpenSurface {
            id: definition.id.clone(),
            key: key.to_owned(),
            reserves_work_area: false,
            suspended: false,
            wanted: starts_shown(definition),
            definition: definition.clone(),
            layer,
            lost: false,
            places: request.places_of(&definition.id),
            placed: Vec::new(),
            content: request.contents.get(&definition.id).cloned(),
        };
        if !report.failed.is_empty() && !partial {
            self.staged = Some(
                hidden
                    .iter()
                    .map(|(definition, key, layer)| allocated(definition, key, *layer))
                    .collect(),
            );
            report.failed.extend(self.discard());
            return Err(ShellError::StageFailed(report));
        }
        // 2. Free the work area the new surfaces are about to ask for.
        if hidden
            .iter()
            .any(|(definition, ..)| definition.behavior.reserve_work_area)
        {
            for surface in &mut self.open {
                if surface.reserves_work_area {
                    match self.backend.hide(&surface.key) {
                        Ok(()) => surface.suspended = true,
                        Err(error) => report.failed.push(SurfaceFailure {
                            id: surface.id.clone(),
                            error,
                        }),
                    }
                }
            }
        }
        // 3. Show, unless the desktop calls for hiding everything.
        let stay_hidden = self.hidden();
        let mut staged = Vec::new();
        for (definition, key, layer) in &hidden {
            let mut surface = allocated(definition, key, *layer);
            let somewhere = if stay_hidden || !surface.wanted {
                Ok(false)
            } else {
                arrange(&mut self.backend, &self.desktop, &mut surface)
            };
            if somewhere == Ok(false) {
                surface.suspended = true;
                report.opened.push(definition.id.clone());
                staged.push(surface);
                continue;
            }
            let shown = somewhere
                .and_then(|_| {
                    check_reservation(&self.backend, definition, &mut report.reservation_offers)
                })
                .and_then(|()| self.backend.show(key));
            match shown {
                Ok(shown) => {
                    surface.reserves_work_area = shown.reserves_work_area;
                    report.reservations += usize::from(shown.reserves_work_area);
                    report.opened.push(definition.id.clone());
                }
                Err(error) => {
                    report.failed.push(SurfaceFailure {
                        id: definition.id.clone(),
                        error,
                    });
                    match self.backend.destroy(key) {
                        Ok(()) => continue,
                        Err(error) => report.failed.push(SurfaceFailure {
                            id: definition.id.clone(),
                            error,
                        }),
                    }
                }
            }
            staged.push(surface);
        }
        self.staged = Some(staged);
        if !report.failed.is_empty() && !partial {
            report.failed.extend(self.discard());
            return Err(ShellError::StageFailed(report));
        }
        Ok(report)
    }

    fn promote(&mut self) -> CloseReport {
        let Some(staged) = self.staged.take() else {
            return CloseReport::default();
        };
        let previous = std::mem::take(&mut self.open);
        let (report, pending) = self.destroy(previous);
        self.open = pending;
        self.open.extend(staged);
        if self.status != ShellStatus::Disabled {
            self.status = ShellStatus::Presenting;
        }
        report
    }

    fn discard(&mut self) -> Vec<SurfaceFailure> {
        let Some(staged) = self.staged.take() else {
            return Vec::new();
        };
        let (closed, pending) = self.destroy(staged);
        let mut failed = closed.failed;
        let stay_hidden = self.hidden();
        for surface in &mut self.open {
            if surface.suspended && surface.wanted && !stay_hidden && !surface.lost {
                let shown = match arrange(&mut self.backend, &self.desktop, surface) {
                    Ok(false) => continue,
                    Ok(true) => self.backend.show(&surface.key),
                    Err(error) => Err(error),
                };
                match shown {
                    Ok(shown) => {
                        surface.suspended = false;
                        surface.reserves_work_area = shown.reserves_work_area;
                    }
                    Err(error) => failed.push(SurfaceFailure {
                        id: surface.id.clone(),
                        error,
                    }),
                }
            }
        }
        // Kept so that closing the shell tries again.
        self.open.extend(pending);
        failed
    }

    fn set_fullscreen_policy(&mut self, policy: FullscreenPolicy) -> Vec<SurfaceFailure> {
        self.policy = policy;
        self.follow_desktop()
    }

    fn desktop_changed(&mut self, desktop: DesktopContext) -> Vec<SurfaceFailure> {
        if self.desktop.displays != desktop.displays {
            // The same places can be other bounds now.
            for surface in &mut self.open {
                surface.placed.clear();
            }
        }
        self.desktop = desktop;
        self.follow_desktop()
    }

    fn show_surface(&mut self, id: &str) -> Result<(), BackendError> {
        let hidden = self.hidden();
        let Some(surface) = self.open.iter_mut().find(|surface| surface.id == id) else {
            return Err(undeclared());
        };
        surface.wanted = true;
        if hidden || surface.lost {
            // It comes back with the others.
            return Ok(());
        }
        if !arrange(&mut self.backend, &self.desktop, surface)? {
            // It comes back where the user wants it.
            return Ok(());
        }
        let shown = self.backend.show(&surface.key)?;
        surface.suspended = false;
        surface.reserves_work_area = shown.reserves_work_area;
        Ok(())
    }

    fn hide_surface(&mut self, id: &str) -> Result<(), BackendError> {
        let Some(surface) = self.open.iter_mut().find(|surface| surface.id == id) else {
            return Err(undeclared());
        };
        surface.wanted = false;
        if !surface.suspended {
            self.backend.hide(&surface.key)?;
            surface.suspended = true;
            surface.reserves_work_area = false;
        }
        Ok(())
    }

    fn toggle_surface(&mut self, id: &str) -> Result<(), BackendError> {
        if self
            .open
            .iter()
            .any(|surface| surface.id == id && surface.wanted)
        {
            self.hide_surface(id)
        } else {
            self.show_surface(id)
        }
    }

    fn renderer_lost(&mut self, id: &str) -> Result<bool, BackendError> {
        let Some(surface) = self.open.iter_mut().find(|surface| surface.id == id) else {
            return Err(undeclared());
        };
        if surface.lost {
            return Ok(false);
        }
        self.backend.destroy(&surface.key)?;
        surface.lost = true;
        surface.placed.clear();
        surface.suspended = true;
        surface.reserves_work_area = false;
        Ok(true)
    }

    fn reload_surface(&mut self, id: &str) -> Result<(), BackendError> {
        let hidden = self.hidden();
        let Some(surface) = self
            .open
            .iter_mut()
            .find(|surface| surface.id == id && surface.lost)
        else {
            return Ok(());
        };
        let mut allocation = surface.definition.clone();
        allocation.id.clone_from(&surface.key);
        self.backend
            .create(&allocation, surface.layer, surface.content.as_ref())?;
        surface.lost = false;
        if surface.wanted && !hidden && arrange(&mut self.backend, &self.desktop, surface)? {
            let shown = self.backend.show(&surface.key)?;
            surface.suspended = false;
            surface.reserves_work_area = shown.reserves_work_area;
        }
        Ok(())
    }

    fn disable(&mut self) -> CloseReport {
        if self.status == ShellStatus::Closed {
            return CloseReport::default();
        }
        let report = self.release_all();
        self.status = ShellStatus::Disabled;
        report
    }

    fn resume(&mut self) {
        if self.status == ShellStatus::Disabled {
            self.status = ShellStatus::Idle;
        }
    }

    fn close_all(&mut self) -> Result<CloseReport, ShellError> {
        let report = self.release_all();
        self.status = ShellStatus::Closed;
        if report.is_complete() {
            Ok(report)
        } else {
            Err(ShellError::CloseIncomplete(report))
        }
    }

    fn events(&mut self) -> Vec<SurfaceEvent> {
        self.backend.events()
    }

    fn page(&self, page: &str) -> Option<(&str, &Arc<SurfaceContent>)> {
        // One window per display: `panel@<display>`.
        let key = page.split('@').next()?;
        self.open
            .iter()
            .chain(self.staged.iter().flatten())
            .find(|surface| surface.key == key)
            .and_then(|surface| Some((surface.id.as_str(), surface.content.as_ref()?)))
    }

    fn load_page(&mut self, page: &str, script: &str) -> Result<(), BackendError> {
        self.backend.load(page, script)
    }

    fn post(&mut self, page: &str, text: String) {
        self.backend.post(page, text);
    }

    fn bundled_only(&self) -> Option<String> {
        self.backend.bundled_only()
    }
}
