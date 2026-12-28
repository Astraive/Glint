//! QA-006: what is left of the desktop when a theme lacks a surface, breaks or
//! keeps crashing, and that looking at a theme changes nothing:
//! `cargo test -p glint-tests --test theme_fallback`.
//!
//! One session of the real core with the real default theme. The windows are in
//! memory and a dead renderer is reported as a host does it. Real renderers die and
//! hang in `apps/cli/tests/browser/preview.mjs` and `apps/desktop/e2e/window.mjs`.

use std::time::{Duration, Instant};

use glint_core::{
    Daemon, HeadlessBackend, Runtime, Shell, ShutdownReason, ThemeOperation, ThemeOutcome,
};
use glint_preview::{CapabilityFixture, PlatformProfile, ThemeRuntime};
use glint_tests::{FakeHost, Sandbox, installable_theme};

type Core = Runtime<Daemon, Shell<HeadlessBackend>>;

const THEME: &str = "dev.example.installable";
const DEFAULT: &str = "official.default";

/// The page that each surface of the running theme comes from.
fn page(core: &Core, surface: &str) -> String {
    let theme = &core.ready_report().unwrap().theme;
    let found = theme.surfaces.iter().find(|it| it.id == surface);
    found
        .unwrap_or_else(|| panic!("no {surface}"))
        .entrypoint
        .as_str()
        .to_owned()
}

/// Surface IDs of the windows: a second `panel` is `panel#2` there.
fn shown(host: &FakeHost) -> Vec<String> {
    let mut ids: Vec<String> = host
        .surfaces
        .visible_surfaces()
        .iter()
        .map(|key| key.split('#').next().unwrap().to_owned())
        .collect();
    ids.sort();
    ids
}

#[test]
fn the_desktop_stays_usable_whatever_happens_to_a_theme() {
    let sandbox = Sandbox::new();
    let host = FakeHost::supporting(&["surface.panel", "surface.notification", "surface.dock"]);
    let mut core = host.core(&sandbox);
    core.start().unwrap();
    let imported = core
        .perform(ThemeOperation::Import {
            path: installable_theme(),
            reviewed: None,
            origin: None,
        })
        .unwrap();
    let ThemeOutcome::Imported { imported, .. } = imported.outcome else {
        panic!("an import answers with `Imported`");
    };
    let use_it = || ThemeOperation::Use {
        theme: THEME.to_owned(),
    };
    core.perform(use_it()).unwrap();

    // The theme has a panel and nothing else: messages and the dock are the default.
    let default_page = |id: &str| format!("dist/{id}/index.html");
    assert_ne!(page(&core, "panel"), default_page("panel"));
    for id in ["notification", "dock"] {
        assert_eq!(page(&core, id), default_page(id));
    }
    let usual = shown(&host);
    println!("shown with {THEME}: {usual:?}");
    assert!(usual.contains(&"panel".to_owned()) && usual.contains(&"dock".to_owned()));

    // Its panel breaks. The rest stays, and the panel comes back after a pause.
    let mut now = Instant::now();
    let without: Vec<String> = usual.iter().filter(|id| *id != "panel").cloned().collect();
    for crash in 1..=4 {
        core.renderer_crashed("panel", now);
        assert_eq!(shown(&host), without, "crash {crash}");
        now += Duration::from_secs(30);
        core.restart_due(now);
        assert_eq!(shown(&host), usual, "after crash {crash}");
        assert_eq!(core.ready_report().unwrap().theme.theme_id, THEME);
    }

    // The next one is safe mode: the default panel takes the place of the broken one.
    core.renderer_crashed("panel", now);
    let theme = &core.ready_report().unwrap().theme;
    assert_eq!(theme.theme_id, DEFAULT);
    assert_eq!(page(&core, "panel"), default_page("panel"));
    assert_eq!(shown(&host), usual, "nothing is missing");

    // Somebody looks at the broken theme. The desktop does not notice, whatever is
    // pressed there: no window opens or closes, and the choice stays.
    let opened = host.surfaces.opened_total();
    let discoveries = host.adapter.discover_calls();
    let preview = ThemeRuntime::new(sandbox.paths())
        .preview(
            &[(&imported.package.digest, "local")],
            None,
            CapabilityFixture::default(),
        )
        .unwrap();
    let state = preview.state();
    assert_eq!(state["desktops"][0]["frames"][0]["surface"], "panel");
    assert_eq!(state["desktops"][0]["frames"][0]["shown"], true);
    preview.toggle("panel".to_owned());
    preview.set_platform(PlatformProfile::find("macos").unwrap());
    assert_eq!(preview.state()["platform"], "macos");
    drop(preview);
    assert_eq!(host.surfaces.opened_total(), opened);
    assert_eq!(host.adapter.discover_calls(), discoveries);
    assert_eq!(shown(&host), usual);
    assert_eq!(core.ready_report().unwrap().theme.theme_id, DEFAULT);

    // It is still a desktop that does what it is told.
    core.perform(use_it()).unwrap();
    assert_eq!(core.ready_report().unwrap().theme.theme_id, THEME);
    assert_eq!(shown(&host), usual);
    assert!(core.shutdown(ShutdownReason::Requested).unwrap().is_clean());
    assert!(host.surfaces.open_surfaces().is_empty());
    sandbox.assert_contained();
}
