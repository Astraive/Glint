//! Portable host placement discovery and surface lifecycle.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::{
    DisplayPlace, PlacementKind, ReservationObservation, SurfaceContent, SurfaceDefinition,
    SurfaceEvent, SurfaceLayer,
};

/// The broad class of a backend failure, matching Glint's error
/// distinctions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BackendErrorKind {
    /// This backend cannot host the surface on this platform or session.
    Unsupported,
    /// The OS refused (for example a compositor permission).
    PermissionDenied,
    /// The backend is not available right now.
    Unavailable,
    /// The backend did not answer in time.
    Timeout,
    /// Anything else.
    Failure,
}

impl BackendErrorKind {
    /// A stable kebab-case name.
    pub const fn as_str(self) -> &'static str {
        match self {
            BackendErrorKind::Unsupported => "unsupported",
            BackendErrorKind::PermissionDenied => "permission-denied",
            BackendErrorKind::Unavailable => "unavailable",
            BackendErrorKind::Timeout => "timeout",
            BackendErrorKind::Failure => "failure",
        }
    }
}

/// A backend failure for one surface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendError {
    /// The class of failure.
    pub kind: BackendErrorKind,
    /// Human-readable detail (not stable).
    pub message: String,
}

impl BackendError {
    /// A new error.
    pub fn new(kind: BackendErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

impl fmt::Display for BackendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.kind.as_str(), self.message)
    }
}

impl std::error::Error for BackendError {}

/// What a backend reports when a surface becomes visible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct BackendSurface {
    /// Whether the surface reserved part of the desktop work area (an edge
    /// panel registered as an appbar or exclusive layer-shell zone). The
    /// reservation must be released when the surface is hidden or destroyed.
    pub reserves_work_area: bool,
}

impl BackendSurface {
    /// A surface report.
    pub fn new(reserves_work_area: bool) -> Self {
        Self { reserves_work_area }
    }
}

/// A host's capabilities and lifecycle for surface IDs. Placement support is
/// session-specific, not a promise of geometry, work-area or exact z-order.
/// On failure each operation leaves its previous state intact.
pub trait SurfaceBackend {
    /// Short backend name for diagnostics.
    fn name(&self) -> &str;

    /// Whether this host can attempt the placement. A positive result is not
    /// permission to show a surface, nor a guarantee the operation succeeds.
    fn supports_placement(&self, kind: PlacementKind) -> bool;

    /// Check placement before allocating or altering any surface.
    ///
    /// # Errors
    /// Returns [`BackendErrorKind::Unsupported`] if the placement isn't offered.
    fn check_placement(&self, kind: PlacementKind) -> Result<(), BackendError> {
        if self.supports_placement(kind) {
            Ok(())
        } else {
            Err(BackendError::new(
                BackendErrorKind::Unsupported,
                format!("{} does not support {kind} placement", self.name()),
            ))
        }
    }

    /// Whether this host draws Glint's mark on its surfaces: a strip with the
    /// Glint name and the theme's name, outside the renderer, where theme code
    /// can neither draw nor remove it. Without it the shell opens no surface
    /// that stays above others or takes the keyboard (SEC-003).
    fn marks_surfaces(&self) -> bool {
        false
    }

    /// Read the availability of a requested work-area reservation without
    /// creating, moving or displaying any surface. Backends that do not
    /// observe reservations must leave the default `Unknown` in place.
    /// An observation is not a grant and does not replace validation by the
    /// backend when it attempts the reservation.
    ///
    /// # Errors
    /// A typed error if the observation itself fails, such as a timeout.
    fn observe_reservation(
        &self,
        _definition: &SurfaceDefinition,
    ) -> Result<ReservationObservation, BackendError> {
        Ok(ReservationObservation::Unknown)
    }

    /// Allocate a hidden surface without acquiring a work-area reservation.
    /// `definition.id` is the allocation key the other calls use. While a
    /// new presentation is staged beside the current one the shell passes a
    /// second key (`panel#2`) for the same surface; `definition.kind` says
    /// what to render. `layer` is the highest the host may ever keep it, and
    /// `content` the release its page comes from. A host that shows pages asks
    /// for the document with [`SurfaceEvent::PageWanted`].
    ///
    /// # Errors
    /// Reject unsupported placement before mutation; never overwrite a live ID.
    fn create(
        &mut self,
        definition: &SurfaceDefinition,
        layer: SurfaceLayer,
        content: Option<&Arc<SurfaceContent>>,
    ) -> Result<(), BackendError>;

