//! What the real default theme does when the user's theme lacks a surface or
//! breaks (THM-002, SRF-004): `cargo test -p glint-daemon --test theme_fallback`.
//!
//! The windows are in memory; no product host opens real ones yet. The pages
//! themselves are shown in a browser by `themes/default/test`.

mod support;

use glint_daemon::{
    BUNDLED_DEFAULT_MANIFEST, Daemon, DaemonService, ThemeOperation, ThemeSelection,
};
use glint_platform::Accessibility;
use glint_schema::parse_theme_manifest;
use glint_surfaces::{
    HeadlessBackend, RecoveryOutcome, SurfaceBackend, SurfaceLayer, SurfaceSource, recover_surface,
    surface_definitions,
};
use support::*;

/// A desktop that can show everything the default theme has.
const SHOWN: &[&str] = &[
    "surface.panel",
    "surface.launcher",
    "surface.control-center",
    "surface.notification",
    "surface.volume-osd",
    "surface.brightness-osd",
    "surface.calendar",
    "surface.dock",
    "surface.workspace-switcher",
    "surface.power-menu",
    "surface.custom",
];
const PANEL: (&str, &str) = ("panel", "dist/panel/index.html");
const CENTER: (&str, &str) = ("control-center", "dist/control-center/index.html");
const LAUNCHER: (&str, &str) = ("launcher", "dist/launcher/index.html");
const CLOCK: (&str, &str) = ("custom:official.default.clock", "dist/clock/index.html");

/// What the default theme has besides its panel, launcher, control center and
/// clock, in the order of their IDs around those.
const BRIGHTNESS: (&str, &str) = ("brightness-osd", "dist/brightness-osd/index.html");
const CALENDAR: (&str, &str) = ("calendar", "dist/calendar/index.html");
const DOCK: (&str, &str) = ("dock", "dist/dock/index.html");
const NOTIFICATION: (&str, &str) = ("notification", "dist/notification/index.html");
const POWER: (&str, &str) = ("power-menu", "dist/power-menu/index.html");
const VOLUME: (&str, &str) = ("volume-osd", "dist/volume-osd/index.html");
const WORKSPACES: (&str, &str) = ("workspace-switcher", "dist/workspace-switcher/index.html");
/// Everything the default theme has.
const ALL: [(&str, &str); 11] = [
    BRIGHTNESS,
    CALENDAR,
    CENTER,
    CLOCK,
    DOCK,
    LAUNCHER,
    NOTIFICATION,
    PANEL,
    POWER,
    VOLUME,
    WORKSPACES,
];

/// The surfaces of a theme that has only `own`, with the default ones around it.
/// The clock is a widget of the default theme and stays with it.
fn around(own: (&'static str, &'static str)) -> Vec<(&'static str, &'static str)> {
    ALL.into_iter()
        .filter(|surface| *surface != CLOCK)
        .map(|surface| if surface.0 == own.0 { own } else { surface })
        .collect()
}

/// Boots with a theme of the user's that has only `surfaces`, after `break_it`.
fn with_theme(surfaces: &[&str], break_it: impl Fn(&Home, &str)) -> ThemeSelection {
    let home = Home::new();
    let digest = home.install(MONO, "1.0.0", surfaces, &[]);
    let mut daemon = Daemon::new(host(SHOWN));
    boot(&mut daemon, &home.paths);
    daemon
        .theme_operation(ThemeOperation::Use { theme: MONO.into() })
        .unwrap();
    daemon.shutdown().unwrap();
    break_it(&home, &digest);
    let mut daemon = Daemon::new(host(SHOWN));
    let selection = boot(&mut daemon, &home.paths);
    daemon.shutdown().unwrap();
    selection
}

#[test]
fn without_a_theme_the_default_one_shows_everything_it_has() {
    let home = Home::new();
    let selection = boot(&mut Daemon::new(host(SHOWN)), &home.paths);
    assert_eq!(presented(&selection), ALL);
    assert!(selection.skipped.is_empty());
}

