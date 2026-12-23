//! LNX-005: which session sets its wallpaper how. GNOME's side is the real
//! `gsettings` tool with a private settings file; Plasma's is a stand-in for
//! its scripting interface on a private, real `dbus-daemon`. Neither desktop
//! runs, so nobody has seen a wallpaper change.
#![cfg(target_os = "linux")]

mod support;

use std::fs;
use std::process::Command;
use std::sync::{Arc, Mutex};

use glint_installer::{NativeAdapter, NativeErrorKind};
use glint_linux::desktop::{WALLPAPER_ADAPTER, native_adapters};
use glint_linux::{
    Environment, LinuxAdapter, SessionDiscovery, SessionEnvironment, WaylandRegistry,
};
use glint_system::wallpaper::WALLPAPER;
use support::{Bus, Objects, Service};

fn session(desktop: &str) -> SessionDiscovery {
    let environment = SessionEnvironment {
        xdg_session_type: Some("wayland"),
        xdg_current_desktop: Some(desktop),
        ..SessionEnvironment::default()
    };
    LinuxAdapter::discover_session(&environment, WaylandRegistry::NotObserved)
}

fn adapter(desktop: &str, environment: &Environment) -> Box<dyn NativeAdapter> {
    native_adapters(&session(desktop), environment)
        .into_iter()
        .find(|adapter| adapter.id() == WALLPAPER_ADAPTER)
        .unwrap()
}

/// `desktops()` of the stand-in: screen, plugin and picture.
type Screens = Arc<Mutex<Vec<(i64, String, String)>>>;

/// Understands the two scripts Glint sends, by what they contain.
fn plasma(bus: &Bus, screens: Screens) -> Service {
    let quote = |text: &str| format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""));
    let value = |json: &str, name: &str| {
        let at = json.find(&format!("\"{name}\":")).unwrap() + name.len() + 3;
        let rest = &json[at..];
        rest.strip_prefix('"').map_or_else(
            || rest[..rest.find([',', '}']).unwrap()].to_owned(),
            |text| text[..text.find('"').unwrap()].to_owned(),
        )
    };
    let answer = move |member: &str, script: &str| {
        assert_eq!(member, "evaluateScript");
        let mut screens = screens.lock().unwrap();
        if let Some((_, rest)) = script.split_once("var wanted = ") {
            let wanted = &rest[..=rest.find('}').unwrap()];
            let number: i64 = value(wanted, "screen").parse().unwrap();
            for screen in screens.iter_mut().filter(|screen| screen.0 == number) {
                screen.1 = value(wanted, "plugin");
                screen.2 = value(wanted, "image");
            }
            return Some(String::new());
        }
        let list: Vec<String> = screens
            .iter()
            .map(|(screen, plugin, image)| {
                format!(
                    "{{\"screen\":{screen},\"plugin\":{},\"image\":{}}}",
                    quote(plugin),
                    quote(image)
                )
            })
            .collect();
        Some(format!("[{}]\n", list.join(",")))
    };
    Service::start(bus, "org.kde.plasmashell", Objects::new(), Box::new(answer))
}

#[test]
fn plasma_gets_a_picture_per_screen_and_its_own_wallpaper_back() {
    let bus = Bus::start();
    let environment = Environment {
        session_bus: Some(bus.address.clone()),
        ..Environment::default()
    };
    let mut adapter = adapter("KDE", &environment);
    let error = adapter.snapshot(WALLPAPER).unwrap_err();
    assert_eq!(error.kind, NativeErrorKind::Unavailable, "{error}");

    let first = vec![
        (0, "org.kde.image".to_owned(), "file:///old.png".to_owned()),
        (1, "org.kde.slideshow".to_owned(), String::new()),
    ];
    let screens: Screens = Arc::new(Mutex::new(first.clone()));
    let _plasma = plasma(&bus, screens.clone());
    let dir = tempfile::tempdir().unwrap();
    let picture = dir.path().join("syn 100%.png");
    fs::write(&picture, "synthetic").unwrap();
    let address = format!("file://{}/syn%20100%25.png", dir.path().display());

    let before = adapter.snapshot(WALLPAPER).unwrap();
    adapter
        .apply("wallpaper/1", picture.to_str().unwrap())
        .unwrap();
    assert_eq!(screens.lock().unwrap()[0], first[0]);
    assert_eq!(
        screens.lock().unwrap()[1],
        (1, "org.kde.image".to_owned(), address)
    );
    adapter.restore(WALLPAPER, &before).unwrap();
    assert_eq!(*screens.lock().unwrap(), first);
}

/// Needs `gsettings` and `gsettings-desktop-schemas`, so CI runs it in a step
/// of its own.
#[test]
#[ignore = "needs gsettings and GNOME's schemas"]
fn gnome_gets_both_of_its_wallpaper_settings_back() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().to_str().unwrap().to_owned();
    let environment = Environment {
        variables: vec![
            ("GSETTINGS_BACKEND".into(), "keyfile".into()),
            ("XDG_CONFIG_HOME".into(), path.clone()),
            ("HOME".into(), path),
        ],
        ..Environment::default()
    };
    // A plain colour: a picture alone would not be shown.
    let options = |value: &str| {
        let status = Command::new("gsettings")
            .args(["set", "org.gnome.desktop.background", "picture-options"])
            .arg(value)
            .envs(environment.variables.iter().cloned())
            .status()
            .unwrap();
        assert!(status.success());
    };
    options("none");
    let mut adapter = adapter("ubuntu:GNOME", &environment);
    let picture = home.path().join("it's.png");
    fs::write(&picture, "synthetic").unwrap();
    let before = adapter.snapshot(WALLPAPER).unwrap();
    adapter.apply(WALLPAPER, picture.to_str().unwrap()).unwrap();
    let file = fs::read_to_string(home.path().join("glib-2.0/settings/keyfile")).unwrap();
    println!("{file}");
    let address = format!("'file://{}/it%27s.png'", home.path().display());
    for key in ["picture-uri", "picture-uri-dark"] {
        assert!(file.contains(&format!("{key}={address}")), "{key}");
    }
    assert!(file.contains("picture-options='zoom'"));
    adapter.restore(WALLPAPER, &before).unwrap();
    assert_eq!(adapter.snapshot(WALLPAPER).unwrap(), before);
}

#[test]
fn every_other_session_is_unsupported_and_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let picture = dir.path().join("synthetic.png");
    fs::write(&picture, "synthetic").unwrap();
    for desktop in ["Hyprland", "sway", "niri", "XFCE", "X-Cinnamon", ""] {
        let mut adapter = adapter(desktop, &Environment::default());
        for error in [
            adapter.snapshot(WALLPAPER).unwrap_err(),
            adapter
                .apply(WALLPAPER, picture.to_str().unwrap())
                .unwrap_err(),
        ] {
            assert_eq!(error.kind, NativeErrorKind::Unsupported, "{desktop}");
            assert!(
                error.message.starts_with("unsupported-session: "),
                "{desktop}: {error}"
            );
        }
    }
}
