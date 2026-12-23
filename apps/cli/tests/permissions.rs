//! `theme info`, `theme revert`, `permissions list` and `permissions revoke`
//! (CLI-004), offline and through a running core. Consent is recorded by the
//! permission engine itself; no user interface asks for it yet.
//!
//! Run with `cargo test -p glint-cli --test permissions`.

mod support;

use std::fs;

use glint_package::{PackageLimits, inspect_archive_in};
use glint_permissions::GrantTarget;
use glint_schema::PackageOrigin;
use glint_storage::{GlintPaths, Storage};
use serde_json::{Value, json};
use support::daemon::Daemon;
use support::home::Home;

const QUIET: &str = "dev.example.quiet";
const LOUD: &str = "dev.example.loud";
const READ: &str = "system.audio.read";
const WRITE: &str = "system.audio.write";
const USAGE: i32 = 2;
const NOT_FOUND: i32 = 7;

fn import(home: &Home, id: &str) -> String {
    let dir = home.work().join(id);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("panel.html"),
        format!("<!doctype html><html><head></head><body>{id}</body></html>"),
    )
    .unwrap();
    let manifest = json!({
        "schemaVersion": 1,
        "kind": "theme",
        "id": id,
        "name": "Fixture",
        "version": "1.0.0",
        "author": { "name": "Fixture Author", "email": "author@example.org" },
        "license": "MIT",
        "compatibility": { "glint": ">=0.0.0", "platforms": ["windows", "linux", "macos"] },
        "renderer": { "kind": "glint-web", "entrypointVersion": 1 },
        "optionalCapabilities": [READ, WRITE],
        "surfaces": { "panel": { "entry": "panel.html" } },
    });
    fs::write(dir.join("glint.json"), manifest.to_string()).unwrap();
    let data = home.data(&["theme", "import", dir.to_str().unwrap()], "themeImport");
    data["package"]["digest"].as_str().unwrap().to_owned()
}

/// What a trusted consent dialog will do: record exactly this selection for
/// the installed release.
fn consent(home: &Home, id: &str, profile: &str, approved: &[&str]) {
    let archive = home.work().join(format!("{id}.glint"));
    home.data(
        &["theme", "export", "-o", archive.to_str().unwrap(), id],
        "themeExport",
    );
    let staging = tempfile::tempdir().unwrap();
    let candidate =
        inspect_archive_in(&archive, &PackageLimits::default(), staging.path()).unwrap();
    let target = GrantTarget::from_candidate(&candidate, &PackageOrigin::local()).unwrap();
    let paths = GlintPaths::under_root(home.root()).unwrap();
    let mut storage = Storage::open(&paths).unwrap();
    target
        .record_consent(&mut storage, profile, approved)
        .unwrap();
}

