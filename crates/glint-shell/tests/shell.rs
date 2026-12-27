//! The shell over the headless backend (COR-001): surfaces open in order,
//! failures are reported per surface, and closing releases every surface
//! and work-area reservation. Nothing touches the OS shell.

use glint_shell::{
    BackendError, BackendErrorKind, HeadlessBackend, PresentRequest, Shell, ShellError,
    ShellService, ShellStatus, SurfaceBackend,
};
use glint_surfaces::{
    PlacementKind, ReservationObservation, SurfaceDefinition, SurfaceGrants, SurfaceLayer,
    surface_definitions,
};

/// A panel (edge placement, reserves work area) and a floating calendar.
fn definitions() -> Vec<SurfaceDefinition> {
    let manifest = glint_schema::parse_theme_manifest(
        r#"{
  "schemaVersion": 1,
  "kind": "theme",
  "id": "fixture.shell",
  "name": "Fixture",
  "version": "1.0.0",
  "author": { "name": "Fixture Author" },
  "license": "MIT",
  "compatibility": { "glint": ">=0.0.0", "platforms": ["windows", "linux", "macos"] },
  "renderer": { "kind": "glint-web", "entrypointVersion": 1 },
  "optionalCapabilities": ["surface.panel", "surface.calendar"],
  "surfaces": {
    "panel": { "entry": "panel/index.html", "behavior": { "reserveWorkArea": true } },
    "calendar": { "entry": "calendar/index.html", "behavior": { "dismissOn": [] } }
  }
}"#,
    )
    .unwrap();
    surface_definitions(&manifest).unwrap()
}

/// Every surface may do all it asks for; the rules have their own tests.
fn allowed(theme: &str, version: &str, surfaces: Vec<SurfaceDefinition>) -> PresentRequest {
    let grants = surfaces
        .iter()
        .map(|surface| (surface.id.clone(), SurfaceGrants::ALL))
        .collect();
    PresentRequest::new(theme, version, surfaces).with_grants(grants)
}

fn request() -> PresentRequest {
    allowed("fixture.shell", "1.0.0", definitions())
}

#[test]
fn present_then_close_releases_every_surface_and_reservation() {
    let backend = HeadlessBackend::new();
    let mut shell = Shell::new(backend.clone());
    assert_eq!(shell.status(), ShellStatus::Idle);

    let report = shell.present(request()).unwrap();
    assert_eq!(report.backend, "headless");
    assert_eq!(report.opened.len(), 2);
    assert!(report.failed.is_empty());
    assert_eq!(report.reservations, 1, "only the edge panel reserves");
    assert_eq!(backend.open_surfaces(), vec!["calendar", "panel"]);
    assert_eq!(backend.reservations(), 1);
    assert_eq!(shell.status(), ShellStatus::Presenting);

    let closed = shell.close_all().unwrap();
    assert!(closed.is_complete());
    assert_eq!(closed.closed.len(), 2);
    assert_eq!(closed.reservations_released, 1);
    assert!(backend.open_surfaces().is_empty());
    assert_eq!(backend.reservations(), 0);
    assert_eq!(shell.status(), ShellStatus::Closed);
}

#[test]
fn closing_runs_in_reverse_opening_order() {
    let mut shell = Shell::new(HeadlessBackend::new());
    let opened = shell.present(request()).unwrap().opened;
    let mut closed = shell.close_all().unwrap().closed;
    closed.reverse();
    assert_eq!(closed, opened);
}

#[test]
fn a_surface_that_fails_to_open_is_reported_and_the_rest_open() {
    let backend = HeadlessBackend::new();
    backend.fail_open(
        "panel",
        BackendError::new(BackendErrorKind::Unsupported, "no appbar here"),
    );
    let mut shell = Shell::new(backend.clone());
    let report = shell.present(request()).unwrap();
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].id, "panel");
    assert_eq!(report.failed[0].error.kind, BackendErrorKind::Unsupported);
    assert_eq!(backend.open_surfaces(), vec!["calendar"]);
    assert_eq!(backend.reservations(), 0);
}

