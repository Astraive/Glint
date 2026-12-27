//! Repository-owned synthetic surfaces; no theme code or native windows are used.

use std::cell::RefCell;

use glint_surfaces::{
    BackendError, BackendErrorKind, BackendSurface, HeadlessBackend, PlacementKind,
    RecoveryOutcome, ReservationObservation, SurfaceBackend, SurfaceDefinition, SurfaceLayer,
    SurfaceSelection, SurfaceSource, recover_surface, select_surface,
};
use serde_json::json;

fn surface(id: &str, entry: &str) -> SurfaceDefinition {
    SurfaceDefinition::parse(id, &json!({"entry": entry})).unwrap()
}

fn reserving_theme_panel() -> SurfaceDefinition {
    SurfaceDefinition::parse(
        "panel",
        &json!({"entry": "theme/panel.html", "behavior": {"reserveWorkArea": true}}),
    )
    .unwrap()
}

fn compatible(_: SurfaceSource, _: &SurfaceDefinition) -> Result<(), BackendError> {
    Ok(())
}

fn selected(selection: SurfaceSelection<'_>) -> (SurfaceSource, &str) {
    let SurfaceSelection::Selected { source, definition } = selection else {
        panic!("expected a surface, not an omission");
    };
    (source, definition.entrypoint.as_str())
}

#[test]
fn launcher_only_theme_retains_default_panel_controls_and_notifications() {
    let theme = [surface("launcher", "theme/launcher.html")];
    let defaults = [
        surface("panel", "default/panel.html"),
        surface("control-center", "default/controls.html"),
        surface("notification", "default/notification.html"),
        surface("launcher", "default/launcher.html"),
    ];
    for (id, source, entry) in [
        ("panel", SurfaceSource::Default, "default/panel.html"),
        (
            "control-center",
            SurfaceSource::Default,
            "default/controls.html",
        ),
        (
            "notification",
            SurfaceSource::Default,
            "default/notification.html",
        ),
        ("launcher", SurfaceSource::Theme, "theme/launcher.html"),
    ] {
        assert_eq!(
            selected(select_surface(id, &theme, &defaults, false, compatible).unwrap()),
            (source, entry),
        );
    }
}

#[test]
fn incompatible_theme_uses_only_a_compatible_matching_default() {
    let theme = [SurfaceDefinition::parse(
        "panel",
        &json!({"entry": "theme/panel.html", "placement": {"kind": "floating"}}),
    )
    .unwrap()];
    let defaults = [
        surface("launcher", "default/launcher.html"),
        surface("panel", "default/panel.html"),
    ];
    let host = HeadlessBackend::with_placements([PlacementKind::Edge]);
    let selection = select_surface("panel", &theme, &defaults, false, |_, definition| {
        host.check_placement(definition.placement.kind)
    })
    .unwrap();
    assert_eq!(
        selected(selection),
        (SurfaceSource::Default, "default/panel.html")
    );
    assert!(
        host.open_surfaces().is_empty(),
        "selection must not mutate the host"
    );
}

#[test]
fn unusable_optional_surface_is_absent_but_required_keeps_typed_rejections() {
    let theme = [surface("panel", "theme/panel.html")];
    let defaults = [
        surface("launcher", "default/launcher.html"),
        surface("panel", "default/panel.html"),
    ];
    let deny = |_source: SurfaceSource, _definition: &SurfaceDefinition| {
        Err(BackendError::new(
            BackendErrorKind::PermissionDenied,
            "synthetic refusal",
        ))
    };
    assert_eq!(
        select_surface("panel", &theme, &defaults, true, deny).unwrap(),
        SurfaceSelection::Absent
    );
    let denied = select_surface("panel", &theme, &defaults, false, deny).unwrap_err();
    assert_eq!(denied.surface_id, "panel");
    assert_eq!(
        denied.theme_error.unwrap().kind,
        BackendErrorKind::PermissionDenied
    );
    assert_eq!(
        denied.default_error.unwrap().kind,
        BackendErrorKind::PermissionDenied
    );
    let missing = select_surface("calendar", &theme, &defaults, false, compatible).unwrap_err();
    assert!(missing.theme_error.is_none() && missing.default_error.is_none());
}

