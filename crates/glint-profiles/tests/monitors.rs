//! PRF-005: a profile's places for single monitors and workspaces, from
//! `profile.json` to where a surface is. A monitor is found again by its own
//! key, an unknown one falls back to the primary one, and a workspace counts only
//! where the host has workspaces.
//!
//! Run with `cargo test -p glint-profiles --test monitors`.

mod common;

use common::*;
use glint_profiles::{
    HostEnvironment, ResolveCode, ResolvedPlan, Severity, ThemeSet, WORKSPACES_CAPABILITY, resolve,
};
use glint_surfaces::{
    DisplayGeometry, DisplayIdentity, DisplayRotation, DisplayTopology, LogicalPoint,
    PhysicalInsets, PhysicalRect, display_keys,
};
use serde_json::json;

fn topology(primary: &str, keys: &[&str]) -> DisplayTopology {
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
    DisplayTopology {
        displays: displays.collect(),
        primary: Some(primary.to_owned()),
        active: None,
    }
}

/// `(monitor, height)` of the default theme's panel.
fn panel(
    plan: &ResolvedPlan,
    displays: &DisplayTopology,
    workspace: Option<u32>,
) -> Vec<(String, Option<u32>)> {
    let surface = &plan.surfaces["panel"];
    let places = surface.places();
    places
        .on(&surface.definition.placement, displays, workspace)
        .unwrap()
        .into_iter()
        .map(|place| (place.display, place.placement.height))
        .collect()
}

fn document(own: &str) -> glint_schema::Profile {
    profile(json!({
        "schemaVersion": 1, "id": "work", "name": "Work",
        "monitors": {
            own: { "panel": { "height": 52 } },
            "primary": { "panel": { "visible": false } },
        },
        "workspaces": {
            "2": { "panel": { "visible": false } },
            "3": { "panel": { "height": 60 } },
        },
    }))
}

#[test]
fn docking_moves_a_surface_to_its_monitor_and_undocking_to_the_primary_one() {
    let desk = |connector: &str| DisplayIdentity {
        vendor: "Acme".into(),
        model: "Fixture".into(),
        serial: "4711".into(),
        connector: connector.into(),
    };
    let own = display_keys(&[desk("DP-1")]).remove(0);
    let plan = resolve(
        &document(&own),
        &ThemeSet::new(),
        &default_theme(),
        &HostEnvironment::new(),
    );
    assert!(plan.diagnostics.is_empty(), "{:#?}", plan.diagnostics);

    let docked = topology("laptop", &["laptop", &own]);
    assert_eq!(panel(&plan, &docked, None), [(own.clone(), Some(52))]);
    let undocked = topology("laptop", &["laptop"]);
    assert_eq!(
        panel(&plan, &undocked, None),
        [("laptop".to_owned(), Some(52))]
    );
    // The same monitor at another socket has the same key.
    let again = display_keys(&[desk("HDMI-A-1")]).remove(0);
    let docked = topology("laptop", &[&again, "laptop"]);
    assert_eq!(panel(&plan, &docked, None), [(own.clone(), Some(52))]);
    // Another monitor on the desk is not it.
    let other = topology("laptop", &["display-other", "laptop"]);
    assert_eq!(
        panel(&plan, &other, None),
        [("laptop".to_owned(), Some(52))]
    );
}

#[test]
fn a_workspace_counts_only_where_the_host_has_workspaces() {
    let displays = topology("laptop", &["laptop", "display-desk"]);
    let desk = |height| vec![("display-desk".to_owned(), Some(height))];
    let themes = ThemeSet::new();
    let with = |host: &HostEnvironment| {
        resolve(&document("display-desk"), &themes, &default_theme(), host)
    };

    let plan = with(&HostEnvironment::new());
    assert_eq!(panel(&plan, &displays, Some(1)), desk(52));
    assert!(panel(&plan, &displays, Some(2)).is_empty());
    assert_eq!(panel(&plan, &displays, Some(3)), desk(60));
    let shown = plan.to_json();
    let workspaces = &shown["surfaces"]["panel"]["workspaces"];
    assert_eq!(
        workspaces["2"],
        json!({ "visible": false, "placement": null })
    );
    assert_eq!(workspaces["3"]["placement"]["height"], 60);

    let without = HostEnvironment::new().with_unusable_capability(WORKSPACES_CAPABILITY);
    let plan = with(&without);
    // Not even when a host names a workspace without offering them.
    for workspace in [None, Some(2), Some(3)] {
        assert_eq!(panel(&plan, &displays, workspace), desk(52));
    }
    let [found] = plan.diagnostics.as_slice() else {
        panic!("{:#?}", plan.diagnostics);
    };
    assert_eq!(found.code, ResolveCode::WorkspacesUnavailable);
    assert_eq!(found.severity, Severity::Info);
    assert_eq!(found.pointer, "/workspaces");
    assert!(
        plan.to_json()["surfaces"]["panel"]
            .get("workspaces")
            .is_none()
    );
}

#[test]
fn a_workspace_s_mistakes_are_said_and_change_nothing() {
    let p = profile(json!({
        "schemaVersion": 1, "id": "work", "name": "Work",
        "workspaces": { "1": {
            "panel": { "visible": "no", "anchor": "middle" },
            "custom:dev.example.gone": {},
        } },
    }));
    let plan = resolve(
        &p,
        &ThemeSet::new(),
        &default_theme(),
        &HostEnvironment::new(),
    );
    assert!(plan.surfaces["panel"].workspaces.is_empty());
    let found: Vec<_> = plan
        .diagnostics
        .iter()
        .map(|d| (d.code, d.pointer.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (
                ResolveCode::WorkspaceSurfaceUnknown,
                "/workspaces/1/custom:dev.example.gone"
            ),
            (
                ResolveCode::WorkspaceOverrideInvalid,
                "/workspaces/1/panel/visible"
            ),
            (
                ResolveCode::WorkspaceOverrideInvalid,
                "/workspaces/1/panel/anchor"
            ),
        ]
    );
}