#[test]
fn a_surface_that_fails_to_close_is_reported_and_the_rest_close() {
    let backend = HeadlessBackend::new();
    let mut shell = Shell::new(backend.clone());
    shell.present(request()).unwrap();
    backend.fail_close(
        "calendar",
        BackendError::new(BackendErrorKind::Timeout, "host hung"),
    );
    let error = shell.close_all().unwrap_err();
    assert_eq!(error.code(), "GLINT_SHELL_CLOSE_INCOMPLETE");
    let ShellError::CloseIncomplete(report) = error else {
        panic!("expected CloseIncomplete");
    };
    assert_eq!(report.closed, vec!["panel"]);
    assert_eq!(report.reservations_released, 1);
    assert_eq!(report.failed[0].id, "calendar");
    assert_eq!(shell.status(), ShellStatus::Closed);
}

#[test]
fn presenting_twice_or_after_close_is_refused() {
    let mut shell = Shell::new(HeadlessBackend::new());
    shell.present(request()).unwrap();
    assert_eq!(
        shell.present(request()).unwrap_err().code(),
        "GLINT_SHELL_INVALID_STATE"
    );
    shell.close_all().unwrap();
    assert!(shell.present(request()).is_err());
    // Closing again is harmless.
    assert!(shell.close_all().unwrap().closed.is_empty());
}

#[test]
fn an_empty_presentation_opens_nothing() {
    let backend = HeadlessBackend::new();
    let mut shell = Shell::new(backend.clone());
    let report = shell
        .present(allowed("official.default", "0.1.0", Vec::new()))
        .unwrap();
    assert!(report.opened.is_empty());
    assert_eq!(backend.opened_total(), 0);
}

#[test]
fn the_shell_cannot_reach_profile_or_package_state() {
    // The single-writer rule is structural: the shell crate does not depend
    // on the daemon, storage or installer crates.
    let manifest = include_str!("../Cargo.toml");
    let dependencies = manifest
        .split("[dependencies]")
        .nth(1)
        .unwrap()
        .split("[dev-dependencies]")
        .next()
        .unwrap();
    for forbidden in [
        "glint-daemon",
        "glint-storage",
        "glint-installer",
        "glint-core",
    ] {
        assert!(
            !dependencies.contains(forbidden),
            "glint-shell must not depend on {forbidden}"
        );
    }
}

#[test]
fn failed_show_rolls_back_hidden_surface_and_keeps_presenting_others() {
    let backend = HeadlessBackend::new();
    backend.fail_show(
        "panel",
        BackendError::new(BackendErrorKind::PermissionDenied, "show denied"),
    );
    let mut shell = Shell::new(backend.clone());
    let report = shell.present(request()).unwrap();
    assert_eq!(report.opened, ["calendar"]);
    assert_eq!(
        report.failed[0].error.kind,
        BackendErrorKind::PermissionDenied
    );
    assert_eq!(backend.open_surfaces(), ["calendar"]);
    assert_eq!(report.reservations, 0);
    assert_eq!(shell.close_all().unwrap().closed, ["calendar"]);
}

#[test]
fn failed_rollback_is_reported_and_retained_for_cleanup() {
    let backend = HeadlessBackend::new();
    backend.fail_show(
        "panel",
        BackendError::new(BackendErrorKind::PermissionDenied, "show denied"),
    );
    backend.fail_close(
        "panel",
        BackendError::new(BackendErrorKind::Timeout, "destroy timeout"),
    );
    let mut shell = Shell::new(backend);
    let report = shell.present(request()).unwrap();
    assert_eq!(report.opened, ["calendar"]);
    assert_eq!(
        report
            .failed
            .iter()
            .map(|f| f.error.kind)
            .collect::<Vec<_>>(),
        [
            BackendErrorKind::PermissionDenied,
            BackendErrorKind::Timeout
        ]
    );
    assert_eq!(report.reservations, 0);
    for _ in 0..2 {
        let Err(ShellError::CloseIncomplete(close)) = shell.close_all() else {
            panic!("an undestroyed surface cannot disappear from retry accounting")
        };
        assert_eq!(close.failed[0].id, "panel");
        assert_eq!(close.reservations_released, 0);
    }
}