    /// Put an allocated surface on exactly these monitors, one window on each,
    /// at the bounds [`SurfacePlacement::resolve`](crate::SurfacePlacement::resolve)
    /// gives for the snapshot the host reported last. Never with an empty list:
    /// a surface that is on none is hidden. Called before it is shown, and
    /// again when the monitors, the workspace or the places change; only on a
    /// host that reports its monitors in
    /// [`DesktopContext::displays`](crate::DesktopContext::displays).
    ///
    /// # Errors
    /// A typed failure, including for an unknown ID. The default is a host that
    /// cannot do it.
    fn place(&mut self, _id: &str, _places: &[DisplayPlace]) -> Result<(), BackendError> {
        Err(BackendError::new(
            BackendErrorKind::Unsupported,
            format!("{} does not place surfaces on single monitors", self.name()),
        ))
    }

    /// Make an allocated surface visible, returning its current reservation.
    /// Showing an already visible surface does not create another reservation.
    ///
    /// # Errors
    /// A typed failure, including for an unknown ID.
    fn show(&mut self, id: &str) -> Result<BackendSurface, BackendError>;

    /// Hide an allocated surface and release its reservation. The ID can
    /// be shown again without re-creating it. Already hidden is harmless.
    ///
    /// # Errors
    /// A typed failure, including for an unknown ID.
    fn hide(&mut self, id: &str) -> Result<(), BackendError>;

    /// Release an allocated surface and any reservation, hidden or visible.
    ///
    /// # Errors
    /// A typed failure, including for an unknown ID. The caller retains
    /// responsibility for cleanup if the resource was not released.
    fn destroy(&mut self, id: &str) -> Result<(), BackendError>;

    /// What happened since the last call, in order. Never waits.
    fn events(&mut self) -> Vec<SurfaceEvent> {
        Vec::new()
    }

    /// Load the document of a window that asked for it. `script` runs before
    /// any script of the theme.
    ///
    /// # Errors
    /// A typed failure, including for a window that is gone.
    fn load(&mut self, page: &str, _script: &str) -> Result<(), BackendError> {
        Err(BackendError::new(
            BackendErrorKind::Unsupported,
            format!("{} shows no pages, so not {page:?}", self.name()),
        ))
    }

    /// Give a page a text. One that is gone gets nothing.
    fn post(&mut self, _page: &str, _text: String) {}

    /// Why this host shows the bundled default theme only, for example because
    /// its engine is older than Glint accepts for other people's code.
    fn bundled_only(&self) -> Option<String> {
        None
    }
}

/// The app chooses its host for the session.
impl<B: SurfaceBackend + ?Sized> SurfaceBackend for Box<B> {
    fn name(&self) -> &str {
        (**self).name()
    }

    fn supports_placement(&self, kind: PlacementKind) -> bool {
        (**self).supports_placement(kind)
    }

    fn check_placement(&self, kind: PlacementKind) -> Result<(), BackendError> {
        (**self).check_placement(kind)
    }

    fn marks_surfaces(&self) -> bool {
        (**self).marks_surfaces()
    }

    fn observe_reservation(
        &self,
        definition: &SurfaceDefinition,
    ) -> Result<ReservationObservation, BackendError> {
        (**self).observe_reservation(definition)
    }

    fn create(
        &mut self,
        definition: &SurfaceDefinition,
        layer: SurfaceLayer,
        content: Option<&Arc<SurfaceContent>>,
    ) -> Result<(), BackendError> {
        (**self).create(definition, layer, content)
    }

    fn place(&mut self, id: &str, places: &[DisplayPlace]) -> Result<(), BackendError> {
        (**self).place(id, places)
    }

    fn show(&mut self, id: &str) -> Result<BackendSurface, BackendError> {
        (**self).show(id)
    }

    fn hide(&mut self, id: &str) -> Result<(), BackendError> {
        (**self).hide(id)
    }

