//! Synthetic Glint-owned surfaces; no package code or native host is run.
use glint_surfaces::{
    BackendErrorKind, HeadlessBackend, PlacementKind, SurfaceBackend, SurfaceDefinition,
    SurfaceLayer,
};
use serde_json::json;

fn surface(id: &str) -> SurfaceDefinition {
    SurfaceDefinition::parse(id, &json!({"entry":"index.html"})).unwrap()
}

fn panel_with_reservation(reserve: Option<bool>) -> SurfaceDefinition {
    let mut raw = json!({"entry": "index.html"});
    if let Some(value) = reserve {
        raw["behavior"] = json!({"reserveWorkArea": value});
    }
    SurfaceDefinition::parse("panel", &raw).unwrap()
}

#[test]
fn fake_host_can_hide_and_show_without_recreating() {
    let mut host = HeadlessBackend::with_placements([PlacementKind::Edge]);
    let panel = panel_with_reservation(Some(true));
    host.create(&panel, SurfaceLayer::WithWindows, None)
        .unwrap();
    assert_eq!(host.reservations(), 0);
    assert_eq!(
        host.create(&panel, SurfaceLayer::WithWindows, None)
            .unwrap_err()
            .kind,
        BackendErrorKind::Failure
    );
    assert!(host.show("panel").unwrap().reserves_work_area);
    assert_eq!(host.reservations(), 1);
    assert!(host.show("panel").unwrap().reserves_work_area);
    assert_eq!(host.reservations(), 1);
    host.hide("panel").unwrap();
    host.hide("panel").unwrap();
    assert_eq!(host.reservations(), 0);
    assert!(host.show("panel").unwrap().reserves_work_area);
    assert_eq!(host.opened_total(), 1);
    host.destroy("panel").unwrap(); // can release a visible surface directly
    assert!(host.open_surfaces().is_empty());
    assert_eq!(host.reservations(), 0);
    assert_eq!(
        host.show("panel").unwrap_err().kind,
        BackendErrorKind::Failure
    );
}

#[test]
fn omitted_and_explicit_false_edge_reservations_stay_zero_through_lifecycle() {
    for reserve in [None, Some(false)] {
        let mut host = HeadlessBackend::new();
        host.create(
            &panel_with_reservation(reserve),
            SurfaceLayer::WithWindows,
            None,
        )
        .unwrap();
        for _ in 0..2 {
            assert!(
                !host.show("panel").unwrap().reserves_work_area,
                "{reserve:?}"
            );
            assert_eq!(host.reservations(), 0);
            host.hide("panel").unwrap();
            assert_eq!(host.reservations(), 0);
        }
        assert!(!host.show("panel").unwrap().reserves_work_area);
        host.destroy("panel").unwrap();
        assert!(host.open_surfaces().is_empty());
        assert_eq!(host.reservations(), 0);
        assert_eq!(host.opened_total(), 1);
    }
}

#[test]
fn non_edge_definitions_cannot_simulate_a_reservation() {
    let mut host = HeadlessBackend::new();
    let mut launcher = surface("launcher");
    // Even when a caller constructs a definition directly, only an edge can reserve.
    launcher.behavior.reserve_work_area = true;
    assert_eq!(launcher.placement.kind, PlacementKind::Floating);
    host.create(&launcher, SurfaceLayer::WithWindows, None)
        .unwrap();
    assert!(!host.show("launcher").unwrap().reserves_work_area);
    assert_eq!(host.reservations(), 0);
    host.destroy("launcher").unwrap();
}

#[test]
fn capabilities_are_per_host_and_refusal_has_no_side_effects() {
    use PlacementKind::{Desktop, Edge, Floating, Overlay, Popup};
    for (id, kind) in [
        ("panel", Edge),
        ("launcher", Floating),
        ("desktop", Desktop),
        ("notification", Overlay),
        ("calendar", Popup),
    ] {
        let def = surface(id);
        assert_eq!(def.placement.kind, kind);
        let mut host = HeadlessBackend::with_placements(
            PlacementKind::ALL.iter().copied().filter(|p| *p != kind),
        );
        assert!(!host.supports_placement(kind));
        assert_eq!(
            host.create(&def, SurfaceLayer::WithWindows, None)
                .unwrap_err()
                .kind,
            BackendErrorKind::Unsupported
        );
        assert!(host.open_surfaces().is_empty());
        assert_eq!(host.opened_total(), 0);
        assert_eq!(host.reservations(), 0);
        let mut capable = HeadlessBackend::with_placements([kind]);
        assert!(capable.supports_placement(kind));
        capable
            .create(&def, SurfaceLayer::WithWindows, None)
            .unwrap();
        capable.destroy(&def.id).unwrap(); // hidden surface
    }
}