/// An owned in-memory backend with a caller-supplied observation, never an OS probe.
struct ObservedBackend {
    inner: HeadlessBackend,
    observation: Result<ReservationObservation, BackendError>,
    observations: std::cell::Cell<usize>,
    attempts: Vec<(String, &'static str)>,
}

impl ObservedBackend {
    fn new(observation: ReservationObservation) -> Self {
        Self {
            inner: HeadlessBackend::new(),
            observation: Ok(observation),
            observations: std::cell::Cell::new(0),
            attempts: Vec::new(),
        }
    }
}

impl SurfaceBackend for ObservedBackend {
    fn name(&self) -> &str {
        "observed-fixture"
    }

    fn supports_placement(&self, kind: PlacementKind) -> bool {
        self.inner.supports_placement(kind)
    }

    fn marks_surfaces(&self) -> bool {
        self.inner.marks_surfaces()
    }

    fn observe_reservation(
        &self,
        _definition: &SurfaceDefinition,
    ) -> Result<ReservationObservation, BackendError> {
        self.observations.set(self.observations.get() + 1);
        self.observation.clone()
    }

    fn create(
        &mut self,
        definition: &SurfaceDefinition,
        layer: SurfaceLayer,
        content: Option<&std::sync::Arc<glint_surfaces::SurfaceContent>>,
    ) -> Result<(), BackendError> {
        self.attempts.push((definition.id.clone(), "create"));
        self.inner.create(definition, layer, content)
    }

    fn show(&mut self, id: &str) -> Result<glint_shell::BackendSurface, BackendError> {
        self.attempts.push((id.to_owned(), "show"));
        self.inner.show(id)
    }

    fn hide(&mut self, id: &str) -> Result<(), BackendError> {
        self.inner.hide(id)
    }

    fn destroy(&mut self, id: &str) -> Result<(), BackendError> {
        self.inner.destroy(id)
    }
}

#[test]
fn a_witnessed_conflict_is_offered_before_allocating_or_showing_the_panel() {
    let definitions = vec![
        reserving_edge("panel"),
        definitions()
            .into_iter()
            .find(|item| item.id == "calendar")
            .unwrap(),
    ];
    let mut shell = Shell::new(ObservedBackend::new(ReservationObservation::Conflict));
    let report = shell
        .present(allowed("fixture.shell", "0.0.0", definitions))
        .unwrap();

    assert_eq!(report.opened, ["calendar"]);
    assert_eq!(report.reservations, 0);
    assert_eq!(report.reservation_offers.len(), 1);
    assert_eq!(report.reservation_offers[0].id, "panel");
    assert_eq!(
        report.reservation_offers[0].alternative,
        PlacementKind::Floating
    );
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].id, "panel");
    assert_eq!(report.failed[0].error.kind, BackendErrorKind::Unavailable);
    assert_eq!(shell.backend().observations.get(), 1);
    assert_eq!(
        shell.backend().attempts,
        [("calendar".into(), "create"), ("calendar".into(), "show")]
    );
}

fn reserving_edge(id: &str) -> SurfaceDefinition {
    edge_with_reservation(id, Some(true))
}

