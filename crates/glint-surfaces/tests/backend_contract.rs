//! Synthetic Glint-owned surfaces; no package code or native host is run.
use glint_surfaces::{
    BackendErrorKind, HeadlessBackend, PlacementKind, SurfaceBackend, SurfaceDefinition,
};
use serde_json::json;

fn surface(id: &str) -> SurfaceDefinition {
    SurfaceDefinition::parse(id, &json!({"entry":"index.html"})).unwrap()
}

#[test]
fn fake_host_can_hide_and_show_without_recreating() {
    let mut host = HeadlessBackend::with_placements([PlacementKind::Edge]);
    let panel = surface("panel");
    host.create(&panel).unwrap();
    assert_eq!(host.reservations(), 0);
    assert_eq!(
        host.create(&panel).unwrap_err().kind,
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
            host.create(&def).unwrap_err().kind,
            BackendErrorKind::Unsupported
        );
        assert!(host.open_surfaces().is_empty());
        assert_eq!(host.opened_total(), 0);
        assert_eq!(host.reservations(), 0);
        let mut capable = HeadlessBackend::with_placements([kind]);
        assert!(capable.supports_placement(kind));
        capable.create(&def).unwrap();
        capable.destroy(&def.id).unwrap(); // hidden surface
    }
}