#[test]
fn compatibility_can_distinguish_identical_paths_from_different_packages() {
    let theme = [surface("panel", "index.html")];
    let defaults = [surface("panel", "index.html")];
    let selection = select_surface(
        "panel",
        &theme,
        &defaults,
        false,
        |source, _| match source {
            SurfaceSource::Theme => Err(BackendError::new(
                BackendErrorKind::Unavailable,
                "synthetic theme renderer incompatibility",
            )),
            SurfaceSource::Default => Ok(()),
        },
    )
    .unwrap();
    assert_eq!(selected(selection), (SurfaceSource::Default, "index.html"));
}

#[test]
fn crashed_theme_is_unmounted_before_default_is_created_and_shown() {
    let mut host = HeadlessBackend::with_placements([PlacementKind::Edge, PlacementKind::Floating]);
    let theme = reserving_theme_panel();
    let defaults = [SurfaceDefinition::parse(
        "panel",
        &json!({"entry": "default/panel.html", "placement": {"kind": "floating"}}),
    )
    .unwrap()];
    host.create(&theme, SurfaceLayer::WithWindows, None)
        .unwrap();
    host.show("panel").unwrap();
    assert_eq!(host.reservations(), 1);

    let event = recover_surface(
        &mut host,
        "panel",
        SurfaceSource::Theme,
        &defaults,
        |source, _| {
            assert_eq!(source, SurfaceSource::Default);
            Ok(())
        },
    );
    assert_eq!(event.surface_id, "panel");
    let RecoveryOutcome::Recovered(surface) = event.outcome else {
        panic!("expected recovered default");
    };
    assert!(!surface.reserves_work_area);
    assert_eq!(host.open_surfaces(), ["panel"]);
    assert_eq!(host.reservations(), 0);
    assert_eq!(host.opened_total(), 2);
}

#[test]
fn crashed_default_is_unmounted_without_entering_an_immediate_retry_loop() {
    let mut host = HeadlessBackend::new();
    let defaults = [surface("panel", "default/panel.html")];
    host.create(&defaults[0], SurfaceLayer::WithWindows, None)
        .unwrap();
    host.show("panel").unwrap();

    let event = recover_surface(
        &mut host,
        "panel",
        SurfaceSource::Default,
        &defaults,
        compatible,
    );
    assert_eq!(event.outcome, RecoveryOutcome::DefaultCrashed);
    assert!(host.open_surfaces().is_empty());
    assert_eq!(host.reservations(), 0);
    assert_eq!(host.opened_total(), 1);
}

#[test]
fn recovery_refuses_an_incompatible_default_and_leaves_the_crashed_surface_unmounted() {
    let mut host = HeadlessBackend::with_placements([PlacementKind::Edge]);
    let theme = surface("panel", "theme/panel.html");
    let defaults = [SurfaceDefinition::parse(
        "panel",
        &json!({"entry": "default/panel.html", "placement": {"kind": "floating"}}),
    )
    .unwrap()];
    host.create(&theme, SurfaceLayer::WithWindows, None)
        .unwrap();
    host.show("panel").unwrap();

    let event = recover_surface(
        &mut host,
        "panel",
        SurfaceSource::Theme,
        &defaults,
        compatible,
    );
    let RecoveryOutcome::NoCompatibleDefault(Some(error)) = event.outcome else {
        panic!("expected an unsupported default");
    };
    assert_eq!(error.kind, BackendErrorKind::Unsupported);
    assert!(host.open_surfaces().is_empty());
    assert_eq!(host.reservations(), 0);
    assert_eq!(host.opened_total(), 1);
}

#[test]
fn failed_unmount_prevents_remount_and_preserves_the_failure() {
    let mut host = HeadlessBackend::new();
    let theme = reserving_theme_panel();
    let defaults = [surface("panel", "default/panel.html")];
    host.create(&theme, SurfaceLayer::WithWindows, None)
        .unwrap();
    host.show("panel").unwrap();
    host.fail_close(
        "panel",
        BackendError::new(BackendErrorKind::Timeout, "synthetic close timeout"),
    );

    let event = recover_surface(
        &mut host,
        "panel",
        SurfaceSource::Theme,
        &defaults,
        compatible,
    );
    let RecoveryOutcome::UnmountFailed(error) = event.outcome else {
        panic!("expected a close failure");
    };
    assert_eq!(error.kind, BackendErrorKind::Timeout);
    assert_eq!(host.open_surfaces(), ["panel"]);
    assert_eq!(host.reservations(), 1);
    assert_eq!(host.opened_total(), 1);
}