    fn destroy(&mut self, id: &str) -> Result<(), BackendError> {
        (**self).destroy(id)
    }

    fn events(&mut self) -> Vec<SurfaceEvent> {
        (**self).events()
    }

    fn load(&mut self, page: &str, script: &str) -> Result<(), BackendError> {
        (**self).load(page, script)
    }

    fn post(&mut self, page: &str, text: String) {
        (**self).post(page, text);
    }

    fn bundled_only(&self) -> Option<String> {
        (**self).bundled_only()
    }
}

#[derive(Debug)]
struct HeadlessSurface {
    layer: SurfaceLayer,
    reserve_work_area: bool,
    visible: bool,
    places: Vec<DisplayPlace>,
}

impl HeadlessSurface {
    fn reserves_work_area(&self) -> bool {
        self.visible && self.reserve_work_area
    }
}

#[derive(Debug, Default)]
struct HeadlessState {
    open: BTreeMap<String, HeadlessSurface>,
    fail_open: BTreeMap<String, BackendError>,
    fail_show: BTreeMap<String, BackendError>,
    fail_hide: BTreeMap<String, BackendError>,
    fail_close: BTreeMap<String, BackendError>,
    opened_total: usize,
    events: Vec<SurfaceEvent>,
    loaded: Vec<(String, String)>,
    posted: Vec<(String, String)>,
    bundled_only: Option<String>,
}

/// A deterministic, in-memory host. Clones share surface state. Placement
/// support is simulated; it is not a report about the underlying OS.
#[derive(Debug, Clone)]
pub struct HeadlessBackend {
    placements: Arc<[PlacementKind]>,
    state: Arc<Mutex<HeadlessState>>,
}

impl Default for HeadlessBackend {
    fn default() -> Self {
        Self::with_placements(PlacementKind::ALL.iter().copied())
    }
}

impl HeadlessBackend {
    /// An empty fake simulating all placement kinds.
    pub fn new() -> Self {
        Self::default()
    }

