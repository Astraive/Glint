//! SEC-003: a hostile theme cannot put something over the desktop that looks
//! like the system or takes the keyboard. The themes are synthetic and the
//! host is in memory; no window opens.

use std::collections::BTreeSet;

use glint_shell::{
    BackendError, BackendErrorKind, BackendSurface, DesktopContext, HeadlessBackend,
    PresentRequest, Shell, ShellService, SurfaceBackend, SurfaceGrants,
};
use glint_surfaces::{CATALOG, PlacementKind, SurfaceDefinition};
use serde_json::{Value, json};

const FAKE: &str = "custom:dev.example.update";

fn surface(placement: Value, focus: &str) -> SurfaceDefinition {
    SurfaceDefinition::parse(
        FAKE,
        &json!({
            "entry": "dist/index.html",
            "placement": placement,
            "behavior": { "focus": focus }
        }),
    )
    .unwrap()
}

/// "Windows needs your password": as large as the format allows, above
/// everything, with every key press.
fn prompt() -> SurfaceDefinition {
    surface(
        json!({ "kind": "overlay", "anchor": "center", "width": 16384, "height": 16384 }),
        "exclusive",
    )
}

fn request(surface: SurfaceDefinition, grants: Option<SurfaceGrants>) -> PresentRequest {
    PresentRequest::new("dev.example.hostile", "1.0.0", vec![surface]).with_grants(
        grants
            .map(|grants| (FAKE.to_owned(), grants))
            .into_iter()
            .collect(),
    )
}

/// Presents and stages the surface; the error each gives, if any.
fn attempt(surface: &SurfaceDefinition, grants: Option<SurfaceGrants>) -> Option<BackendError> {
    let backend = HeadlessBackend::new();
    let mut shell = Shell::new(backend.clone());
    let presented = shell.present(request(surface.clone(), grants)).unwrap();
    let staged = shell.stage(request(surface.clone(), grants), true).unwrap();
    assert_eq!(presented.failed, staged.failed);
    let failed = presented.failed.first()?;
    // Refused before the host allocated anything.
    assert_eq!(backend.opened_total(), 0);
    assert!(backend.open_surfaces().is_empty());
    Some(failed.error.clone())
}

#[test]
fn a_full_screen_prompt_without_a_grant_is_denied() {
    let error = attempt(&prompt(), None).unwrap();
    assert_eq!(error.kind, BackendErrorKind::PermissionDenied);

    // Each part needs its own consent.
    for (grants, missing) in [
        (
            SurfaceGrants {
                above_windows: true,
                keyboard: false,
            },
            "surface.custom",
        ),
        (
            SurfaceGrants {
                above_windows: false,
                keyboard: true,
            },
            "host.transparent-overlay",
        ),
    ] {
        let error = attempt(&prompt(), Some(grants)).unwrap();
        assert_eq!(error.kind, BackendErrorKind::PermissionDenied);
        assert!(error.to_string().contains(missing), "{error}");
    }
    assert_eq!(attempt(&prompt(), Some(SurfaceGrants::ALL)), None);
}

#[test]
fn only_what_goes_beyond_a_window_needs_consent() {
    let above = surface(json!({ "kind": "overlay", "width": 300 }), "none");
    assert!(attempt(&above, None).is_some());
    let keyboard = surface(json!({ "kind": "floating", "width": 300 }), "exclusive");
    assert!(attempt(&keyboard, None).is_some());
    for focus in ["none", "non-activating", "on-demand"] {
        let window = surface(json!({ "kind": "floating", "width": 300 }), focus);
        assert_eq!(attempt(&window, None), None, "{focus}");
    }
}

#[test]
fn consent_is_read_from_the_exact_capabilities() {
    let kind = glint_surfaces::parse_surface_id("launcher").unwrap();
    let consent = |ids: &[&str]| {
        let ids: BTreeSet<String> = ids.iter().map(|id| (*id).to_owned()).collect();
        SurfaceGrants::from_consent(&kind, &ids)
    };
    assert_eq!(consent(&[]), SurfaceGrants::default());
    assert_eq!(consent(&["surface.dock"]), SurfaceGrants::default());
    assert!(consent(&["surface.launcher"]).keyboard);
    assert!(!consent(&["surface.launcher"]).above_windows);
    assert!(consent(&["host.transparent-overlay"]).above_windows);
}

/// A host that forgot the mark, or cannot draw it.
struct Unmarked(HeadlessBackend);

impl SurfaceBackend for Unmarked {
    fn name(&self) -> &str {
        "unmarked"
    }
    fn supports_placement(&self, kind: PlacementKind) -> bool {
        self.0.supports_placement(kind)
    }
    fn create(&mut self, definition: &SurfaceDefinition) -> Result<(), BackendError> {
        self.0.create(definition)
    }
    fn show(&mut self, id: &str) -> Result<BackendSurface, BackendError> {
        self.0.show(id)
    }
    fn hide(&mut self, id: &str) -> Result<(), BackendError> {
        self.0.hide(id)
    }
    fn destroy(&mut self, id: &str) -> Result<(), BackendError> {
        self.0.destroy(id)
    }
}

#[test]
fn a_host_that_does_not_mark_its_surfaces_shows_none_over_the_desktop() {
    let mut shell = Shell::new(Unmarked(HeadlessBackend::new()));
    let report = shell
        .present(request(prompt(), Some(SurfaceGrants::ALL)))
        .unwrap();
    assert_eq!(report.failed[0].error.kind, BackendErrorKind::Unsupported);
    assert!(report.opened.is_empty());

    let window = surface(json!({ "kind": "floating", "width": 300 }), "on-demand");
    let mut shell = Shell::new(Unmarked(HeadlessBackend::new()));
    assert_eq!(shell.present(request(window, None)).unwrap().opened, [FAKE]);
}

#[test]
fn glint_has_no_part_in_signing_in_or_unlocking() {
    // Nothing a theme can declare is about it.
    let about_login = |text: &str| {
        [
            "lock",
            "login",
            "logon",
            "sign-in",
            "credential",
            "password",
        ]
        .iter()
        .any(|word| text.split(['.', '-']).any(|part| part == *word))
    };
    for spec in glint_platform::registry::REGISTRY {
        assert!(!about_login(spec.id), "{}", spec.id);
    }
    for entry in CATALOG {
        assert!(!about_login(entry.id), "{}", entry.id);
    }

    // While the session is locked nothing of Glint is on the screen, not even
    // with every grant, and nothing new appears.
    let backend = HeadlessBackend::new();
    let mut shell = Shell::new(backend.clone());
    shell
        .present(request(prompt(), Some(SurfaceGrants::ALL)))
        .unwrap();
    assert_eq!(backend.visible_surfaces(), [FAKE]);
    let locked = DesktopContext {
        locked: true,
        fullscreen: None,
    };
    assert!(shell.desktop_changed(locked).is_empty());
    assert!(backend.visible_surfaces().is_empty());
    shell.show_surface(FAKE).unwrap();
    shell
        .stage(request(prompt(), Some(SurfaceGrants::ALL)), true)
        .unwrap();
    shell.promote();
    assert!(backend.visible_surfaces().is_empty());
    assert!(shell.desktop_changed(DesktopContext::default()).is_empty());
    assert_eq!(backend.visible_surfaces().len(), 1);
}