#[test]
fn failed_default_show_cleans_up_the_hidden_allocation() {
    let mut host = HeadlessBackend::new();
    let theme = surface("panel", "theme/panel.html");
    let defaults = [surface("panel", "default/panel.html")];
    host.create(&theme, SurfaceLayer::WithWindows, None)
        .unwrap();
    host.show("panel").unwrap();
    host.fail_show(
        "panel",
        BackendError::new(BackendErrorKind::Unavailable, "synthetic show failure"),
    );

    let event = recover_surface(
        &mut host,
        "panel",
        SurfaceSource::Theme,
        &defaults,
        compatible,
    );
    let RecoveryOutcome::RecoveryFailed {
        error,
        cleanup_error,
    } = event.outcome
    else {
        panic!("expected a remount failure");
    };
    assert_eq!(error.kind, BackendErrorKind::Unavailable);
    assert!(cleanup_error.is_none());
    assert!(host.open_surfaces().is_empty());
    assert_eq!(host.reservations(), 0);
}

#[derive(Debug, PartialEq, Eq)]
enum RecoveryCall {
    Destroy,
    Observe,
    Create,
    Show,
}

struct ObservedRecoveryBackend {
    inner: HeadlessBackend,
    observation: Result<ReservationObservation, BackendError>,
    calls: RefCell<Vec<RecoveryCall>>,
}

impl ObservedRecoveryBackend {
    fn with_crashed_panel(observation: Result<ReservationObservation, BackendError>) -> Self {
        let mut inner = HeadlessBackend::new();
        inner
            .create(&reserving_theme_panel(), SurfaceLayer::WithWindows, None)
            .unwrap();
        inner.show("panel").unwrap();
        assert_eq!(inner.opened_total(), 1);
        assert_eq!(inner.reservations(), 1);
        Self {
            inner,
            observation,
            calls: RefCell::new(Vec::new()),
        }
    }
}

impl SurfaceBackend for ObservedRecoveryBackend {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn supports_placement(&self, kind: PlacementKind) -> bool {
        self.inner.supports_placement(kind)
    }

    fn observe_reservation(
        &self,
        definition: &SurfaceDefinition,
    ) -> Result<ReservationObservation, BackendError> {
        assert_eq!(definition.entrypoint.as_str(), "default/panel.html");
        assert!(definition.behavior.reserve_work_area);
        assert!(self.inner.open_surfaces().is_empty());
        assert_eq!(self.inner.reservations(), 0);
        self.calls.borrow_mut().push(RecoveryCall::Observe);
        self.observation.clone()
    }

    fn create(
        &mut self,
        definition: &SurfaceDefinition,
        layer: SurfaceLayer,
        content: Option<&std::sync::Arc<glint_surfaces::SurfaceContent>>,
    ) -> Result<(), BackendError> {
        self.calls.get_mut().push(RecoveryCall::Create);
        self.inner.create(definition, layer, content)
    }

    fn show(&mut self, id: &str) -> Result<BackendSurface, BackendError> {
        self.calls.get_mut().push(RecoveryCall::Show);
        self.inner.show(id)
    }

    fn hide(&mut self, id: &str) -> Result<(), BackendError> {
        self.inner.hide(id)
    }

    fn destroy(&mut self, id: &str) -> Result<(), BackendError> {
        self.calls.get_mut().push(RecoveryCall::Destroy);
        self.inner.destroy(id)
    }
}

fn reserving_panel() -> SurfaceDefinition {
    SurfaceDefinition::parse(
        "panel",
        &json!({
            "entry": "default/panel.html",
            "placement": {"kind": "edge", "anchor": "top", "height": 44},
            "behavior": {"focus": "none", "reserveWorkArea": true}
        }),
    )
    .unwrap()
}

