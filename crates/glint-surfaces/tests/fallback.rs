//! Repository-owned synthetic surfaces; no theme code or native windows are used.

use glint_surfaces::{
    BackendError, BackendErrorKind, HeadlessBackend, PlacementKind, RecoveryOutcome,
    SurfaceBackend, SurfaceDefinition, SurfaceSelection, SurfaceSource, recover_surface,
    select_surface,
};
use serde_json::json;

fn surface(id: &str, entry: &str) -> SurfaceDefinition {
    SurfaceDefinition::parse(id, &json!({"entry": entry})).unwrap()
}

fn compatible(_: SurfaceSource, _: &SurfaceDefinition) -> Result<(), BackendError> {
    Ok(())
}

fn selected(selection: SurfaceSelection<'_>) -> (SurfaceSource, &str) {
    let SurfaceSelection::Selected { source, definition } = selection else {
        panic!("expected a surface, not an omission");
    };
    (source, definition.entrypoint.as_str())
}

#[test]
fn launcher_only_theme_retains_default_panel_controls_and_notifications() {
    let theme = [surface("launcher", "theme/launcher.html")];
    let defaults = [
        surface("panel", "default/panel.html"),
        surface("control-center", "default/controls.html"),
        surface("notification", "default/notification.html"),
        surface("launcher", "default/launcher.html"),
    ];
    for (id, source, entry) in [
        ("panel", SurfaceSource::Default, "default/panel.html"),
        (
            "control-center",
            SurfaceSource::Default,
            "default/controls.html",
        ),
        (
            "notification",
            SurfaceSource::Default,
            "default/notification.html",
        ),
        ("launcher", SurfaceSource::Theme, "theme/launcher.html"),
    ] {
        assert_eq!(
            selected(select_surface(id, &theme, &defaults, false, compatible).unwrap()),
            (source, entry),
        );
    }
}

#[test]
fn incompatible_theme_uses_only_a_compatible_matching_default() {
    let theme = [SurfaceDefinition::parse(
        "panel",
        &json!({"entry": "theme/panel.html", "placement": {"kind": "floating"}}),
    )
    .unwrap()];
    let defaults = [
        surface("launcher", "default/launcher.html"),
        surface("panel", "default/panel.html"),
    ];
    let host = HeadlessBackend::with_placements([PlacementKind::Edge]);
    let selection = select_surface("panel", &theme, &defaults, false, |_, definition| {
        host.check_placement(definition.placement.kind)
    })
    .unwrap();
    assert_eq!(
        selected(selection),
        (SurfaceSource::Default, "default/panel.html")
    );
    assert!(
        host.open_surfaces().is_empty(),
        "selection must not mutate the host"
    );
}

#[test]
fn unusable_optional_surface_is_absent_but_required_keeps_typed_rejections() {
    let theme = [surface("panel", "theme/panel.html")];
    let defaults = [
        surface("launcher", "default/launcher.html"),
        surface("panel", "default/panel.html"),
    ];
    let deny = |_source: SurfaceSource, _definition: &SurfaceDefinition| {
        Err(BackendError::new(
            BackendErrorKind::PermissionDenied,
            "synthetic refusal",
        ))
    };
    assert_eq!(
        select_surface("panel", &theme, &defaults, true, deny).unwrap(),
        SurfaceSelection::Absent
    );
    let denied = select_surface("panel", &theme, &defaults, false, deny).unwrap_err();
    assert_eq!(denied.surface_id, "panel");
    assert_eq!(
        denied.theme_error.unwrap().kind,
        BackendErrorKind::PermissionDenied
    );
    assert_eq!(
        denied.default_error.unwrap().kind,
        BackendErrorKind::PermissionDenied
    );
    let missing = select_surface("calendar", &theme, &defaults, false, compatible).unwrap_err();
    assert!(missing.theme_error.is_none() && missing.default_error.is_none());
}

#[test]
fn compatibility_can_distinguish_identical_paths_from_different_packages() {
    let theme = [surface("panel", "index.html")];
    let defaults = [surface("panel", "index.html")];
    let selection = select_surface(
        "panel",
        &theme,
        &defaults,
        false,
        |source, _| match source {
            SurfaceSource::Theme => Err(BackendError::new(
                BackendErrorKind::Unavailable,
                "synthetic theme renderer incompatibility",
            )),
            SurfaceSource::Default => Ok(()),
        },
    )
    .unwrap();
    assert_eq!(selected(selection), (SurfaceSource::Default, "index.html"));
}

