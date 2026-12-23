//! LNX-012: the GTK preferences through the real `gsettings` tool, in a
//! private settings file. No settings of the machine are read or changed, and
//! no GTK application looks at them.
#![cfg(target_os = "linux")]

use std::fs;
use std::path::Path;

use glint_installer::{NativeAdapter, NativeErrorKind};
use glint_linux::Environment;
use glint_linux::desktop::{CURSOR_THEME, GTK_COLOR_SCHEME, GtkAdapter};

fn environment(home: &Path) -> Environment {
    let home = home.to_str().unwrap().to_owned();
    Environment {
        variables: vec![
            ("GSETTINGS_BACKEND".into(), "keyfile".into()),
            ("XDG_CONFIG_HOME".into(), home.clone()),
            ("HOME".into(), home.clone()),
        ],
        icons: Some(vec![Path::new(&home).join("icons")]),
        ..Environment::default()
    }
}

/// Needs `gsettings` and `gsettings-desktop-schemas`, so CI runs it in a step
/// of its own.
#[test]
#[ignore = "needs gsettings and GNOME's schemas"]
fn an_intent_sets_the_documented_setting_and_restore_reverts_it() {
    let home = tempfile::tempdir().unwrap();
    let cursors = home.path().join("icons/Synthetic Cursor/cursors");
    fs::create_dir_all(cursors).unwrap();
    let mut adapter = GtkAdapter::new(&environment(home.path()));
    assert!(adapter.semantics().is_reversible());

    let before = adapter.snapshot(GTK_COLOR_SCHEME).unwrap();
    assert_eq!(before, "'default'");
    for (intent, value) in [("dark", "'prefer-dark'"), ("light", "'prefer-light'")] {
        adapter.apply(GTK_COLOR_SCHEME, intent).unwrap();
        assert_eq!(adapter.snapshot(GTK_COLOR_SCHEME).unwrap(), value);
    }
    let file = fs::read_to_string(home.path().join("glib-2.0/settings/keyfile")).unwrap();
    println!("{file}");
    assert!(file.contains("[org/gnome/desktop/interface]\ncolor-scheme='prefer-light'"));
    adapter.restore(GTK_COLOR_SCHEME, &before).unwrap();
    assert_eq!(adapter.snapshot(GTK_COLOR_SCHEME).unwrap(), before);

    let before = adapter.snapshot(CURSOR_THEME).unwrap();
    adapter.apply(CURSOR_THEME, "Synthetic Cursor").unwrap();
    assert_eq!(
        adapter.snapshot(CURSOR_THEME).unwrap(),
        "'Synthetic Cursor'"
    );
    adapter.restore(CURSOR_THEME, &before).unwrap();
    assert_eq!(adapter.snapshot(CURSOR_THEME).unwrap(), before);
}

#[test]
fn unknown_intents_and_themes_never_reach_the_tool() {
    let home = tempfile::tempdir().unwrap();
    // With no tool, whatever got that far would be "not installed".
    let mut environment = environment(home.path());
    environment.tools = Some("/nonexistent".into());
    let mut adapter = GtkAdapter::new(&environment);
    for (setting, value) in [
        ("gtkTheme", "Adwaita"),
        ("gtkColorScheme ", "dark"),
        ("org.gnome.desktop.interface", "x"),
    ] {
        let error = adapter.apply(setting, value).unwrap_err();
        assert_eq!(error.kind, NativeErrorKind::Unsupported, "{setting}");
    }
    for (setting, value) in [
        (GTK_COLOR_SCHEME, "Dark"),
        (GTK_COLOR_SCHEME, "--help"),
        (CURSOR_THEME, "not-installed"),
        (CURSOR_THEME, "--schemadir"),
        (CURSOR_THEME, "../icons"),
        (CURSOR_THEME, ""),
    ] {
        let error = adapter.apply(setting, value).unwrap_err();
        assert_eq!(error.kind, NativeErrorKind::Failure, "{setting} {value}");
    }
    let error = adapter.apply(GTK_COLOR_SCHEME, "dark").unwrap_err();
    assert_eq!(error.kind, NativeErrorKind::Unavailable);
}
