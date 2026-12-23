//! `glint profile export` (PRF-006), offline and through a running core.
//!
//! Run with `cargo test -p glint-cli --test profile_export`.

mod support;
#[path = "../../../crates/glint-package/tests/support/mod.rs"]
mod zip;

use std::fs;

use glint_package::{PackageLimits, read_profile_archive};
use serde_json::{Value, json};
use support::daemon::Daemon;
use support::home::Home;
use zip::{GOOD_MANIFEST, with_manifest};

const OK: i32 = 0;
const USAGE: i32 = 2;
const NOT_FOUND: i32 = 7;

/// Import a theme under `license` and make it the base of the profile `id`.
fn profile(home: &Home, id: &str, license: &str) {
    let theme = format!("dev.example.{id}");
    let manifest = GOOD_MANIFEST
        .replace("dev.example.fixture", &theme)
        .replace("\"MIT\"", &format!("{license:?}"));
    let path = home.work().join(format!("{id}.glint"));
    fs::write(&path, with_manifest(&manifest)).unwrap();
    home.json(&["theme", "import", path.to_str().unwrap()], OK);
    home.json(&["profile", "create", id, "--theme", &theme], OK);
}

fn error(home: &Home, args: &[&str], exit: i32) -> Value {
    home.json(args, exit)["error"].clone()
}

fn exports(home: &Home, route: &str) {
    let out = home.work().join(format!("{route}.glint"));
    let path = out.to_str().unwrap();
    let export = |args: &[&str]| {
        let args: Vec<&str> = [&["profile", "export", "-o", path], args].concat();
        home.data(&args, "profileExport")
    };

    let named = export(&["open"]);
    assert_eq!(named["route"], route);
    assert_eq!(named["themes"][0]["embedded"], false);
    assert_eq!(named["removed"], json!([]));
    let package = read_profile_archive(&out, &PackageLimits::default()).unwrap();
    assert_eq!(package.profile.id, "open");
    assert!(package.embedded.is_empty());

    // Copies need a yes to the themes they are of.
    let asked = error(
        home,
        &["profile", "export", "--embed-themes", "-o", path, "open"],
        USAGE,
    );
    assert_eq!(asked["code"], "GLINT_CLI_CONFIRMATION_REQUIRED");
    assert!(
        asked["message"]
            .as_str()
            .unwrap()
            .contains("dev.example.open 1.0.0 (MIT)"),
        "{asked}"
    );
    let copied = export(&["--embed-themes", "--yes", "open"]);
    assert_eq!(copied["themes"][0]["embedded"], true);
    let package = read_profile_archive(&out, &PackageLimits::default()).unwrap();
    assert_eq!(package.embedded.len(), 1);

    // A yes does not replace a license, and nothing is written.
    let before = fs::read(&out).unwrap();
    let refused = error(
        home,
        &[
            "profile",
            "export",
            "--embed-themes",
            "--yes",
            "-o",
            path,
            "closed",
        ],
        USAGE,
    );
    assert_eq!(refused["code"], "GLINT_INSTALL_EMBED_REFUSED", "{refused}");
    assert_eq!(fs::read(&out).unwrap(), before);
    assert_eq!(export(&["closed"])["themes"][0]["redistributable"], false);

    let missing = error(home, &["profile", "export", "nobody"], NOT_FOUND);
    assert_eq!(missing["code"], "GLINT_INSTALL_PROFILE_NOT_FOUND");
    let misuse = error(home, &["profile", "export", "--yes", "open"], USAGE);
    assert_eq!(misuse["code"], "GLINT_CLI_USAGE");
}

#[test]
fn a_profile_is_exported_offline_and_through_the_core() {
    let home = Home::new();
    profile(&home, "open", "MIT");
    profile(&home, "closed", "LicenseRef-Proprietary");
    let before = home.state();
    exports(&home, "offline");
    assert_eq!(home.state(), before, "an export changes nothing");

    let daemon = Daemon::start(&home.root());
    let before = home.state();
    exports(&home, "daemon");
    assert_eq!(home.state(), before, "an export changes nothing");
    let (code, out) = daemon.stop();
    assert_eq!(code, Some(0), "{out}");

    // The package is not a theme.
    let package = home.work().join("offline.glint");
    let refused = error(&home, &["theme", "import", package.to_str().unwrap()], 12);
    assert_eq!(refused["code"], "GLINT_MANIFEST_WRONG_KIND");
}
