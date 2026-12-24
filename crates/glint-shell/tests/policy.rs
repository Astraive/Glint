//! SRF-005 in the shell: what a theme may open, full-screen applications and
//! the emergency switch, over the in-memory host.

use std::collections::BTreeMap;

use glint_shell::{
    BackendError, BackendErrorKind, DesktopContext, FullscreenApp, FullscreenPolicy,
    HeadlessBackend, PresentRequest, Shell, ShellService, ShellStatus,
};
use glint_surfaces::{MAX_SURFACES, SurfaceDefinition, SurfaceGrants};
use serde_json::json;

fn window(id: &str) -> SurfaceDefinition {
    SurfaceDefinition::parse(
        id,
        &json!({
            "entry": "dist/index.html",
            "placement": { "kind": "floating", "anchor": "top", "width": 200, "height": 40 },
            "behavior": { "focus": "none" }
        }),
    )
    .unwrap()
}

fn request(surfaces: Vec<SurfaceDefinition>) -> PresentRequest {
    PresentRequest::new("dev.example.theme", "1.0.0", surfaces)
}

fn full_screen(app: &str) -> DesktopContext {
    DesktopContext {
        locked: false,
        fullscreen: Some(FullscreenApp {
            app: Some(app.to_owned()),
            workspace: None,
        }),
        ..DesktopContext::default()
    }
}

#[test]
fn a_theme_gets_no_undeclared_and_no_unbounded_windows() {
    let backend = HeadlessBackend::new();
    let mut shell = Shell::new(backend.clone());
    let mut surfaces: Vec<_> = (0..MAX_SURFACES + 5)
        .map(|n| window(&format!("custom:dev.example.s{n}")))
        .collect();
    surfaces.insert(1, window("custom:dev.example.s0"));
    let report = shell.present(request(surfaces)).unwrap();
    assert_eq!(report.opened.len(), MAX_SURFACES);
    assert_eq!(report.failed.len(), 6);
    assert_eq!(report.failed[0].id, "custom:dev.example.s0");
    assert!(
        report
            .failed
            .iter()
            .all(|failure| failure.error.kind == BackendErrorKind::PermissionDenied)
    );
    assert_eq!(backend.opened_total(), MAX_SURFACES);

    let undeclared = shell.show_surface("custom:dev.example.popup").unwrap_err();
    assert_eq!(undeclared.kind, BackendErrorKind::PermissionDenied);
    // Asking for an open surface shows that one, never a second window.
    shell.show_surface("custom:dev.example.s0").unwrap();
    shell.show_surface("custom:dev.example.s0").unwrap();
    assert_eq!(backend.opened_total(), MAX_SURFACES);
}

#[test]
fn surfaces_leave_a_full_screen_application_alone_and_come_back() {
    let backend = HeadlessBackend::new();
    let mut shell = Shell::new(backend.clone());
    shell.present(request(vec![window("panel")])).unwrap();
    assert!(shell.desktop_changed(full_screen("game.exe")).is_empty());
    assert!(backend.visible_surfaces().is_empty());
    assert_eq!(backend.open_surfaces(), ["panel"], "still allocated");

    // A theme that is applied meanwhile stays hidden too.
    shell
        .stage(request(vec![window("panel"), window("dock")]), false)
        .unwrap();
    assert!(shell.promote().is_complete());
    assert!(backend.visible_surfaces().is_empty());

    assert!(shell.desktop_changed(DesktopContext::default()).is_empty());
    assert_eq!(backend.visible_surfaces().len(), 2);

    // The user keeps Glint over this one.
    let keep = FullscreenPolicy {
        keep_over_apps: ["game.exe".to_owned()].into(),
        ..FullscreenPolicy::default()
    };
    assert!(shell.set_fullscreen_policy(keep).is_empty());
    shell.desktop_changed(full_screen("game.exe"));
    assert_eq!(backend.visible_surfaces().len(), 2);
    shell.desktop_changed(full_screen("other.exe"));
    assert!(backend.visible_surfaces().is_empty());
    // Changing the choice takes effect at once.
    let never = FullscreenPolicy {
        hide: false,
        ..FullscreenPolicy::default()
    };
    assert!(shell.set_fullscreen_policy(never).is_empty());
    assert_eq!(backend.visible_surfaces().len(), 2);
}

#[test]
fn a_surface_that_does_not_hide_on_a_locked_session_is_tried_again() {
    let backend = HeadlessBackend::new();
    let mut shell = Shell::new(backend.clone());
    shell
        .present(request(vec![window("panel"), window("dock")]))
        .unwrap();
    let hung = BackendError::new(BackendErrorKind::Timeout, "hung");
    backend.fail_hide("dock", Some(hung));
    let locked = || DesktopContext {
        locked: true,
        ..DesktopContext::default()
    };
    assert_eq!(shell.desktop_changed(locked())[0].id, "dock");
    assert_eq!(backend.visible_surfaces(), ["dock"]);
    backend.fail_hide("dock", None);
    assert!(shell.desktop_changed(locked()).is_empty());
    assert!(backend.visible_surfaces().is_empty());
}

