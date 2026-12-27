//! What Glint offers on GNOME (LNX-009): ordinary windows, and no word about
//! GNOME's own top bar. The session is a fixture; nobody has seen it on GNOME.

use glint_linux::host::{HostMode, HostPlan, PlacementMode};
use glint_linux::{
    LinuxAdapter, SessionAdapter, SessionDiscovery, SessionEnvironment, WaylandGlobal,
    WaylandRegistry,
};
use glint_platform::{Availability, CapabilityAdapter};
use glint_surfaces::PlacementKind;

/// What Mutter offers, without the extensions that do not matter here.
fn gnome() -> SessionDiscovery {
    let globals = ["wl_compositor", "xdg_wm_base", "gtk_shell1"].map(|interface| WaylandGlobal {
        interface,
        version: 6,
    });
    LinuxAdapter::discover_session(
        &SessionEnvironment {
            xdg_session_type: Some("wayland"),
            xdg_current_desktop: Some("GNOME"),
            ..Default::default()
        },
        WaylandRegistry::Globals(&globals),
    )
}

#[test]
fn a_panel_becomes_an_overlay_window_and_the_report_says_why() {
    let plan = HostPlan::of(&gnome()).unwrap();
    assert_eq!(plan.mode(), HostMode::Window);
    for kind in [
        PlacementKind::Edge,
        PlacementKind::Floating,
        PlacementKind::Overlay,
        PlacementKind::Popup,
    ] {
        assert_eq!(plan.placement(kind), PlacementMode::Overlay, "{kind}");
    }
    assert_eq!(
        plan.limit().unwrap().message(),
        "GNOME lets only its own extensions add panels, so Glint shows its surfaces in \
         ordinary windows"
    );
}

#[test]
fn glint_offers_its_own_windows_and_nothing_of_the_shell() {
    let plan = HostPlan::of(&gnome()).unwrap();
    let offered = SessionAdapter::new(gnome())
        .with_host(plan)
        .discover()
        .unwrap();
    let usable: Vec<&str> = offered
        .iter()
        .filter(|capability| capability.availability.is_usable())
        .map(|capability| capability.id.as_str())
        .collect();
    assert!(usable.contains(&"surface.panel"), "{usable:?}");
    assert!(
        usable.iter().all(|id| id.starts_with("surface.")),
        "no window mechanism of the shell: {usable:?}"
    );
    // Nothing keeps a window below the others there.
    assert!(!usable.contains(&"surface.desktop"), "{usable:?}");
    for capability in &offered {
        if let Availability::Unavailable { reason } = &capability.availability {
            assert!(!reason.detail().trim().is_empty(), "{capability:?}");
        }
    }
}
