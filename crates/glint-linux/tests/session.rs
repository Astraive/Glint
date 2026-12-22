//! Original synthetic test data, authored for LNX-001 and covered by the
//! repository's MIT license. No host environment or desktop state is read.

use glint_linux::{
    Compositor, DesktopEnvironment, LayerShellAdvertisement, LinuxAdapter, SessionEnvironment,
    SessionKind, WaylandGlobal, WaylandRegistry,
};
use glint_platform::{CapabilityError, CapabilityErrorCode};

fn global(interface: &str, version: u32) -> WaylandGlobal<'_> {
    WaylandGlobal { interface, version }
}

#[test]
fn known_wayland_sessions_keep_compositor_and_desktop_separate() {
    for (current, session_desktop, compositor, desktop) in [
        (
            Some("Hyprland"),
            None,
            Compositor::Hyprland,
            DesktopEnvironment::Unknown,
        ),
        (
            Some("sWaY"),
            None,
            Compositor::Sway,
            DesktopEnvironment::Unknown,
        ),
        (
            None,
            Some("niri"),
            Compositor::Niri,
            DesktopEnvironment::Unknown,
        ),
        (
            Some("KDE"),
            None,
            Compositor::KWin,
            DesktopEnvironment::KdePlasma,
        ),
        (
            Some("vendor:GNOME"),
            None,
            Compositor::Mutter,
            DesktopEnvironment::Gnome,
        ),
        (
            Some("XFCE"),
            None,
            Compositor::Unknown,
            DesktopEnvironment::Other,
        ),
    ] {
        let report = LinuxAdapter::discover_session(
            &SessionEnvironment {
                xdg_session_type: Some("  WAYLAND "),
                xdg_current_desktop: current,
                xdg_session_desktop: session_desktop,
                ..Default::default()
            },
            WaylandRegistry::NotObserved,
        );
        assert_eq!(report.kind, SessionKind::Wayland, "{current:?}");
        assert_eq!(report.compositor, compositor, "{current:?}");
        assert_eq!(report.desktop, desktop, "{current:?}");
    }
}

#[test]
fn explicit_x11_wins_over_inherited_wayland_evidence() {
    let report = LinuxAdapter::discover_session(
        &SessionEnvironment {
            xdg_session_type: Some("x11"),
            xdg_current_desktop: Some("KDE"),
            display: Some(":41"),
            wayland_display: Some("wayland-fixture"),
            hyprland_instance_signature: Some("synthetic-1"),
            xdg_runtime_dir: Some("/synthetic/runtime"),
            ..Default::default()
        },
        WaylandRegistry::Globals(&[global("zwlr_layer_shell_v1", 4)]),
    );
    assert_eq!(report.kind, SessionKind::X11);
    assert_eq!(report.desktop, DesktopEnvironment::KdePlasma);
    assert_eq!(report.compositor, Compositor::Unknown);
    assert_eq!(report.layer_shell, LayerShellAdvertisement::NotWayland);
    assert_eq!(report.hyprland_command_socket_candidate, None);
}

#[test]
fn display_hints_do_not_override_an_explicit_unsupported_session() {
    let report = LinuxAdapter::discover_session(
        &SessionEnvironment {
            xdg_session_type: Some("tty"),
            display: Some(":41"),
            wayland_display: Some("wayland-fixture"),
            ..Default::default()
        },
        WaylandRegistry::Globals(&[]),
    );
    assert_eq!(report.kind, SessionKind::Unsupported);
    assert_eq!(report.layer_shell, LayerShellAdvertisement::NotWayland);
}

#[test]
fn display_fallback_does_not_guess_when_hints_are_absent_or_conflict() {
    for (wayland, x11, registry, expected) in [
        (
            None,
            None,
            WaylandRegistry::NotObserved,
            SessionKind::Unknown,
        ),
        (
            Some("  "),
            Some(":41"),
            WaylandRegistry::NotObserved,
            SessionKind::X11,
        ),
        (
            Some("wayland-fixture"),
            None,
            WaylandRegistry::NotObserved,
            SessionKind::Wayland,
        ),
        (
            Some("wayland-fixture"),
            Some(":41"),
            WaylandRegistry::NotObserved,
            SessionKind::Unknown,
        ),
        (
            Some("wayland-fixture"),
            Some(":41"),
            WaylandRegistry::Globals(&[]),
            SessionKind::Wayland,
        ),
    ] {
        let report = LinuxAdapter::discover_session(
            &SessionEnvironment {
                wayland_display: wayland,
                display: x11,
                ..Default::default()
            },
            registry,
        );
        assert_eq!(report.kind, expected, "{wayland:?} / {x11:?}");
    }
}