#[test]
fn crashed_theme_is_unmounted_before_default_is_created_and_shown() {
    let mut host = HeadlessBackend::with_placements([PlacementKind::Edge, PlacementKind::Floating]);
    let theme = surface("panel", "theme/panel.html");
    let defaults = [SurfaceDefinition::parse(
        "panel",
        &json!({"entry": "default/panel.html", "placement": {"kind": "floating"}}),
    )
    .unwrap()];
    host.create(&theme).unwrap();
    host.show("panel").unwrap();
    assert_eq!(host.reservations(), 1);

    let event = recover_surface(
        &mut host,
        "panel",
        SurfaceSource::Theme,
        &defaults,
        |source, _| {
            assert_eq!(source, SurfaceSource::Default);
            Ok(())
        },
    );
    assert_eq!(event.surface_id, "panel");
    let RecoveryOutcome::Recovered(surface) = event.outcome else {
        panic!("expected recovered default");
    };
    assert!(!surface.reserves_work_area);
    assert_eq!(host.open_surfaces(), ["panel"]);
    assert_eq!(host.reservations(), 0);
    assert_eq!(host.opened_total(), 2);
}

#[test]
fn crashed_default_is_unmounted_without_entering_an_immediate_retry_loop() {
    let mut host = HeadlessBackend::new();
    let defaults = [surface("panel", "default/panel.html")];
    host.create(&defaults[0]).unwrap();
    host.show("panel").unwrap();

    let event = recover_surface(
        &mut host,
        "panel",
        SurfaceSource::Default,
        &defaults,
        compatible,
    );
    assert_eq!(event.outcome, RecoveryOutcome::DefaultCrashed);
    assert!(host.open_surfaces().is_empty());
    assert_eq!(host.reservations(), 0);
    assert_eq!(host.opened_total(), 1);
}

#[test]
fn recovery_refuses_an_incompatible_default_and_leaves_the_crashed_surface_unmounted() {
    let mut host = HeadlessBackend::with_placements([PlacementKind::Edge]);
    let theme = surface("panel", "theme/panel.html");
    let defaults = [SurfaceDefinition::parse(
        "panel",
        &json!({"entry": "default/panel.html", "placement": {"kind": "floating"}}),
    )
    .unwrap()];
    host.create(&theme).unwrap();
    host.show("panel").unwrap();

    let event = recover_surface(
        &mut host,
        "panel",
        SurfaceSource::Theme,
        &defaults,
        compatible,
    );
    let RecoveryOutcome::NoCompatibleDefault(Some(error)) = event.outcome else {
        panic!("expected an unsupported default");
    };
    assert_eq!(error.kind, BackendErrorKind::Unsupported);
    assert!(host.open_surfaces().is_empty());
    assert_eq!(host.reservations(), 0);
    assert_eq!(host.opened_total(), 1);
}

#[test]
fn failed_unmount_prevents_remount_and_preserves_the_failure() {
    let mut host = HeadlessBackend::new();
    let theme = surface("panel", "theme/panel.html");
    let defaults = [surface("panel", "default/panel.html")];
    host.create(&theme).unwrap();
    host.show("panel").unwrap();
    host.fail_close(
        "panel",
        BackendError::new(BackendErrorKind::Timeout, "synthetic close timeout"),
    );

    let event = recover_surface(
        &mut host,
        "panel",
        SurfaceSource::Theme,
        &defaults,
        compatible,
    );
    let RecoveryOutcome::UnmountFailed(error) = event.outcome else {
        panic!("expected a close failure");
    };
    assert_eq!(error.kind, BackendErrorKind::Timeout);
    assert_eq!(host.open_surfaces(), ["panel"]);
    assert_eq!(host.reservations(), 1);
    assert_eq!(host.opened_total(), 1);
}

#[test]
fn failed_default_show_cleans_up_the_hidden_allocation() {
    let mut host = HeadlessBackend::new();
    let theme = surface("panel", "theme/panel.html");
    let defaults = [surface("panel", "default/panel.html")];
    host.create(&theme).unwrap();
    host.show("panel").unwrap();
    host.fail_show(
        "panel",
        BackendError::new(BackendErrorKind::Unavailable, "synthetic show failure"),
    );

    let event = recover_surface(
        &mut host,
        "panel",
        SurfaceSource::Theme,
        &defaults,
        compatible,
    );
    let RecoveryOutcome::RecoveryFailed {
        error,
        cleanup_error,
    } = event.outcome
    else {
        panic!("expected a remount failure");
    };
    assert_eq!(error.kind, BackendErrorKind::Unavailable);
    assert!(cleanup_error.is_none());
    assert!(host.open_surfaces().is_empty());
    assert_eq!(host.reservations(), 0);
}
