//! PRF-005 in the shell: every surface is on the monitors the profile gives it,
//! follows them when they change, and is hidden on a workspace where the user
//! does not want it. Over the in-memory host.
//!
//! Run with `cargo test -p glint-shell --test monitors`.

use std::collections::BTreeMap;

use glint_shell::{
    BackendErrorKind, DesktopContext, HeadlessBackend, PresentRequest, Shell, ShellService,
};
use glint_surfaces::{
    DisplayGeometry, DisplayRotation, DisplayTopology, LogicalPoint, PhysicalInsets, PhysicalRect,
    PlaceOverride, SurfaceDefinition, SurfacePlaces,
};
use serde_json::{Value, json};

fn surface(id: &str, placement: Value, behavior: Value) -> SurfaceDefinition {
    let surface = json!({ "entry": "index.html", "placement": placement, "behavior": behavior });
    SurfaceDefinition::parse(id, &surface).unwrap()
}

fn panel() -> SurfaceDefinition {
    surface(
        "panel",
        json!({ "anchor": "top", "height": 40, "monitor": "all" }),
        json!({ "reserveWorkArea": true }),
    )
}

fn dock() -> SurfaceDefinition {
    surface(
        "dock",
        json!({ "kind": "floating", "anchor": "bottom", "width": 600, "height": 72 }),
        json!({}),
    )
}

fn desktop(primary: &str, keys: &[&str], workspace: Option<u32>) -> DesktopContext {
    let screen = PhysicalRect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    let displays = keys.iter().zip(0_u32..).map(|(key, n)| DisplayGeometry {
        id: (*key).to_owned(),
        logical_origin: LogicalPoint {
            x: f64::from(n) * 1920.0,
            y: 0.0,
        },
        native_size: (screen.width, screen.height),
        scale: 1.0,
        rotation: DisplayRotation::Deg0,
        work_area: screen,
        safe_insets: PhysicalInsets::default(),
        reservation_insets: PhysicalInsets::default(),
    });
    DesktopContext {
        displays: DisplayTopology {
            displays: displays.collect(),
            primary: Some(primary.to_owned()),
            active: None,
        },
        workspace,
        ..DesktopContext::default()
    }
}

/// The dock on the desk's monitor alone, and not on workspace 2.
fn request() -> PresentRequest {
    let place = |visible| PlaceOverride {
        visible,
        placement: None,
    };
    let dock_places = SurfacePlaces {
        monitors: BTreeMap::from([
            ("primary".to_owned(), place(false)),
            ("desk".to_owned(), place(true)),
        ]),
        workspaces: BTreeMap::from([(2, place(false))]),
    };
    PresentRequest::new("dev.example.theme", "1.0.0", vec![panel(), dock()])
        .with_places(BTreeMap::from([("dock".to_owned(), dock_places)]))
}

fn on(backend: &HeadlessBackend, id: &str) -> Vec<String> {
    let places = backend.places(id).into_iter();
    places.map(|place| place.display).collect()
}

#[test]
fn surfaces_follow_the_monitors_and_the_workspace() {
    let backend = HeadlessBackend::new();
    let mut shell = Shell::new(backend.clone());
    // Known before anything is presented, as after a theme change.
    let docked = desktop("laptop", &["laptop", "desk"], Some(1));
    assert!(shell.desktop_changed(docked.clone()).is_empty());
    let report = shell.present(request()).unwrap();
    assert!(report.failed.is_empty(), "{report:?}");
    assert_eq!(on(&backend, "panel"), ["desk", "laptop"]);
    assert_eq!(on(&backend, "dock"), ["desk"]);
    assert_eq!(backend.visible_surfaces(), ["dock", "panel"]);

    let undocked = desktop("laptop", &["laptop"], Some(1));
    assert!(shell.desktop_changed(undocked).is_empty());
    assert_eq!(on(&backend, "panel"), ["laptop"]);
    assert_eq!(on(&backend, "dock"), ["laptop"]);
    assert_eq!(backend.visible_surfaces(), ["dock", "panel"]);

    let other = desktop("laptop", &["laptop", "desk"], Some(2));
    assert!(shell.desktop_changed(other.clone()).is_empty());
    assert_eq!(backend.visible_surfaces(), ["panel"]);
    // Theme code cannot bring it back there; it is there again on the way back.
    shell.show_surface("dock").unwrap();
    assert_eq!(backend.visible_surfaces(), ["panel"]);
    // Another theme or profile is staged by the same rules.
    let staged = shell.stage(request(), false).unwrap();
    assert_eq!(staged.opened, ["panel", "dock"]);
    assert!(shell.promote().is_complete());
    assert_eq!(backend.visible_surfaces(), ["panel#2"]);
    assert!(shell.desktop_changed(docked).is_empty());
    assert_eq!(backend.visible_surfaces(), ["dock#2", "panel#2"]);
    assert_eq!(on(&backend, "dock#2"), ["desk"]);

    // A renderer that died comes back where it was.
    assert!(shell.renderer_lost("dock").unwrap());
    shell.reload_surface("dock").unwrap();
    assert_eq!(on(&backend, "dock#2"), ["desk"]);
    assert_eq!(backend.visible_surfaces(), ["dock#2", "panel#2"]);
    assert_eq!(shell.close_all().unwrap().closed.len(), 2);
}

#[test]
fn a_host_that_does_not_name_its_monitors_places_surfaces_itself() {
    let backend = HeadlessBackend::new();
    let mut shell = Shell::new(backend.clone());
    shell.present(request()).unwrap();
    assert_eq!(backend.visible_surfaces(), ["dock", "panel"]);
    assert!(backend.places("dock").is_empty());
}

#[test]
fn without_a_usable_monitor_a_surface_is_hidden_and_not_somewhere() {
    let backend = HeadlessBackend::new();
    let mut shell = Shell::new(backend.clone());
    shell.present(request()).unwrap();
    // The primary one is not among the connected ones.
    let failed = shell.desktop_changed(desktop("gone", &["other"], None));
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(failed[0].id, "dock");
    assert_eq!(failed[0].error.kind, BackendErrorKind::Unavailable);
    // The panel is on every monitor, so it needs no primary one.
    assert_eq!(backend.visible_surfaces(), ["panel"]);
    let back = shell.desktop_changed(desktop("other", &["other"], None));
    assert!(back.is_empty());
    assert_eq!(backend.visible_surfaces(), ["dock", "panel"]);
}