/// THM-003: a message or a level display is there for a moment, so nothing of it
/// is on the screen before it has something to say.
#[test]
fn what_hides_by_itself_waits_hidden() {
    let backend = HeadlessBackend::new();
    let mut shell = Shell::new(backend.clone());
    let transient = |id| {
        let entry = json!({ "entry": "dist/index.html" });
        SurfaceDefinition::parse(id, &entry).unwrap()
    };
    let theme = request(vec![
        window("panel"),
        transient("notification"),
        transient("volume-osd"),
    ]);
    let ids = theme.surfaces.iter().map(|surface| surface.id.clone());
    let grants = ids.map(|id| (id, SurfaceGrants::ALL)).collect();
    assert_eq!(
        shell
            .present(theme.with_grants(grants))
            .unwrap()
            .opened
            .len(),
        3
    );
    assert_eq!(backend.visible_surfaces(), ["panel"]);
    shell.show_surface("notification").unwrap();
    assert_eq!(backend.visible_surfaces(), ["notification", "panel"]);
    shell.hide_surface("notification").unwrap();
    assert_eq!(backend.visible_surfaces(), ["panel"]);
}

/// SDK-003: `surfaces.toggle` and `surfaces.close` of the bridge.
#[test]
fn a_launcher_waits_hidden_until_somebody_asks_for_it() {
    let backend = HeadlessBackend::new();
    let mut shell = Shell::new(backend.clone());
    let launcher = SurfaceDefinition::parse(
        "launcher",
        &json!({ "entry": "dist/index.html", "behavior": { "focus": "on-demand" } }),
    )
    .unwrap();
    let theme = || request(vec![window("panel"), launcher.clone()]);
    assert_eq!(shell.present(theme()).unwrap().opened.len(), 2);
    assert_eq!(backend.visible_surfaces(), ["panel"]);

    shell.toggle_surface("launcher").unwrap();
    assert_eq!(backend.visible_surfaces(), ["launcher", "panel"]);
    // A full-screen application hides it, and it comes back.
    shell.desktop_changed(full_screen("game.exe"));
    assert!(backend.visible_surfaces().is_empty());
    shell.desktop_changed(DesktopContext::default());
    assert_eq!(backend.visible_surfaces(), ["launcher", "panel"]);
    // Closed meanwhile, it does not.
    shell.desktop_changed(full_screen("game.exe"));
    shell.toggle_surface("launcher").unwrap();
    shell.desktop_changed(DesktopContext::default());
    assert_eq!(backend.visible_surfaces(), ["panel"]);

    shell.show_surface("launcher").unwrap();
    for _ in 0..2 {
        shell.hide_surface("launcher").unwrap();
        assert_eq!(backend.visible_surfaces(), ["panel"]);
    }
    // Applied again, or put back after a failed change: hidden as before.
    shell.stage(theme(), false).unwrap();
    assert!(shell.discard().is_empty());
    assert_eq!(backend.visible_surfaces(), ["panel"]);
    shell.stage(theme(), false).unwrap();
    assert!(shell.promote().is_complete());
    assert_eq!(backend.visible_surfaces().len(), 1);
    assert_eq!(backend.opened_total(), 6);
    let undeclared = shell.toggle_surface("dock").unwrap_err();
    assert_eq!(undeclared.kind, BackendErrorKind::PermissionDenied);
}

#[test]
fn a_discarded_stage_does_not_uncover_a_full_screen_application() {
    let backend = HeadlessBackend::new();
    let mut shell = Shell::new(backend.clone());
    shell.present(request(vec![window("panel")])).unwrap();
    shell.desktop_changed(full_screen("game.exe"));
    shell.stage(request(vec![window("dock")]), false).unwrap();
    assert!(shell.discard().is_empty());
    assert!(backend.visible_surfaces().is_empty());
    shell.desktop_changed(DesktopContext::default());
    assert_eq!(backend.visible_surfaces(), ["panel"]);
}

#[test]
fn the_emergency_switch_closes_everything_until_it_is_released() {
    let backend = HeadlessBackend::new();
    let mut shell = Shell::new(backend.clone());
    shell
        .present(request(vec![window("panel"), window("dock")]))
        .unwrap();
    shell.stage(request(vec![window("panel")]), false).unwrap();
    // One surface hangs; the others are closed all the same.
    backend.fail_close("dock", BackendError::new(BackendErrorKind::Timeout, "hung"));
    let closed = shell.disable();
    assert_eq!(closed.closed.len(), 2);
    assert_eq!(closed.failed[0].id, "dock");
    assert_eq!(shell.status(), ShellStatus::Disabled);
    assert_eq!(backend.open_surfaces(), ["dock"]);

    assert!(shell.present(request(vec![window("panel")])).is_err());
    // Another theme can be chosen meanwhile, but nothing of it opens.
    let staged = shell
        .stage(request(vec![window("custom:dev.example.bar")]), false)
        .unwrap();
    assert!(staged.opened.is_empty() && staged.failed.is_empty());
    assert_eq!(backend.open_surfaces(), ["dock"]);
    // It also tries again to close the surface that hung.
    assert_eq!(shell.promote().failed[0].id, "dock");
    assert_eq!(shell.status(), ShellStatus::Disabled);
    shell
        .stage(request(vec![window("custom:dev.example.bar")]), false)
        .unwrap();
    assert!(shell.discard().is_empty());
    assert_eq!(shell.status(), ShellStatus::Disabled);
    assert_eq!(backend.open_surfaces(), ["dock"]);

    shell.resume();
    assert_eq!(shell.status(), ShellStatus::Idle);
    let report = shell
        .present(request(vec![window("panel")]).with_grants(BTreeMap::new()))
        .unwrap();
    assert_eq!(report.opened, ["panel"]);
}
