//! MIT-licensed, repository-owned synthetic reservation policy fixtures.
use glint_surfaces::{
    HeadlessBackend, PlacementKind, ReservationDecision, ReservationDeferral,
    ReservationObservation, SurfaceBackend, SurfaceDefinition, plan_reservation,
};
use serde_json::json;

fn edge(id: &str, reserve: bool) -> SurfaceDefinition {
    SurfaceDefinition::parse(
        id,
        &json!({
            "entry": "dist/index.html",
            "placement": {"kind": "edge", "anchor": "top", "height": 44},
            "behavior": {"focus": "none", "reserveWorkArea": reserve}
        }),
    )
    .unwrap()
}

#[test]
fn conflict_offers_overlay_without_mutating_an_existing_surface() {
    let mut backend = HeadlessBackend::new();
    backend.create(&edge("panel", true)).unwrap();
    backend.show("panel").unwrap();
    let requested = edge("custom:example.clock", true);
    let original = requested.clone();

    let outcome = plan_reservation(&requested, ReservationObservation::Conflict, &backend);

    assert_eq!(outcome, ReservationDecision::Offer(PlacementKind::Overlay));
    assert_eq!(requested, original);
    assert_eq!(backend.open_surfaces(), ["panel"]);
    assert_eq!(backend.reservations(), 1);
    assert_eq!(backend.opened_total(), 1);
}

#[test]
fn a_standard_panel_can_offer_a_float_but_not_an_undeclared_overlay() {
    let backend = HeadlessBackend::new();
    let panel = edge("panel", true);
    assert_eq!(
        plan_reservation(&panel, ReservationObservation::Conflict, &backend),
        ReservationDecision::Offer(PlacementKind::Floating)
    );

    let overlay_only_alternative =
        HeadlessBackend::with_placements([PlacementKind::Edge, PlacementKind::Overlay]);
    assert_eq!(
        plan_reservation(
            &panel,
            ReservationObservation::Conflict,
            &overlay_only_alternative
        ),
        ReservationDecision::Deferred(ReservationDeferral::NoSafeAlternative)
    );
}

#[test]
fn unknown_or_unsupported_reservations_do_not_become_success() {
    let backend = HeadlessBackend::new();
    let panel = edge("panel", true);
    assert_eq!(
        plan_reservation(&panel, ReservationObservation::Unknown, &backend),
        ReservationDecision::Deferred(ReservationDeferral::ObservationUnavailable)
    );
    assert_eq!(
        plan_reservation(&panel, ReservationObservation::Free, &backend),
        ReservationDecision::MayAttempt
    );

    let no_edge = HeadlessBackend::with_placements([PlacementKind::Overlay]);
    assert_eq!(
        plan_reservation(&panel, ReservationObservation::Free, &no_edge),
        ReservationDecision::Deferred(ReservationDeferral::RequestedPlacementUnsupported)
    );
    let nonreserving = edge("panel", false);
    assert_eq!(
        plan_reservation(&nonreserving, ReservationObservation::Conflict, &no_edge),
        ReservationDecision::NotRequested
    );
    assert!(backend.open_surfaces().is_empty());
    assert!(no_edge.open_surfaces().is_empty());
}
