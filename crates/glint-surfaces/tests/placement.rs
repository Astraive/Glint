//! Repository-owned synthetic display layouts (MIT, see the repository LICENSE).
//! No display identity, geometry, or other data is collected from a real host.

use glint_surfaces::{
    DisplayGeometry, DisplayRotation, DisplayTopology, LayoutError, LayoutRequest, LogicalPoint,
    LogicalRect, LogicalSize, PhysicalInsets, PhysicalRect, ResolvedPlacement, SurfaceDefinition,
    SurfacePlacement,
};
use serde_json::{Value, json};

fn request(kind: &str, placement: Value) -> SurfacePlacement {
    let mut placement = placement.as_object().unwrap().clone();
    placement.insert("kind".into(), json!(kind));
    SurfaceDefinition::parse(
        "custom:test.geometry",
        &json!({
            "entry": "index.html",
            "behavior": { "focus": "none" },
            "placement": placement
        }),
    )
    .unwrap()
    .placement
}

fn point(x: f64, y: f64) -> LogicalPoint {
    LogicalPoint { x, y }
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> LogicalRect {
    LogicalRect {
        x,
        y,
        width,
        height,
    }
}

fn physical(x: u32, y: u32, width: u32, height: u32) -> PhysicalRect {
    PhysicalRect {
        x,
        y,
        width,
        height,
    }
}

fn display(id: &str, origin: LogicalPoint, scale: f64) -> DisplayGeometry {
    DisplayGeometry {
        id: id.into(),
        logical_origin: origin,
        native_size: (1500, 900),
        scale,
        rotation: DisplayRotation::Deg0,
        work_area: physical(0, 0, 1500, 900),
        safe_insets: PhysicalInsets::default(),
        reservation_insets: PhysicalInsets::default(),
    }
}

fn topology(displays: Vec<DisplayGeometry>) -> DisplayTopology {
    DisplayTopology {
        displays,
        primary: Some("primary".into()),
        active: None,
    }
}

fn only(topology: &DisplayTopology, request: &LayoutRequest<'_>) -> ResolvedPlacement {
    let mut placements = SurfacePlacement::resolve(topology, request).unwrap();
    assert_eq!(placements.len(), 1);
    placements.remove(0)
}

fn assert_reachable(bounds: LogicalRect, canvas: LogicalRect) {
    assert!(bounds.width > 0.0 && bounds.height > 0.0);
    assert!(bounds.x >= canvas.x && bounds.y >= canvas.y);
    assert!(bounds.x + bounds.width <= canvas.x + canvas.width);
    assert!(bounds.y + bounds.height <= canvas.y + canvas.height);
}

#[test]
fn fractional_scale_intersects_work_area_safe_edges_and_existing_reservations_once() {
    let mut display = display("primary", point(-1260.0, -40.0), 1.25);
    display.work_area = physical(10, 25, 1475, 820);
    display.safe_insets.top = 50;
    display.safe_insets.left = 15;
    display.reservation_insets.top = 40;
    display.reservation_insets.right = 35;
    let topology = topology(vec![display]);
    let placement = request(
        "floating",
        json!({ "anchor": "top-left", "width": 400, "height": 250, "margin": 8 }),
    );
    let actual = only(&topology, &LayoutRequest::new(&placement));

    assert_eq!(actual.display_bounds, rect(-1260.0, -40.0, 1200.0, 720.0));
    assert_eq!(actual.safe_bounds, rect(-1248.0, 0.0, 1160.0, 636.0));
    assert_eq!(actual.bounds, rect(-1240.0, 8.0, 400.0, 250.0));
    assert_reachable(actual.bounds, actual.safe_bounds);
}

#[test]
fn clockwise_quarter_turns_move_native_exclusions_to_the_correct_visible_edge() {
    let mut display = display("primary", point(990.0, -420.0), 1.5);
    display.work_area = physical(30, 60, 1380, 810);
    display.safe_insets.right = 120;
    display.reservation_insets.top = 90;
    let placement = request(
        "floating",
        json!({ "anchor": "bottom-right", "width": 100, "height": 120 }),
    );
    let requested = LayoutRequest::new(&placement);
    for (rotation, safe, bounds) in [
        (
            DisplayRotation::Deg90,
            rect(1010.0, -400.0, 520.0, 900.0),
            rect(1430.0, 380.0, 100.0, 120.0),
        ),
        (
            DisplayRotation::Deg270,
            rect(1050.0, -340.0, 520.0, 900.0),
            rect(1470.0, 440.0, 100.0, 120.0),
        ),
        (
            DisplayRotation::Deg180,
            rect(1070.0, -400.0, 900.0, 520.0),
            rect(1870.0, 0.0, 100.0, 120.0),
        ),
    ] {
        display.rotation = rotation;
        let actual = only(&topology(vec![display.clone()]), &requested);
        assert_eq!(actual.safe_bounds, safe);
        assert_eq!(actual.bounds, bounds);
        assert_reachable(actual.bounds, actual.safe_bounds);
    }
}

#[test]
fn hot_unplug_and_unknown_profile_ids_fall_back_to_the_current_primary() {
    let mut topology = topology(vec![
        display("primary", point(0.0, 0.0), 1.25),
        display("side", point(-1000.0, -80.0), 1.5),
    ]);
    topology.active = Some("side".into());
    let placement = request(
        "overlay",
        json!({ "monitor": "active", "anchor": "bottom-right", "width": 200, "height": 100 }),
    );
    let mut requested = LayoutRequest::new(&placement);
    let active = only(&topology, &requested);
    assert_eq!(active.display_id, "side");
    assert_eq!(active.bounds, rect(-200.0, 420.0, 200.0, 100.0));
    requested.display_override = Some("unknown");
    assert_eq!(only(&topology, &requested).display_id, "primary");

    topology.displays.pop();
    for override_id in [None, Some("side")] {
        requested.display_override = override_id;
        let fallback = only(&topology, &requested);
        assert_eq!(fallback.display_id, "primary");
        assert_eq!(fallback.bounds, rect(1000.0, 620.0, 200.0, 100.0));
        assert_reachable(fallback.bounds, fallback.safe_bounds);
    }

    // The same stable ID may return with updated origin, work area and scale.
    let mut replugged = display("side", point(-1200.0, 150.0), 1.25);
    replugged.work_area = physical(25, 25, 1450, 850);
    topology.displays.push(replugged);
    assert_eq!(
        only(&topology, &requested).bounds,
        rect(-220.0, 750.0, 200.0, 100.0)
    );
}

#[test]
fn all_is_sorted_stably_and_profile_may_select_one_display() {
    let mut topology = topology(vec![
        display("primary", point(0.0, 0.0), 1.25),
        display("external", point(-1000.0, 0.0), 1.5),
    ]);
    let placement = request("desktop", json!({ "monitor": "all" }));
    let mut requested = LayoutRequest::new(&placement);
    let first = SurfacePlacement::resolve(&topology, &requested).unwrap();
    assert_eq!(
        first
            .iter()
            .map(|p| p.display_id.as_str())
            .collect::<Vec<_>>(),
        ["external", "primary"]
    );
    topology.displays.reverse();
    assert_eq!(
        SurfacePlacement::resolve(&topology, &requested).unwrap(),
        first
    );
    requested.display_override = Some("external");
    assert_eq!(only(&topology, &requested).display_id, "external");
}

#[test]
fn edge_surfaces_span_the_usable_edge_with_only_the_anchored_side_inset() {
    let mut display = display("primary", point(10.0, 20.0), 1.5);
    display.work_area = physical(30, 45, 1440, 810);
    let topology = topology(vec![display]);
    for (anchor, thickness, bounds) in [
        ("top", "height", rect(30.0, 60.0, 960.0, 40.0)),
        ("bottom", "height", rect(30.0, 540.0, 960.0, 40.0)),
        ("left", "width", rect(40.0, 50.0, 40.0, 540.0)),
        ("right", "width", rect(940.0, 50.0, 40.0, 540.0)),
    ] {
        let placement = request(
            "edge",
            json!({ "anchor": anchor, (thickness): 40, "margin": 10 }),
        );
        let actual = only(&topology, &LayoutRequest::new(&placement));
        assert_eq!(actual.bounds, bounds);
        assert_reachable(actual.bounds, actual.safe_bounds);
    }
}

#[test]
fn measured_size_is_used_per_missing_axis_and_clamped_to_manifest_min_max() {
    let topology = topology(vec![display("primary", point(0.0, 0.0), 1.5)]);
    let placement = request(
        "overlay",
        json!({ "anchor": "center", "width": 200, "minWidth": 150, "maxWidth": 300, "minHeight": 160, "maxHeight": 240 }),
    );
    let mut requested = LayoutRequest::new(&placement);
    requested.measured_size = Some(LogicalSize {
        width: 120.0,
        height: 300.0,
    });
    assert_eq!(
        only(&topology, &requested).bounds,
        rect(400.0, 180.0, 200.0, 240.0)
    );
    requested.measured_size = Some(LogicalSize {
        width: 900.0,
        height: 130.0,
    });
    assert_eq!(
        only(&topology, &requested).bounds,
        rect(400.0, 220.0, 200.0, 160.0)
    );
    requested.measured_size = None;
    assert_eq!(
        SurfacePlacement::resolve(&topology, &requested),
        Err(LayoutError::MissingSize)
    );
}

#[test]
fn popup_trigger_is_optional_and_never_places_geometry_outside_safe_bounds() {
    let topology = topology(vec![display("primary", point(0.0, 0.0), 1.5)]);
    let placement = request(
        "popup",
        json!({ "anchor": "top-left", "width": 100, "height": 80, "margin": 10 }),
    );
    let mut requested = LayoutRequest::new(&placement);
    assert_eq!(
        only(&topology, &requested).bounds,
        rect(10.0, 10.0, 100.0, 80.0)
    );
    requested.popup_trigger = Some(point(50.0, 100.0));
    assert_eq!(
        only(&topology, &requested).bounds,
        rect(60.0, 110.0, 100.0, 80.0)
    );
    requested.popup_trigger = Some(point(3000.0, 800.0));
    let actual = only(&topology, &requested);
    assert_eq!(actual.bounds, rect(900.0, 520.0, 100.0, 80.0));
    assert_reachable(actual.bounds, actual.safe_bounds);
}

#[test]
fn desktop_fills_rotated_panel_but_reports_the_smaller_safe_region() {
    let mut display = display("primary", point(0.0, 0.0), 1.5);
    display.rotation = DisplayRotation::Deg90;
    display.work_area = physical(0, 30, 1470, 840);
    let topology = topology(vec![display]);
    let placement = request("desktop", json!({}));
    let actual = only(&topology, &LayoutRequest::new(&placement));
    assert_eq!(actual.bounds, rect(0.0, 0.0, 600.0, 1000.0));
    assert_eq!(actual.safe_bounds, rect(20.0, 0.0, 560.0, 980.0));
}

#[test]
fn small_viewport_clamps_oversized_margins_and_minimums_without_hiding_surface() {
    let mut display = display("primary", point(-2.0, -10.0), 1.25);
    display.work_area = physical(0, 0, 1, 5);
    let topology = topology(vec![display]);
    let placement = request(
        "floating",
        json!({ "anchor": "bottom-right", "minWidth": 500, "minHeight": 600, "width": 500, "height": 600, "margin": 1024 }),
    );
    let actual = only(&topology, &LayoutRequest::new(&placement));
    assert_eq!(actual.bounds, rect(-2.0, -10.0, 0.8, 4.0));
    assert_reachable(actual.bounds, actual.safe_bounds);
}

#[test]
fn invalid_or_unavailable_inputs_cannot_be_reported_as_success() {
    let placement = request("desktop", json!({}));
    let requested = LayoutRequest::new(&placement);
    assert_eq!(
        SurfacePlacement::resolve(&topology(vec![]), &requested),
        Err(LayoutError::NoDisplays)
    );

    let valid = display("primary", point(0.0, 0.0), 1.25);
    let mut absent_primary = topology(vec![valid.clone()]);
    absent_primary.primary = Some("disconnected".into());
    assert_eq!(
        SurfacePlacement::resolve(&absent_primary, &requested),
        Err(LayoutError::NoPrimaryDisplay)
    );

    for invalid in [
        DisplayGeometry {
            scale: 0.0,
            ..valid.clone()
        },
        DisplayGeometry {
            scale: f64::NAN,
            ..valid.clone()
        },
        DisplayGeometry {
            scale: f64::INFINITY,
            ..valid.clone()
        },
        DisplayGeometry {
            logical_origin: point(f64::MAX, 0.0),
            ..valid.clone()
        },
        DisplayGeometry {
            work_area: physical(u32::MAX, 0, 100, 100),
            ..valid.clone()
        },
        DisplayGeometry {
            native_size: (0, 900),
            ..valid.clone()
        },
        DisplayGeometry {
            id: String::new(),
            ..valid.clone()
        },
        DisplayGeometry {
            safe_insets: PhysicalInsets {
                left: 1501,
                ..PhysicalInsets::default()
            },
            ..valid.clone()
        },
    ] {
        assert!(matches!(
            SurfacePlacement::resolve(&topology(vec![invalid]), &requested),
            Err(LayoutError::InvalidDisplay { .. })
        ));
    }
    assert!(matches!(
        SurfacePlacement::resolve(&topology(vec![valid.clone(), valid.clone()]), &requested),
        Err(LayoutError::InvalidDisplay { .. })
    ));

    // Individually valid exclusions may leave no area when combined.
    let conflicting = DisplayGeometry {
        safe_insets: PhysicalInsets {
            left: 1000,
            ..PhysicalInsets::default()
        },
        reservation_insets: PhysicalInsets {
            right: 600,
            ..PhysicalInsets::default()
        },
        ..valid
    };
    assert!(matches!(
        SurfacePlacement::resolve(&topology(vec![conflicting]), &requested),
        Err(LayoutError::NoUsableArea { .. })
    ));
}

#[test]
fn common_fractional_scale_with_an_exact_shared_right_edge_is_not_rejected() {
    // Reconstructing both right edges from origin + width independently
    // can otherwise put the inset rectangle one floating-point step outside.
    let mut display = display("primary", point(-291.0, 32.0), 1.5);
    display.native_size = (1119, 900);
    display.work_area = physical(2, 0, 1117, 900);
    let placement = request(
        "floating",
        json!({ "anchor": "bottom-right", "width": 333, "height": 199 }),
    );
    let actual = only(&topology(vec![display]), &LayoutRequest::new(&placement));
    assert_reachable(actual.safe_bounds, actual.display_bounds);
    assert_reachable(actual.bounds, actual.safe_bounds);
    assert_eq!(actual.bounds.width, 333.0);
    assert!((actual.bounds.x + actual.bounds.width - 455.0).abs() < 1e-10);
}

#[test]
fn all_nine_anchors_choose_the_expected_safe_area_edges_or_centers() {
    let mut display = display("primary", point(-199.0, 33.0), 1.5);
    display.work_area = physical(36, 42, 1350, 780);
    let topology = topology(vec![display]);
    for (anchor, x, y) in [
        ("top-left", -167.0, 69.0),
        ("top", 225.0, 69.0),
        ("top-right", 617.0, 69.0),
        ("left", -167.0, 271.0),
        ("center", 225.0, 271.0),
        ("right", 617.0, 271.0),
        ("bottom-left", -167.0, 473.0),
        ("bottom", 225.0, 473.0),
        ("bottom-right", 617.0, 473.0),
    ] {
        let placement = request(
            "floating",
            json!({ "anchor": anchor, "width": 100, "height": 100, "margin": 8 }),
        );
        let actual = only(&topology, &LayoutRequest::new(&placement));
        assert_eq!(actual.bounds, rect(x, y, 100.0, 100.0), "{anchor}");
        assert_reachable(actual.bounds, actual.safe_bounds);
    }
}

#[test]
fn invalid_runtime_measurements_and_triggers_are_typed_failures() {
    use glint_surfaces::BackendErrorKind;

    let topology = topology(vec![display("primary", point(0.0, 0.0), 1.5)]);
    let placement = request("popup", json!({ "width": 100 }));
    let mut requested = LayoutRequest::new(&placement);
    let error = SurfacePlacement::resolve(&topology, &requested).unwrap_err();
    assert_eq!(error, LayoutError::MissingSize);
    assert_eq!(error.kind(), BackendErrorKind::Unavailable);

    requested.measured_size = Some(LogicalSize {
        width: 100.0,
        height: f64::NAN,
    });
    let error = SurfacePlacement::resolve(&topology, &requested).unwrap_err();
    assert!(matches!(error, LayoutError::InvalidRequest(_)));
    assert_eq!(error.kind(), BackendErrorKind::Failure);

    requested.measured_size = Some(LogicalSize {
        width: 100.0,
        height: 100.0,
    });
    requested.popup_trigger = Some(point(10.0, f64::INFINITY));
    assert!(matches!(
        SurfacePlacement::resolve(&topology, &requested),
        Err(LayoutError::InvalidRequest(_))
    ));
}

#[test]
fn optional_margin_cannot_shrink_a_surface_below_a_satisfiable_minimum() {
    let topology = topology(vec![display("primary", point(0.0, 0.0), 1.5)]);
    let placement = request(
        "overlay",
        json!({ "anchor": "bottom-right", "width": 500, "height": 450, "minWidth": 500, "minHeight": 450, "margin": 1024 }),
    );
    let actual = only(&topology, &LayoutRequest::new(&placement));
    assert_eq!(actual.bounds, rect(0.0, 0.0, 500.0, 450.0));
    assert_reachable(actual.bounds, actual.safe_bounds);
}

#[test]
fn no_surface_above_the_desktop_can_cover_a_whole_display() {
    let topology = topology(vec![display("primary", point(0.0, 0.0), 1.0)]);
    let bounds = |kind: &str, placement| {
        let placement = request(kind, placement);
        only(&topology, &LayoutRequest::new(&placement)).bounds
    };
    let huge = json!({ "anchor": "center", "width": 16384, "height": 16384 });
    for kind in ["overlay", "floating", "popup"] {
        let covered = bounds(kind, huge.clone());
        assert_eq!(covered.width, 1500.0, "{kind}");
        assert_eq!(
            covered.height, 720.0,
            "{kind}: a fifth of 900 stays visible"
        );
    }
    let top = bounds("edge", json!({ "anchor": "top", "height": 16384 }));
    assert_eq!((top.width, top.height), (1500.0, 720.0));
    let left = bounds("edge", json!({ "anchor": "left", "width": 16384 }));
    assert_eq!((left.width, left.height), (1200.0, 900.0));
    // Covering one direction only leaves enough of the desktop in view.
    let tall = bounds(
        "overlay",
        json!({ "anchor": "left", "width": 600, "height": 900 }),
    );
    assert_eq!((tall.width, tall.height), (600.0, 900.0));
}

/// MGR-008: the manager's layout editor draws a surface where the desktop puts
/// it. Its own geometry (`apps/desktop/src/customize/layout.ts`) is held to the
/// same cases in `apps/desktop/test/layout-editor.test.ts`.
#[test]
fn the_layout_editor_and_the_desktop_agree() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/editor-layout.json")).unwrap();
    assert!(cases.len() > 10);
    for case in cases {
        let number = |value: &Value| u32::try_from(value.as_u64().unwrap()).unwrap();
        let shape = &case["display"];
        let mut display = display("primary", point(0.0, 0.0), shape["scale"].as_f64().unwrap());
        display.native_size = (number(&shape["native"][0]), number(&shape["native"][1]));
        let work = &shape["work"];
        display.work_area = physical(
            number(&work[0]),
            number(&work[1]),
            number(&work[2]),
            number(&work[3]),
        );
        let kind = case["placement"]["kind"].as_str().unwrap();
        let placement = request(kind, case["placement"].clone());
        let bounds = only(&topology(vec![display]), &LayoutRequest::new(&placement)).bounds;
        let expected: Vec<f64> = serde_json::from_value(case["bounds"].clone()).unwrap();
        for (found, expected) in [bounds.x, bounds.y, bounds.width, bounds.height]
            .into_iter()
            .zip(expected)
        {
            assert!((found - expected).abs() < 0.001, "{case}: {bounds:?}");
        }
    }
}