#[test]
fn compositor_hints_are_exact_and_conflicts_do_not_choose_a_winner() {
    for (desktop, signature, sway_socket, niri_socket, expected) in [
        (
            "unknown",
            Some("instance-fixture"),
            None,
            None,
            Compositor::Hyprland,
        ),
        (
            "unknown",
            None,
            Some("/synthetic/sway"),
            None,
            Compositor::Sway,
        ),
        (
            "unknown",
            None,
            None,
            Some("/synthetic/niri"),
            Compositor::Niri,
        ),
        (
            "Sway",
            None,
            Some("/synthetic/sway"),
            None,
            Compositor::Sway,
        ),
        ("Sway:Niri", None, None, None, Compositor::Unknown),
        (
            "KDE",
            Some("instance-fixture"),
            Some("/synthetic/sway"),
            None,
            Compositor::Unknown,
        ),
        ("swaylike", None, None, None, Compositor::Unknown),
    ] {
        let report = LinuxAdapter::discover_session(
            &SessionEnvironment {
                xdg_session_type: Some("wayland"),
                xdg_current_desktop: Some(desktop),
                hyprland_instance_signature: signature,
                sway_sock: sway_socket,
                niri_socket,
                ..Default::default()
            },
            WaylandRegistry::NotObserved,
        );
        assert_eq!(report.compositor, expected, "{desktop}");
        assert_eq!(report.hyprland_command_socket_candidate, None);
    }
}

#[test]
fn only_positive_versions_of_the_exact_layer_shell_global_are_advertised() {
    let environment = SessionEnvironment {
        xdg_session_type: Some("wayland"),
        xdg_current_desktop: Some("KDE"),
        ..Default::default()
    };
    let absent = [
        global("xdg_wm_base", 5),
        global("zwlr_layer_shell_v1_extra", 11),
        global("zwlr_layer_shell_v1", 0),
    ];
    let present = [
        global("zwlr_layer_shell_v1", 2),
        global("zwlr_layer_shell_v1", 4),
    ];
    for (registry, expected) in [
        (
            WaylandRegistry::NotObserved,
            LayerShellAdvertisement::Unknown,
        ),
        (
            WaylandRegistry::Globals(&[]),
            LayerShellAdvertisement::Missing,
        ),
        (
            WaylandRegistry::Globals(&absent),
            LayerShellAdvertisement::Missing,
        ),
        (
            WaylandRegistry::Globals(&present),
            LayerShellAdvertisement::Advertised { version: 4 },
        ),
    ] {
        assert_eq!(
            LinuxAdapter::discover_session(&environment, registry).layer_shell,
            expected
        );
    }
}

#[test]
fn typed_registry_failure_is_not_converted_to_missing_or_supported() {
    let environment = SessionEnvironment {
        xdg_session_type: Some("wayland"),
        ..Default::default()
    };
    for code in [
        CapabilityErrorCode::UnsupportedSession,
        CapabilityErrorCode::PermissionDenied,
        CapabilityErrorCode::TemporaryUnavailable,
        CapabilityErrorCode::Timeout,
        CapabilityErrorCode::AdapterFailure,
    ] {
        let error = CapabilityError::new(code, None, "synthetic probe outcome");
        let report = LinuxAdapter::discover_session(&environment, WaylandRegistry::Failed(&error));
        assert_eq!(
            report.layer_shell,
            LayerShellAdvertisement::ProbeFailed(error)
        );
    }

    let error = CapabilityError::new(
        CapabilityErrorCode::PermissionDenied,
        None,
        "synthetic denied registry observation",
    );
    let report = LinuxAdapter::discover_session(
        &SessionEnvironment::default(),
        WaylandRegistry::Failed(&error),
    );
    assert_eq!(report.kind, SessionKind::Unknown);
    assert_eq!(
        report.layer_shell,
        LayerShellAdvertisement::ProbeFailed(error)
    );
}

