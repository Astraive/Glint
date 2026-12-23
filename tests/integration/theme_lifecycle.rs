//! Install, activate and restart a theme.

use glint_core::{ShutdownReason, ThemeOperation, ThemeOutcome};
use glint_platform::CapabilityId;
use glint_tests::{FakeClock, FakeHost, Sandbox, installable_theme};

const START: i64 = 1_700_000_000;

fn activated_at(core: &glint_core::Daemon) -> i64 {
    let storage = core.installer().expect("state is open").storage();
    storage
        .connection()
        .query_row("SELECT activated_at FROM active_profile", [], |row| {
            row.get(0)
        })
        .unwrap()
}

#[test]
fn an_activated_theme_is_recorded_at_the_right_time_and_survives_a_restart() {
    let sandbox = Sandbox::new();
    let clock = FakeClock::at(START);
    let host = FakeHost::supporting(&["surface.panel"]);

    let mut core = host.core(&sandbox);
    assert!(core.start().unwrap().theme.is_fallback());
    assert_eq!(host.surfaces.open_surfaces(), ["panel"]);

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
    assert_eq!(imported.package.installed_at, START);

    clock.advance(60);
    let used = core
        .perform(ThemeOperation::Use {
            theme: "dev.example.installable".to_owned(),
        })
        .unwrap();
    assert_eq!(used.theme.unwrap().theme_id, "dev.example.installable");
    assert_eq!(activated_at(core.daemon()), START + 60);

    core.shutdown(ShutdownReason::Requested).unwrap();
    assert!(host.surfaces.open_surfaces().is_empty());

    // A day later the panel permission is gone: the theme is still the
    // selected one, its optional panel is left out and nothing re-activates.
    clock.advance(24 * 60 * 60);
    host.adapter
        .revoke_permission(&CapabilityId::parse("surface.panel").unwrap())
        .unwrap();
    let mut core = host.core(&sandbox);
    let theme = &core.start().unwrap().theme;
    assert_eq!(theme.theme_id, "dev.example.installable");
    assert!(theme.surfaces.is_empty());
    assert_eq!(activated_at(core.daemon()), START + 60);
    assert!(host.surfaces.open_surfaces().is_empty());
    core.shutdown(ShutdownReason::Requested).unwrap();

    sandbox.assert_contained();
}