#[test]
fn a_theme_with_only_a_panel_keeps_the_default_launcher_and_control_center() {
    let selection = with_theme(&["panel"], |_, _| {});
    assert!(!selection.is_fallback());
    assert_eq!(
        presented(&selection),
        around(("panel", "dev.example.mono/panel.html"))
    );
}

/// SRF-004: the shipped default theme, not a fixture, fills in the panel, the
/// control center and the notifications.
#[test]
fn a_theme_with_only_a_launcher_keeps_the_default_panel_control_center_and_notifications() {
    let selection = with_theme(&["launcher"], |_, _| {});
    assert!(!selection.is_fallback());
    // Their launcher takes the keyboard, so it waits for the user's consent. That
    // does not bring the default one back: the theme has a launcher.
    assert_eq!(selection.skipped.len(), 1);
    assert_eq!(selection.skipped[0].id, "launcher");
    let mut shown = around(LAUNCHER);
    shown.retain(|surface| *surface != LAUNCHER);
    assert_eq!(presented(&selection), shown);
    for surface in [PANEL, CENTER, NOTIFICATION] {
        assert!(shown.contains(&surface), "{surface:?}");
    }
}

#[test]
fn a_damaged_theme_gives_way_to_the_default_surfaces() {
    let selection = with_theme(&["panel"], |home, digest| {
        tamper(&home.paths.store_dir().join(digest).join("source.glint"));
    });
    assert!(selection.is_fallback());
    assert_eq!(presented(&selection), ALL);
}

#[test]
fn a_users_panel_that_breaks_while_it_is_open_is_replaced_by_the_default_panel() {
    let surfaces =
        |manifest: &str| surface_definitions(&parse_theme_manifest(manifest).unwrap()).unwrap();
    let defaults = surfaces(BUNDLED_DEFAULT_MANIFEST);
    let theirs = surfaces(&BUNDLED_DEFAULT_MANIFEST.replace("dist/", "theirs/"));
    let theirs = theirs.iter().find(|surface| surface.id == "panel").unwrap();
    assert_eq!(theirs.entrypoint.as_str(), "theirs/panel/index.html");
    let mut windows = HeadlessBackend::new();
    windows
        .create(theirs, SurfaceLayer::WithWindows, None)
        .unwrap();
    windows.show("panel").unwrap();

    let event = recover_surface(
        &mut windows,
        "panel",
        SurfaceSource::Theme,
        &defaults,
        |_, definition| {
            assert_eq!(definition.entrypoint.as_str(), PANEL.1);
            Ok(())
        },
    );
    assert_eq!(event.surface_id, "panel");
    assert!(matches!(event.outcome, RecoveryOutcome::Recovered(_)));
    assert_eq!(windows.open_surfaces(), ["panel"]);
    assert_eq!(windows.opened_total(), 2);
}

/// A11Y-004: larger text needs larger windows, whatever the theme asks for. A core
/// that is running follows the user's settings.
#[test]
fn surfaces_get_room_for_the_size_of_text_that_the_user_set() {
    let home = Home::new();
    let system = host(SHOWN);
    let mut daemon = Daemon::new(system.clone());
    let sizes = |selection: &ThemeSelection| {
        let launcher = selection.surfaces.iter().find(|s| s.id == "launcher");
        let placement = &launcher.unwrap().placement;
        (placement.width.unwrap(), placement.height.unwrap())
    };
    assert_eq!(sizes(&boot(&mut daemon, &home.paths)), (560, 420));
    system.set_accessibility(Accessibility {
        text_percent: 150,
        ..Accessibility::default()
    });
    assert!(daemon.refresh_capabilities().unwrap().is_some());
    assert_eq!(sizes(&daemon.select_theme().unwrap()), (840, 630));
    assert!(daemon.refresh_capabilities().unwrap().is_none(), "once");
    daemon.shutdown().unwrap();
}
