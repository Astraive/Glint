//! How a Linux session shows surfaces, and what it reports about that
//! (LNX-003, LNX-009). The sessions are fixtures; `host-smoke.sh` runs the real
//! host in virtual sessions.

use glint_linux::host::{HostMode, HostPlan, PlacementMode};
use glint_linux::{
    LinuxAdapter, SessionAdapter, SessionDiscovery, SessionEnvironment, WaylandGlobal,
    WaylandRegistry,
};
use glint_platform::{
    Availability, CapabilityAdapter, CapabilityError, CapabilityErrorCode, UnavailableKind,
};
use glint_surfaces::PlacementKind;

fn wayland(desktop: &str, registry: WaylandRegistry<'_>) -> SessionDiscovery {
    LinuxAdapter::discover_session(
        &SessionEnvironment {
            xdg_session_type: Some("wayland"),
            xdg_current_desktop: Some(desktop),
            ..Default::default()
        },
        registry,
    )
}

fn session_with(desktop: &str, interfaces: &[&str]) -> SessionDiscovery {
    let globals: Vec<WaylandGlobal<'_>> = interfaces
        .iter()
        .map(|interface| WaylandGlobal {
            interface,
            version: 4,
        })
        .collect();
    wayland(desktop, WaylandRegistry::Globals(&globals))
}

fn state(session: SessionDiscovery, plan: HostPlan, id: &str) -> Availability {
    SessionAdapter::new(session)
        .with_host(plan)
        .discover()
        .unwrap()
        .into_iter()
        .find(|capability| capability.id.as_str() == id)
        .unwrap_or_else(|| panic!("{id} is not reported"))
        .availability
}

/// The text of an `unsupported-session` state.
fn unsupported(state: &Availability) -> &str {
    match state {
        Availability::Unavailable { reason }
            if reason.kind() == UnavailableKind::UnsupportedSession =>
        {
            reason.detail()
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_compositor_with_the_protocol_gets_layer_surfaces() {
    let session = session_with("sway", &["wl_compositor", "zwlr_layer_shell_v1"]);
    let plan = HostPlan::of(&session).unwrap();
    assert_eq!(plan.mode(), HostMode::LayerShell);
    assert_eq!(plan.limit(), None);
    assert!(plan.reserves_work_area());
    assert_eq!(plan.placement(PlacementKind::Edge), PlacementMode::Native);
    // Usable, and not called supported before somebody saw it (SPK-004).
    for id in ["host.layer-shell", "host.desktop-layer", "surface.panel"] {
        assert_eq!(
            state(session.clone(), plan.clone(), id),
            Availability::Experimental,
            "{id}"
        );
    }
}

#[test]
fn without_the_protocol_ordinary_windows_say_why() {
    for (desktop, who) in [("ubuntu:GNOME", "GNOME"), ("weston", "This desktop")] {
        let session = session_with(desktop, &["wl_compositor", "xdg_wm_base"]);
        let plan = HostPlan::of(&session).unwrap();
        assert_eq!(plan.mode(), HostMode::Window, "{desktop}");
        let limit = plan.limit().unwrap();
        assert_eq!(limit.code(), CapabilityErrorCode::UnsupportedSession);
        assert!(limit.message().starts_with(who), "{limit}");
        assert!(limit.message().ends_with("in ordinary windows"), "{limit}");
        assert!(!plan.reserves_work_area());
        let protocol = state(session, plan, "host.layer-shell");
        assert!(unsupported(&protocol).contains("ordinary windows"));
    }
}

#[test]
fn a_session_without_an_answer_or_a_display_gets_no_host() {
    let slow = CapabilityError::new(CapabilityErrorCode::Timeout, None, "too slow");
    let hung = wayland("sway", WaylandRegistry::Failed(&slow));
    assert_eq!(HostPlan::of(&hung).unwrap_err(), slow);
    let console = LinuxAdapter::discover_session(
        &SessionEnvironment {
            xdg_session_type: Some("tty"),
            ..Default::default()
        },
        WaylandRegistry::NotObserved,
    );
    assert_eq!(
        HostPlan::of(&console).unwrap_err().code(),
        CapabilityErrorCode::UnsupportedSession
    );
}

#[test]
fn without_a_host_no_surface_is_offered() {
    let session = session_with("sway", &["zwlr_layer_shell_v1"]);
    let offered = SessionAdapter::new(session).discover().unwrap();
    assert!(
        offered
            .iter()
            .all(|capability| !capability.id.as_str().starts_with("surface.")
                && !capability.availability.is_usable()),
        "{offered:?}"
    );
}
