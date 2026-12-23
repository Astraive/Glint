//! LNX-008: which Plasma tool each intent runs, and what comes back. The tools
//! are synthetic scripts that answer as the documented ones of Plasma 6 do;
//! nobody has run this on a Plasma desktop yet.
#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use glint_installer::{NativeAdapter, NativeErrorKind};
use glint_linux::Environment;
use glint_linux::desktop::{KDE_COLOR_SCHEME, KDE_GLOBAL_THEME, PlasmaAdapter};

/// Settings are files in `state`, named `<group>.<key>`.
const TOOLS: [(&str, &str); 5] = [
    (
        "plasma-apply-colorscheme",
        r#"if [ "$1" = --list-schemes ]; then
  echo 'You have the following color schemes on your system:'
  for name in BreezeDark BreezeLight 'My Own'; do
    if [ "$name" = "$(cat "$state/General.ColorScheme")" ]; then
      echo " * $name (current color scheme)"
    else echo " * $name"; fi
  done
else printf %s "$1" > "$state/General.ColorScheme"; fi"#,
    ),
    (
        "plasma-apply-lookandfeel",
        r#"if [ "$1" = --list ]; then
  echo org.kde.breeze.desktop; echo org.kde.breezedark.desktop
else
  [ "$1" = --apply ] || exit 1
  printf %s "$2" > "$state/KDE.LookAndFeelPackage"
  printf %s Breeze > "$state/Icons.Theme"
  printf %s breeze_cursors > "$state/Mouse.cursorTheme"
  case "$2" in
    *dark*) printf %s BreezeDark > "$state/General.ColorScheme" ;;
    *) printf %s BreezeLight > "$state/General.ColorScheme" ;;
  esac
fi"#,
    ),
    (
        "plasma-apply-cursortheme",
        r#"printf %s "$1" > "$state/Mouse.cursorTheme""#,
    ),
    (
        "plasma-apply-desktoptheme",
        r#"printf %s "$1" > "$state/Theme.name""#,
    ),
    (
        "kreadconfig6",
        r#"[ "$1$3$5" = --file--group--key ] || exit 1
cat "$state/$4.$6" 2>/dev/null; echo"#,
    ),
];

struct Plasma {
    dir: tempfile::TempDir,
    adapter: PlasmaAdapter,
    _alone: MutexGuard<'static, ()>,
}

/// A script that another test's new process still holds open cannot be run.
static ALONE: Mutex<()> = Mutex::new(());

impl Plasma {
    fn new() -> Self {
        let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        fs::create_dir(&state).unwrap();
        for (name, script) in TOOLS {
            let path = dir.path().join(name);
            let log = dir.path().join("log");
            let text = format!(
                "#!/bin/sh\nstate='{}'\nprintf '%s\\n' \"{name} $*\" >> '{}'\n{script}\n",
                state.display(),
                log.display()
            );
            fs::write(&path, text).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let plasma = Self {
            adapter: PlasmaAdapter::new(&Environment {
                tools: Some(dir.path().to_owned()),
                ..Environment::default()
            }),
            dir,
            _alone: alone,
        };
        for (name, value) in [
            ("KDE.LookAndFeelPackage", "org.kde.breeze.desktop"),
            ("General.ColorScheme", "My Own"),
            ("Mouse.cursorTheme", "Big"),
        ] {
            fs::write(plasma.state(name), value).unwrap();
        }
        plasma
    }
    fn state(&self, name: &str) -> PathBuf {
        Path::new(self.dir.path()).join("state").join(name)
    }
    fn is(&self, name: &str) -> String {
        fs::read_to_string(self.state(name)).unwrap()
    }
    /// The calls that change something.
    fn changes(&self) -> Vec<String> {
        let log = fs::read_to_string(self.dir.path().join("log")).unwrap_or_default();
        log.lines()
            .filter(|line| !line.starts_with("kreadconfig") && !line.contains("--list"))
            .map(str::to_owned)
            .collect()
    }
}

#[test]
fn each_intent_runs_its_documented_tool_and_can_be_taken_back() {
    let mut plasma = Plasma::new();
    let before = plasma.adapter.snapshot(KDE_COLOR_SCHEME).unwrap();
    assert_eq!(before, "My Own");
    plasma
        .adapter
        .apply(KDE_COLOR_SCHEME, "BreezeDark")
        .unwrap();
    assert_eq!(plasma.changes(), ["plasma-apply-colorscheme BreezeDark"]);
    plasma.adapter.restore(KDE_COLOR_SCHEME, &before).unwrap();
    assert_eq!(plasma.is("General.ColorScheme"), "My Own");

    // A global theme replaces the user's own colours and cursor, so they come
    // back one by one.
    let before = plasma.adapter.snapshot(KDE_GLOBAL_THEME).unwrap();
    plasma
        .adapter
        .apply(KDE_GLOBAL_THEME, "org.kde.breezedark.desktop")
        .unwrap();
    assert_eq!(plasma.is("General.ColorScheme"), "BreezeDark");
    assert_eq!(plasma.is("Mouse.cursorTheme"), "breeze_cursors");
    plasma.adapter.restore(KDE_GLOBAL_THEME, &before).unwrap();
    assert_eq!(
        plasma.is("KDE.LookAndFeelPackage"),
        "org.kde.breeze.desktop"
    );
    assert_eq!(plasma.is("General.ColorScheme"), "My Own");
    assert_eq!(plasma.is("Mouse.cursorTheme"), "Big");
    let changes = plasma.changes().join("\n");
    assert!(!changes.contains("--resetLayout"), "{changes}");
}

#[test]
fn a_part_that_no_tool_brings_back_is_named() {
    let mut plasma = Plasma::new();
    fs::write(plasma.state("Icons.Theme"), "Papirus").unwrap();
    let before = plasma.adapter.snapshot(KDE_GLOBAL_THEME).unwrap();
    plasma
        .adapter
        .apply(KDE_GLOBAL_THEME, "org.kde.breezedark.desktop")
        .unwrap();
    let error = plasma
        .adapter
        .restore(KDE_GLOBAL_THEME, &before)
        .unwrap_err();
    assert_eq!(
        error.message,
        "the global theme org.kde.breeze.desktop is back, but not your own choice of icons"
    );
}

#[test]
fn an_unknown_intent_is_refused_and_changes_nothing() {
    let mut plasma = Plasma::new();
    for setting in ["kwinScript", "hyprlandConfig", "plasmoid", "kdecolorscheme"] {
        let error = plasma.adapter.apply(setting, "BreezeDark").unwrap_err();
        assert_eq!(error.kind, NativeErrorKind::Unsupported, "{setting}");
        assert!(plasma.adapter.snapshot(setting).is_err());
    }
    for (setting, value) in [
        (KDE_COLOR_SCHEME, "NotInstalled"),
        (KDE_COLOR_SCHEME, "--accent-color"),
        (KDE_COLOR_SCHEME, "/tmp/evil.colors"),
        (KDE_GLOBAL_THEME, "org.example.unknown"),
        (KDE_GLOBAL_THEME, "--resetLayout"),
    ] {
        let error = plasma.adapter.apply(setting, value).unwrap_err();
        assert_eq!(error.kind, NativeErrorKind::Failure, "{value}");
    }
    assert!(plasma.changes().is_empty());
}