fn granted(home: &Home, id: &str) -> Value {
    let info = home.data(&["theme", "info", id], "themeInfo");
    info["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|permission| json!([permission["id"], permission["granted"]]))
        .collect()
}

fn active(home: &Home) -> Value {
    home.data(&["theme", "list"], "themeList")["active"].clone()
}

/// Everything about info and permissions, on whichever route `home` has.
fn inspect_and_revoke(home: &Home, digest: &str, route: &str) {
    let info = home.data(&["theme", "info", QUIET], "themeInfo");
    assert_eq!(info["route"], route);
    assert_eq!(info["id"], QUIET);
    assert_eq!(info["version"], "1.0.0");
    assert_eq!(info["origin"], "local");
    assert_eq!(info["digest"], digest);
    assert_eq!(info["signing"], "unsigned");
    assert_eq!(info["publisher"]["name"], "Fixture Author");
    assert_eq!(info["profile"], "default");
    assert_eq!(granted(home, QUIET), json!([[READ, true], [WRITE, true]]));

    let grant = |permission: &str| {
        json!({
            "profile": "default",
            "theme": { "id": QUIET, "version": "1.0.0", "digest": digest },
            "permission": permission,
        })
    };
    let list = home.data(&["permissions", "list"], "permissionGrants");
    assert_eq!(list["grants"], json!([grant(READ), grant(WRITE)]));

    // Only the named permission goes, at once, and the theme stays.
    let before = active(home);
    let revoked = home.data(&["permissions", "revoke", QUIET, WRITE], "permissionRevoke");
    assert_eq!(revoked["revoked"], true);
    assert_eq!(revoked["route"], route);
    assert_eq!(granted(home, QUIET), json!([[READ, true], [WRITE, false]]));
    let list = home.data(&["permissions", "list"], "permissionGrants");
    assert_eq!(list["grants"], json!([grant(READ)]));
    assert_eq!(active(home), before, "the theme stays installed and active");

    // Again: nothing to do, and said so.
    let again = home.data(
        &[
            "permissions",
            "revoke",
            QUIET,
            WRITE,
            "--profile",
            "default",
        ],
        "permissionRevoke",
    );
    assert_eq!(again["revoked"], false);

    for (args, exit, code) in [
        (
            ["permissions", "revoke", QUIET, "system.everything"],
            USAGE,
            "GLINT_DAEMON_INVALID_REQUEST",
        ),
        (
            ["permissions", "revoke", "dev.example.absent", READ],
            NOT_FOUND,
            "GLINT_INSTALL_NOT_INSTALLED",
        ),
    ] {
        let refused = home.json(&args, exit);
        assert_eq!(refused["error"]["code"], code, "{args:?}");
    }
    let refused = home.json(
        &["permissions", "revoke", QUIET, READ, "--profile", "nobody"],
        NOT_FOUND,
    );
    assert_eq!(refused["error"]["code"], "GLINT_INSTALL_PROFILE_NOT_FOUND");
    let refused = home.json(&["theme", "info", "dev.example.absent"], NOT_FOUND);
    assert_eq!(refused["error"]["code"], "GLINT_INSTALL_NOT_INSTALLED");
    let list = home.data(&["permissions", "list"], "permissionGrants");
    assert_eq!(
        list["grants"],
        json!([grant(READ)]),
        "refusals change nothing"
    );
}

#[test]
fn permissions_are_listed_and_revoked_offline() {
    let home = Home::new();
    let digest = import(&home, QUIET);
    let none = home.data(&["permissions", "list"], "permissionGrants");
    assert_eq!(none["grants"], json!([]));
    home.data(&["theme", "use", QUIET], "themeActivation");
    consent(&home, QUIET, "default", &[READ, WRITE]);
    inspect_and_revoke(&home, &digest, "offline");
}

#[test]
fn a_running_core_shows_a_revoked_permission_at_once() {
    let home = Home::new();
    let digest = import(&home, QUIET);
    home.data(&["theme", "use", QUIET], "themeActivation");
    consent(&home, QUIET, "default", &[READ, WRITE]);
    let daemon = Daemon::start(&home.root());
    // What the core itself presents, not what the database says.
    let presented = || {
        let status = home.data(&["status"], "status");
        let surfaces = status["theme"]["presented"]["resolution"].as_array();
        let panel = surfaces.unwrap().iter().find(|r| r["surface"] == "panel");
        panel.unwrap()["permissions"].clone()
    };
    assert_eq!(
        presented(),
        json!([{ "id": READ, "granted": true }, { "id": WRITE, "granted": true }])
    );
    inspect_and_revoke(&home, &digest, "daemon");
    assert_eq!(
        presented(),
        json!([{ "id": READ, "granted": true }, { "id": WRITE, "granted": false }])
    );
    let (code, out) = daemon.stop();
    assert_eq!(code, Some(0), "{out}");
}

/// Going back, on whichever route `home` has.
fn go_back(home: &Home, quiet: &str, loud: &str, route: &str) {
    let nothing = home.json(&["theme", "revert"], NOT_FOUND);
    assert_eq!(nothing["error"]["code"], "GLINT_INSTALL_NO_PREVIOUS_THEME");
    home.data(&["theme", "use", QUIET], "themeActivation");
    let nothing = home.json(&["theme", "revert"], NOT_FOUND);
    assert_eq!(nothing["error"]["code"], "GLINT_INSTALL_NO_PREVIOUS_THEME");

    home.data(&["theme", "use", LOUD], "themeActivation");
    // Using it again is no change, so it does not hide the one before.
    home.data(&["theme", "use", LOUD], "themeActivation");
    let back = home.data(&["theme", "revert"], "themeActivation");
    assert_eq!(back["route"], route);
    assert_eq!(back["active"]["digest"], quiet);
    assert_eq!(back["previous"]["digest"], loud);
    // Once more comes back.
    home.data(&["theme", "revert"], "themeActivation");
    assert_eq!(active(home)["digest"], loud);

    // Out of safe mode, and out of another profile.
    home.data(&["safe-mode"], "themeActivation");
    home.data(&["theme", "revert"], "themeActivation");
    assert_eq!(active(home)["profile"], "default");
    assert_eq!(active(home)["digest"], loud);
    home.data(
        &["profile", "create", "work", "--theme", QUIET],
        "profileChange",
    );
    home.data(&["profile", "use", "work"], "themeActivation");
    home.data(&["theme", "revert"], "themeActivation");
    assert_eq!(active(home)["profile"], "default");
    assert_eq!(active(home)["digest"], loud);

    // The theme before was removed: said, and nothing changes.
    home.data(&["theme", "use", QUIET], "themeActivation");
    home.data(&["theme", "remove", LOUD], "themeRemove");
    let before = active(home);
    let gone = home.json(&["theme", "revert"], NOT_FOUND);
    assert_eq!(gone["error"]["code"], "GLINT_INSTALL_NOT_INSTALLED");
    assert_eq!(active(home), before);
}

#[test]
fn revert_returns_to_the_theme_before_offline() {
    let home = Home::new();
    let (quiet, loud) = (import(&home, QUIET), import(&home, LOUD));
    go_back(&home, &quiet, &loud, "offline");
}

#[test]
fn revert_returns_to_the_theme_before_through_the_core() {
    let home = Home::new();
    let daemon = Daemon::start(&home.root());
    let (quiet, loud) = (import(&home, QUIET), import(&home, LOUD));
    go_back(&home, &quiet, &loud, "daemon");
    let (code, out) = daemon.stop();
    assert_eq!(code, Some(0), "{out}");
}
