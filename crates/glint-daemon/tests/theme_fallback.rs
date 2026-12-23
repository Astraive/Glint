//! What the real default theme does when the user's theme lacks a surface or
//! breaks (THM-002, SRF-004): `cargo test -p glint-daemon --test theme_fallback`.
//!
//! The windows are in memory; no product host opens real ones yet. The pages
//! themselves are shown in a browser by `themes/default/test`.

mod support;

use glint_daemon::{
    BUNDLED_DEFAULT_MANIFEST, Daemon, DaemonService, ThemeOperation, ThemeSelection,
};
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
    "surface.custom",
];
const PANEL: (&str, &str) = ("panel", "dist/panel/index.html");
const CENTER: (&str, &str) = ("control-center", "dist/control-center/index.html");
const LAUNCHER: (&str, &str) = ("launcher", "dist/launcher/index.html");
const CLOCK: (&str, &str) = ("custom:official.default.clock", "dist/clock/index.html");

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
    assert_eq!(presented(&selection), [CENTER, CLOCK, LAUNCHER, PANEL]);
    assert!(selection.skipped.is_empty());
}

#[test]
fn a_theme_with_only_a_panel_keeps_the_default_launcher_and_control_center() {
    let selection = with_theme(&["panel"], |_, _| {});
    assert!(!selection.is_fallback());
    // The clock is a widget of the default theme and stays with it.
    assert_eq!(
        presented(&selection),
        [CENTER, LAUNCHER, ("panel", "dev.example.mono/panel.html")]
    );
}

#[test]
fn a_damaged_theme_gives_way_to_the_default_surfaces() {
    let selection = with_theme(&["panel"], |home, digest| {
        tamper(&home.paths.store_dir().join(digest).join("source.glint"));
    });
    assert!(selection.is_fallback());
    assert_eq!(presented(&selection), [CENTER, CLOCK, LAUNCHER, PANEL]);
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