    /// An empty fake simulating only the supplied placement kinds.
    pub fn with_placements(placements: impl IntoIterator<Item = PlacementKind>) -> Self {
        Self {
            placements: placements.into_iter().collect(),
            state: Arc::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, HeadlessState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Allocated surface IDs, whether visible or hidden, sorted.
    pub fn open_surfaces(&self) -> Vec<String> {
        self.state().open.keys().cloned().collect()
    }

    /// Surface IDs that are shown, sorted.
    pub fn visible_surfaces(&self) -> Vec<String> {
        self.state()
            .open
            .iter()
            .filter(|(_, surface)| surface.visible)
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// The layer an allocated surface was given.
    pub fn layer(&self, id: &str) -> Option<SurfaceLayer> {
        self.state().open.get(id).map(|surface| surface.layer)
    }

    /// Where an allocated surface was placed last.
    pub fn places(&self, id: &str) -> Vec<DisplayPlace> {
        let state = self.state();
        let surface = state.open.get(id);
        surface.map_or_else(Vec::new, |surface| surface.places.clone())
    }

    /// Logical reservations: one per visible edge that opted in. No OS mutation.
    pub fn reservations(&self) -> usize {
        self.state()
            .open
            .values()
            .filter(|s| s.reserves_work_area())
            .count()
    }

    /// Successful creations over the lifetime of this backend.
    pub fn opened_total(&self) -> usize {
        self.state().opened_total
    }

    /// Simulate something that happens in a real host.
    pub fn emit(&self, event: SurfaceEvent) {
        self.state().events.push(event);
    }

    /// The documents that were loaded: window and script, oldest first.
    pub fn loaded(&self) -> Vec<(String, String)> {
        self.state().loaded.clone()
    }

    /// Takes the texts that pages were given: window and text, oldest first.
    pub fn take_posted(&self) -> Vec<(String, String)> {
        std::mem::take(&mut self.state().posted)
    }

    /// Simulate an engine that is too old for other people's code.
    pub fn set_bundled_only(&self, reason: Option<String>) {
        self.state().bundled_only = reason;
    }

    /// Simulate a create failure for this ID.
    pub fn fail_open(&self, id: &str, error: BackendError) {
        self.state().fail_open.insert(id.to_owned(), error);
    }

    /// Simulate a show failure for this ID.
    pub fn fail_show(&self, id: &str, error: BackendError) {
        self.state().fail_show.insert(id.to_owned(), error);
    }

    /// Simulate a hide failure for this ID, or with `None` let it hide again.
    pub fn fail_hide(&self, id: &str, error: Option<BackendError>) {
        let mut state = self.state();
        match error {
            Some(error) => state.fail_hide.insert(id.to_owned(), error),
            None => state.fail_hide.remove(id),
        };
    }

    /// Simulate a destroy failure for this ID.
    pub fn fail_close(&self, id: &str, error: BackendError) {
        self.state().fail_close.insert(id.to_owned(), error);
    }
}

fn unknown(id: &str) -> BackendError {
    BackendError::new(
        BackendErrorKind::Failure,
        format!("surface {id:?} is not allocated"),
    )
}

impl SurfaceBackend for HeadlessBackend {
    fn name(&self) -> &str {
        "headless"
    }

    fn supports_placement(&self, kind: PlacementKind) -> bool {
        self.placements.contains(&kind)
    }

    fn observe_reservation(
        &self,
        _definition: &SurfaceDefinition,
    ) -> Result<ReservationObservation, BackendError> {
        // This in-memory backend has no external reservation provider. Its
        // logical accounting is not an OS availability probe.
        Ok(ReservationObservation::Free)
    }

    // Simulated, like the placements: it draws nothing.
    fn marks_surfaces(&self) -> bool {
        true
    }

    fn create(
        &mut self,
        definition: &SurfaceDefinition,
        layer: SurfaceLayer,
        _content: Option<&Arc<SurfaceContent>>,
    ) -> Result<(), BackendError> {
        let placement = definition.placement.kind;
        self.check_placement(placement)?;
        let mut state = self.state();
        if let Some(error) = state.fail_open.get(&definition.id) {
            return Err(error.clone());
        }
        if state.open.contains_key(&definition.id) {
            return Err(BackendError::new(
                BackendErrorKind::Failure,
                format!("surface {:?} is already allocated", definition.id),
            ));
        }
        state.open.insert(
            definition.id.clone(),
            HeadlessSurface {
                layer,
                reserve_work_area: placement == PlacementKind::Edge
                    && definition.behavior.reserve_work_area,
                visible: false,
                places: Vec::new(),
            },
        );
        state.opened_total += 1;
        Ok(())
    }

    fn place(&mut self, id: &str, places: &[DisplayPlace]) -> Result<(), BackendError> {
        let mut state = self.state();
        let surface = state.open.get_mut(id).ok_or_else(|| unknown(id))?;
        surface.places = places.to_vec();
        Ok(())
    }

    fn show(&mut self, id: &str) -> Result<BackendSurface, BackendError> {
        let mut state = self.state();
        if let Some(error) = state.fail_show.get(id) {
            return Err(error.clone());
        }
        let surface = state.open.get_mut(id).ok_or_else(|| unknown(id))?;
        surface.visible = true;
        Ok(BackendSurface::new(surface.reserves_work_area()))
    }

    fn hide(&mut self, id: &str) -> Result<(), BackendError> {
        let mut state = self.state();
        if let Some(error) = state.fail_hide.get(id) {
            return Err(error.clone());
        }
        let surface = state.open.get_mut(id).ok_or_else(|| unknown(id))?;
        surface.visible = false;
        Ok(())
    }

    fn destroy(&mut self, id: &str) -> Result<(), BackendError> {
        let mut state = self.state();
        if let Some(error) = state.fail_close.get(id) {
            return Err(error.clone());
        }
        state.open.remove(id).map(|_| ()).ok_or_else(|| unknown(id))
    }

    fn events(&mut self) -> Vec<SurfaceEvent> {
        std::mem::take(&mut self.state().events)
    }

    fn load(&mut self, page: &str, script: &str) -> Result<(), BackendError> {
        self.state()
            .loaded
            .push((page.to_owned(), script.to_owned()));
        Ok(())
    }

    fn post(&mut self, page: &str, text: String) {
        self.state().posted.push((page.to_owned(), text));
    }

    fn bundled_only(&self) -> Option<String> {
        self.state().bundled_only.clone()
    }
}