fn recover_observed_panel(
    host: &mut ObservedRecoveryBackend,
    default: SurfaceDefinition,
) -> RecoveryOutcome {
    recover_surface(host, "panel", SurfaceSource::Theme, &[default], compatible).outcome
}

fn assert_recovery_did_not_replace_panel(host: &ObservedRecoveryBackend) {
    assert_eq!(
        *host.calls.borrow(),
        [RecoveryCall::Destroy, RecoveryCall::Observe]
    );
    assert!(host.inner.open_surfaces().is_empty());
    assert_eq!(host.inner.reservations(), 0);
    assert_eq!(host.inner.opened_total(), 1);
}

#[test]
fn recovery_does_not_apply_a_reservation_conflict_alternative() {
    let mut host =
        ObservedRecoveryBackend::with_crashed_panel(Ok(ReservationObservation::Conflict));
    let outcome = recover_observed_panel(&mut host, reserving_panel());
    assert_recovery_did_not_replace_panel(&host);
    let RecoveryOutcome::NoCompatibleDefault(Some(error)) = outcome else {
        panic!("reservation conflict should leave the crashed allocation released");
    };
    assert_eq!(error.kind, BackendErrorKind::Unavailable);
}

#[test]
fn recovery_does_not_assume_an_unknown_reservation_is_free() {
    let mut host = ObservedRecoveryBackend::with_crashed_panel(Ok(ReservationObservation::Unknown));
    let outcome = recover_observed_panel(&mut host, reserving_panel());
    assert_recovery_did_not_replace_panel(&host);
    let RecoveryOutcome::NoCompatibleDefault(Some(error)) = outcome else {
        panic!("unknown availability should leave the crashed allocation released");
    };
    assert_eq!(error.kind, BackendErrorKind::Unavailable);
}

#[test]
fn recovery_preserves_a_typed_observation_failure() {
    for kind in [
        BackendErrorKind::Timeout,
        BackendErrorKind::PermissionDenied,
    ] {
        let error = BackendError::new(kind, "synthetic reservation observation failed");
        let mut host = ObservedRecoveryBackend::with_crashed_panel(Err(error.clone()));
        let outcome = recover_observed_panel(&mut host, reserving_panel());
        assert_recovery_did_not_replace_panel(&host);
        assert_eq!(outcome, RecoveryOutcome::NoCompatibleDefault(Some(error)));
    }
}

#[test]
fn recovery_with_a_free_reservation_can_create_and_show_the_default() {
    let mut host = ObservedRecoveryBackend::with_crashed_panel(Ok(ReservationObservation::Free));
    let outcome = recover_observed_panel(&mut host, reserving_panel());
    assert_eq!(
        *host.calls.borrow(),
        [
            RecoveryCall::Destroy,
            RecoveryCall::Observe,
            RecoveryCall::Create,
            RecoveryCall::Show
        ]
    );
    assert_eq!(
        outcome,
        RecoveryOutcome::Recovered(BackendSurface::new(true))
    );
    assert_eq!(host.inner.open_surfaces(), ["panel"]);
    assert_eq!(host.inner.reservations(), 1);
    assert_eq!(host.inner.opened_total(), 2);
}

#[test]
fn recovery_of_a_nonreserving_default_does_not_observe_reservations() {
    let mut host = ObservedRecoveryBackend::with_crashed_panel(Ok(ReservationObservation::Unknown));
    let default = SurfaceDefinition::parse(
        "panel",
        &json!({"entry": "default/panel.html", "placement": {"kind": "floating"}}),
    )
    .unwrap();
    let outcome = recover_observed_panel(&mut host, default);
    assert_eq!(
        *host.calls.borrow(),
        [
            RecoveryCall::Destroy,
            RecoveryCall::Create,
            RecoveryCall::Show
        ]
    );
    assert_eq!(
        outcome,
        RecoveryOutcome::Recovered(BackendSurface::new(false))
    );
    assert_eq!(host.inner.open_surfaces(), ["panel"]);
    assert_eq!(host.inner.reservations(), 0);
    assert_eq!(host.inner.opened_total(), 2);
}