#[test]
fn hyprland_path_is_only_an_unverified_candidate_for_a_known_instance() {
    let environment = SessionEnvironment {
        xdg_session_type: Some("wayland"),
        xdg_current_desktop: Some("Hyprland"),
        xdg_runtime_dir: Some("/synthetic/runtime/"),
        hyprland_instance_signature: Some("synthetic_1-2026"),
        ..Default::default()
    };
    let report = LinuxAdapter::discover_session(&environment, WaylandRegistry::NotObserved);
    assert_eq!(
        report.hyprland_command_socket_candidate.as_deref(),
        Some("/synthetic/runtime/hypr/synthetic_1-2026/.socket.sock")
    );
    assert_eq!(report.layer_shell, LayerShellAdvertisement::Unknown);
}

#[test]
fn missing_or_non_normal_hyprland_path_inputs_never_fall_back() {
    let environment = SessionEnvironment {
        xdg_session_type: Some("wayland"),
        xdg_current_desktop: Some("Hyprland"),
        ..Default::default()
    };
    for (runtime, signature) in [
        (None, Some("valid-fixture")),
        (Some("/synthetic/runtime"), None),
        (Some("/synthetic/runtime"), Some("")),
        (Some("synthetic/runtime"), Some("valid-fixture")),
        (Some("/synthetic/../runtime"), Some("valid-fixture")),
        (Some("/"), Some("valid-fixture")),
        (Some("/synthetic/runtime"), Some("..")),
        (Some("/synthetic/runtime"), Some("non-component/fixture")),
        (Some("/synthetic/runtime"), Some("non-component\\fixture")),
        (Some("/synthetic/runtime"), Some("leading space")),
    ] {
        let report = LinuxAdapter::discover_session(
            &SessionEnvironment {
                xdg_runtime_dir: runtime,
                hyprland_instance_signature: signature,
                ..environment
            },
            WaylandRegistry::NotObserved,
        );
        assert_eq!(
            report.hyprland_command_socket_candidate, None,
            "{runtime:?} / {signature:?}"
        );
    }
}

#[test]
fn desktop_precedence_uses_the_first_list_with_a_normalized_token() {
    for (primary, compositor, desktop) in [
        (":", Compositor::Mutter, DesktopEnvironment::Gnome),
        (" : : ", Compositor::Mutter, DesktopEnvironment::Gnome),
        (
            "  : KDE : ",
            Compositor::KWin,
            DesktopEnvironment::KdePlasma,
        ),
        (
            "third-party",
            Compositor::Unknown,
            DesktopEnvironment::Other,
        ),
    ] {
        let report = LinuxAdapter::discover_session(
            &SessionEnvironment {
                xdg_session_type: Some("wayland"),
                xdg_current_desktop: Some(primary),
                xdg_session_desktop: Some("GNOME"),
                ..Default::default()
            },
            WaylandRegistry::NotObserved,
        );
        assert_eq!(
            (report.compositor, report.desktop),
            (compositor, desktop),
            "{primary:?}"
        );
    }
}

#[test]
fn protocol_specific_kwin_aliases_are_not_evidence_for_the_opposite_session() {
    for (protocol, alias, expected_kind, expected_compositor) in [
        ("x11", "kwin_wayland", SessionKind::X11, Compositor::Unknown),
        (
            "wayland",
            "kwin_x11",
            SessionKind::Wayland,
            Compositor::Unknown,
        ),
        ("x11", "kwin_x11", SessionKind::X11, Compositor::KWin),
        (
            "wayland",
            "KWIN_WAYLAND",
            SessionKind::Wayland,
            Compositor::KWin,
        ),
        (
            "wayland",
            "kwin_x11:mutter",
            SessionKind::Wayland,
            Compositor::Mutter,
        ),
        (
            "x11",
            "kwin_wayland:mutter",
            SessionKind::X11,
            Compositor::Mutter,
        ),
        (
            "wayland",
            "kwin_wayland:mutter",
            SessionKind::Wayland,
            Compositor::Unknown,
        ),
        (
            "x11",
            "kwin_x11:mutter",
            SessionKind::X11,
            Compositor::Unknown,
        ),
    ] {
        let report = LinuxAdapter::discover_session(
            &SessionEnvironment {
                xdg_session_type: Some(protocol),
                xdg_current_desktop: Some(alias),
                wayland_display: Some("wayland-fixture"),
                display: Some(":41"),
                ..Default::default()
            },
            WaylandRegistry::NotObserved,
        );
        assert_eq!(report.kind, expected_kind, "{protocol} / {alias}");
        assert_eq!(
            report.desktop,
            DesktopEnvironment::Unknown,
            "{protocol} / {alias}"
        );
        assert_eq!(
            report.compositor, expected_compositor,
            "{protocol} / {alias}"
        );
    }
}
