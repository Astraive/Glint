//! PRF-005 through the whole core: the places in `profile.json`, the
//! capabilities of the host and what it observes decide which monitor has which
//! surface.
//!
//! Run with `cargo test -p glint-core --test monitor_profiles`.

mod support;

use glint_core::{Daemon, DesktopContext, HeadlessBackend};
use glint_schema::{Profile, parse_profile};
use glint_surfaces::{
    DisplayGeometry, DisplayRotation, DisplayTopology, LogicalPoint, PhysicalInsets, PhysicalRect,
};
use serde_json::{Value, json};
use support::*;

const DESK: &str = "display-00c0ffee00c0ffee";

fn desktop(keys: &[&str], workspace: Option<u32>) -> DesktopContext {
    let displays = keys.iter().zip(0_u32..).map(|(key, n)| DisplayGeometry {
        id: (*key).to_owned(),
        logical_origin: LogicalPoint {
            x: f64::from(n) * 1920.0,
            y: 0.0,
        },
        native_size: (1920, 1080),
        scale: 1.0,
        rotation: DisplayRotation::Deg0,
        work_area: PhysicalRect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        },
        safe_insets: PhysicalInsets::default(),
        reservation_insets: PhysicalInsets::default(),
    });
    DesktopContext {
        displays: DisplayTopology {
            displays: displays.collect(),
            primary: Some("display-laptop".to_owned()),
            active: None,
        },
        workspace,
        ..DesktopContext::default()
    }
}

fn placed() -> Profile {
    let mut document: Value = serde_json::from_str(&mix().to_json_string()).unwrap();
    document["monitors"] = json!({
        "primary": { "dock": { "visible": false } },
        DESK: { "dock": { "anchor": "left" } },
    });
    document["workspaces"] = json!({ "2": { "dock": { "visible": false } } });
    parse_profile(&document.to_string()).unwrap()
}

#[test]
fn a_profile_puts_a_surface_on_a_monitor_and_a_workspace_takes_it_away() {
    for workspaces in [true, false] {
        let home = Home::new();
        home.activate_mix();
        let backend = HeadlessBackend::new();
        let mut offered = SHOWN.to_vec();
        if workspaces {
            offered.push("desktop.workspaces.read");
        }
        let mut runtime = home.runtime(Daemon::new(host(&offered)), &backend);
        runtime.start().unwrap();
        runtime
            .apply_profile(profile_request(placed()), &mut |_| false)
            .unwrap();
        let resolution = &runtime.ready_report().unwrap().theme.resolution;
        let said = resolution
            .diagnostics
            .iter()
            .any(|found| found.code.as_str() == "GLINT_RESOLVE_WORKSPACES_UNAVAILABLE");
        assert_eq!(said, !workspaces, "{:?}", resolution.diagnostics);

        // An apply may have given the surface a second key.
        let dock = || {
            let keys = backend.open_surfaces();
            let key = keys.iter().find(|key| key.starts_with("dock")).unwrap();
            let shown = backend.visible_surfaces().contains(key);
            let places = backend.places(key);
            shown.then(|| {
                let place = places.first().expect("shown somewhere");
                assert_eq!(places.len(), 1);
                (place.display.clone(), place.placement.anchor.unwrap())
            })
        };
        let at = |display: &str| Some((display.to_owned(), glint_surfaces::Anchor::Left));
        runtime.desktop_changed(desktop(&["display-laptop", DESK], Some(1)));
        assert_eq!(dock(), at(DESK));
        runtime.desktop_changed(desktop(&["display-laptop"], Some(1)));
        assert_eq!(dock(), at("display-laptop"));
        runtime.desktop_changed(desktop(&[DESK, "display-laptop"], Some(2)));
        assert_eq!(dock(), if workspaces { None } else { at(DESK) });
        runtime.desktop_changed(desktop(&[DESK, "display-laptop"], Some(1)));
        assert_eq!(dock(), at(DESK));
    }
}