fn edge_with_reservation(id: &str, reserve: Option<bool>) -> SurfaceDefinition {
    let setting = reserve
        .map(|value| format!(r#", "reserveWorkArea": {value}"#))
        .unwrap_or_default();
    let raw = r#"{
  "schemaVersion": 1,
  "kind": "theme",
  "id": "fixture.shell",
  "name": "Fixture",
  "version": "1.0.0",
  "author": { "name": "Fixture Author" },
  "license": "MIT",
  "compatibility": { "glint": ">=0.0.0", "platforms": ["windows", "linux", "macos"] },
  "renderer": { "kind": "glint-web", "entrypointVersion": 1 },
  "surfaces": {
    "FIXTURE_SURFACE_ID": {
      "entry": "dist/index.html",
      "placement": { "kind": "edge", "anchor": "top", "height": 44 },
      "behavior": { "focus": "none"FIXTURE_RESERVATION }
    }
  }
}"#
    .replace("FIXTURE_SURFACE_ID", id)
    .replace("FIXTURE_RESERVATION", &setting);
    let manifest = glint_schema::parse_theme_manifest(&raw).unwrap();
    surface_definitions(&manifest).unwrap().pop().unwrap()
}

#[test]
fn edge_reservation_counts_and_preflight_follow_the_explicit_opt_in() {
    for (value, expected) in [(None, 0), (Some(false), 0), (Some(true), 1)] {
        let mut shell = Shell::new(ObservedBackend::new(ReservationObservation::Free));
        let report = shell
            .present(allowed(
                "fixture.shell",
                "0.0.0",
                vec![edge_with_reservation("panel", value)],
            ))
            .unwrap();
        assert_eq!(report.opened, ["panel"], "{value:?}");
        assert!(report.failed.is_empty(), "{value:?}");
        assert_eq!(report.reservations, expected, "{value:?}");
        assert_eq!(shell.backend().observations.get(), expected, "{value:?}");
        assert_eq!(shell.backend().inner.reservations(), expected, "{value:?}");
        assert_eq!(
            shell.close_all().unwrap().reservations_released,
            expected,
            "{value:?}"
        );
        assert_eq!(shell.backend().inner.reservations(), 0);
    }
}

#[test]
fn an_unknown_or_failed_observation_never_reaches_create_or_show() {
    for (observation, kind) in [
        (
            Ok(ReservationObservation::Unknown),
            BackendErrorKind::Unavailable,
        ),
        (
            Err(BackendError::new(
                BackendErrorKind::Timeout,
                "observation timed out",
            )),
            BackendErrorKind::Timeout,
        ),
        (
            Err(BackendError::new(
                BackendErrorKind::PermissionDenied,
                "observation denied",
            )),
            BackendErrorKind::PermissionDenied,
        ),
    ] {
        let mut backend = ObservedBackend::new(ReservationObservation::Free);
        backend.observation = observation;
        let mut shell = Shell::new(backend);
        let report = shell
            .present(allowed(
                "fixture.shell",
                "0.0.0",
                vec![reserving_edge("panel")],
            ))
            .unwrap();
        assert!(report.opened.is_empty());
        assert!(report.reservation_offers.is_empty());
        assert_eq!(report.reservations, 0);
        assert_eq!(report.failed.len(), 1);
        assert_eq!(report.failed[0].error.kind, kind);
        assert_eq!(shell.backend().observations.get(), 1);
        assert!(shell.backend().attempts.is_empty());
    }
}

#[test]
fn conflict_without_a_supported_alternative_is_not_retried_as_free() {
    let mut backend = ObservedBackend::new(ReservationObservation::Conflict);
    backend.inner = HeadlessBackend::with_placements([PlacementKind::Edge]);
    let mut shell = Shell::new(backend);
    let report = shell
        .present(allowed(
            "fixture.shell",
            "0.0.0",
            vec![reserving_edge("panel")],
        ))
        .unwrap();
    assert!(report.reservation_offers.is_empty());
    assert_eq!(report.failed[0].error.kind, BackendErrorKind::Unavailable);
    assert!(shell.backend().attempts.is_empty());
}

#[test]
fn an_overlay_offer_does_not_change_an_existing_owned_reservation() {
    let mut backend = ObservedBackend::new(ReservationObservation::Conflict);
    backend
        .inner
        .create(&reserving_edge("panel"), SurfaceLayer::WithWindows, None)
        .unwrap();
    backend.inner.show("panel").unwrap();
    let mut shell = Shell::new(backend);
    let report = shell
        .present(allowed(
            "fixture.shell",
            "0.0.0",
            vec![reserving_edge("custom:fixture.clock")],
        ))
        .unwrap();
    assert_eq!(report.reservation_offers[0].id, "custom:fixture.clock");
    assert_eq!(
        report.reservation_offers[0].alternative,
        PlacementKind::Overlay
    );
    assert!(shell.backend().attempts.is_empty());
    assert_eq!(shell.backend().inner.open_surfaces(), ["panel"]);
    assert_eq!(shell.backend().inner.reservations(), 1);
    assert!(shell.close_all().unwrap().closed.is_empty());
    assert_eq!(shell.backend().inner.reservations(), 1);
}

#[test]
fn free_observation_still_requires_backend_placement_support() {
    let mut backend = ObservedBackend::new(ReservationObservation::Free);
    backend.inner = HeadlessBackend::with_placements([PlacementKind::Floating]);
    let mut shell = Shell::new(backend);
    let report = shell
        .present(allowed(
            "fixture.shell",
            "0.0.0",
            vec![reserving_edge("panel")],
        ))
        .unwrap();
    assert_eq!(report.failed[0].error.kind, BackendErrorKind::Unsupported);
    assert!(report.reservation_offers.is_empty());
    assert!(shell.backend().attempts.is_empty());
}

#[test]
fn free_observation_permits_the_normal_backend_lifecycle() {
    let mut shell = Shell::new(ObservedBackend::new(ReservationObservation::Free));
    let report = shell
        .present(allowed(
            "fixture.shell",
            "0.0.0",
            vec![reserving_edge("panel")],
        ))
        .unwrap();
    assert_eq!(report.opened, ["panel"]);
    assert_eq!(report.reservations, 1);
    assert!(report.failed.is_empty());
    assert!(report.reservation_offers.is_empty());
    assert_eq!(shell.backend().observations.get(), 1);
    assert_eq!(
        shell.backend().attempts,
        [("panel".into(), "create"), ("panel".into(), "show")]
    );
    assert_eq!(shell.close_all().unwrap().reservations_released, 1);
}

/// A shell that presents the calendar and the panel.
fn presenting() -> (HeadlessBackend, Shell<HeadlessBackend>) {
    let backend = HeadlessBackend::new();
    let mut shell = Shell::new(backend.clone());
    shell.present(request()).unwrap();
    (backend, shell)
}

#[test]
fn a_stage_opens_beside_the_presented_surfaces_until_promoted() {
    let (backend, mut shell) = presenting();
    let report = shell.stage(request(), false).unwrap();
    assert_eq!(report.opened, ["calendar", "panel"]);
    assert_eq!(report.reservations, 1);
    assert_eq!(
        backend.open_surfaces(),
        ["calendar", "calendar#2", "panel", "panel#2"]
    );
    // One work-area reservation at any time: the new panel's.
    assert_eq!(backend.reservations(), 1);
    // A second stage has to wait.
    assert_eq!(
        shell.stage(request(), false).unwrap_err().code(),
        "GLINT_SHELL_INVALID_STATE"
    );

    let closed = shell.promote();
    assert!(closed.is_complete());
    assert_eq!(closed.closed, ["panel", "calendar"]);
    assert_eq!(backend.open_surfaces(), ["calendar#2", "panel#2"]);
    assert_eq!(backend.reservations(), 1);
    assert_eq!(shell.open_surfaces(), ["calendar", "panel"]);
    assert_eq!(shell.status(), ShellStatus::Presenting);

    // The keys the old surfaces had are free again.
    shell.stage(request(), false).unwrap();
    shell.promote();
    assert_eq!(backend.open_surfaces(), ["calendar", "panel"]);
    assert_eq!(shell.close_all().unwrap().reservations_released, 1);
    assert!(backend.open_surfaces().is_empty());
}

#[test]
fn a_discarded_stage_restores_the_presented_surfaces() {
    let (backend, mut shell) = presenting();
    shell.stage(request(), false).unwrap();
    assert!(shell.discard().is_empty());
    assert_eq!(backend.open_surfaces(), ["calendar", "panel"]);
    assert_eq!(backend.reservations(), 1, "the old panel reserves again");
    // Without a stage neither call does anything.
    assert!(shell.discard().is_empty());
    assert_eq!(shell.promote().closed, Vec::<String>::new());
    assert_eq!(backend.open_surfaces(), ["calendar", "panel"]);
}

#[test]
fn a_stage_that_cannot_open_or_show_a_surface_is_undone() {
    let error = || BackendError::new(BackendErrorKind::Failure, "renderer exited");
    for fail_show in [false, true] {
        let (backend, mut shell) = presenting();
        if fail_show {
            backend.fail_show("panel#2", error());
        } else {
            backend.fail_open("panel#2", error());
        }
        let failure = shell.stage(request(), false).unwrap_err();
        assert_eq!(failure.code(), "GLINT_SHELL_STAGE_FAILED");
        assert!(failure.to_string().contains("panel"), "{failure}");
        let ShellError::StageFailed(report) = failure else {
            panic!("expected StageFailed");
        };
        assert_eq!(report.failed.len(), 1);
        assert_eq!(report.failed[0].id, "panel");
        assert_eq!(backend.open_surfaces(), ["calendar", "panel"]);
        assert_eq!(backend.reservations(), 1);
        assert_eq!(shell.open_surfaces(), ["calendar", "panel"]);

        // Partial mode is the caller's explicit choice.
        let report = shell.stage(request(), true).unwrap();
        assert_eq!(report.opened, ["calendar"]);
        assert_eq!(report.failed.len(), 1);
        shell.promote();
        assert_eq!(backend.open_surfaces(), ["calendar#2"]);
        assert_eq!(backend.reservations(), 0);
    }
}

#[test]
fn a_previous_surface_that_does_not_close_is_kept_for_cleanup() {
    let (backend, mut shell) = presenting();
    backend.fail_close(
        "panel",
        BackendError::new(BackendErrorKind::Timeout, "host hung"),
    );
    shell.stage(request(), false).unwrap();
    let closed = shell.promote();
    assert_eq!(closed.failed.len(), 1);
    assert_eq!(closed.failed[0].id, "panel");
    let Err(ShellError::CloseIncomplete(report)) = shell.close_all() else {
        panic!("the old panel is still allocated");
    };
    assert_eq!(report.closed, ["panel", "calendar"]);
    assert_eq!(backend.open_surfaces(), ["panel"]);
}

#[test]
fn closing_the_shell_closes_a_stage_too_and_ends_staging() {
    let (backend, mut shell) = presenting();
    shell.stage(request(), false).unwrap();
    assert_eq!(shell.close_all().unwrap().closed.len(), 4);
    assert!(backend.open_surfaces().is_empty());
    assert_eq!(
        shell.stage(request(), true).unwrap_err().code(),
        "GLINT_SHELL_INVALID_STATE"
    );
}

/// A backend with one physical edge: it reports a conflict while another
/// surface reserves it.
struct OneEdge(HeadlessBackend);

impl SurfaceBackend for OneEdge {
    fn name(&self) -> &str {
        "one-edge"
    }

    fn marks_surfaces(&self) -> bool {
        self.0.marks_surfaces()
    }

    fn supports_placement(&self, kind: PlacementKind) -> bool {
        self.0.supports_placement(kind)
    }

    fn observe_reservation(
        &self,
        _definition: &SurfaceDefinition,
    ) -> Result<ReservationObservation, BackendError> {
        Ok(if self.0.reservations() == 0 {
            ReservationObservation::Free
        } else {
            ReservationObservation::Conflict
        })
    }

    fn create(
        &mut self,
        definition: &SurfaceDefinition,
        layer: SurfaceLayer,
        content: Option<&std::sync::Arc<glint_surfaces::SurfaceContent>>,
    ) -> Result<(), BackendError> {
        self.0.create(definition, layer, content)
    }

    fn show(&mut self, id: &str) -> Result<glint_shell::BackendSurface, BackendError> {
        self.0.show(id)
    }

    fn hide(&mut self, id: &str) -> Result<(), BackendError> {
        self.0.hide(id)
    }

    fn destroy(&mut self, id: &str) -> Result<(), BackendError> {
        self.0.destroy(id)
    }
}

#[test]
fn a_staged_panel_takes_over_the_edge_and_gives_it_back() {
    let backend = HeadlessBackend::new();
    let mut shell = Shell::new(OneEdge(backend.clone()));
    let panel = || allowed("fixture.shell", "0.0.0", vec![reserving_edge("panel")]);
    assert_eq!(shell.present(panel()).unwrap().reservations, 1);
    let report = shell.stage(panel(), false).unwrap();
    assert_eq!(report.opened, ["panel"]);
    assert!(report.reservation_offers.is_empty());
    assert_eq!(backend.reservations(), 1);
    assert!(shell.discard().is_empty());
    assert_eq!(backend.reservations(), 1);
    assert_eq!(backend.open_surfaces(), ["panel"]);
}
