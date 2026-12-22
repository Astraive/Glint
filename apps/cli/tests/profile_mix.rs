//! Mixing themes in a profile (PRF-004): create, set-surface, use and list,
//! offline and through a running core. Only the named surface changes, the
//! lock follows, and neither a new theme version nor a second `create`
//! changes a profile.
//!
//! Run with `cargo test -p glint-cli --test profile_mix`.

mod support;

use std::fs;

use serde_json::{Value, json};
use support::daemon::Daemon;
use support::home::Home;

const MONO: &str = "dev.example.mono";
const GLASS: &str = "dev.example.glassdock";
const TOAST: &str = "dev.example.toast";
const USAGE: i32 = 2;
const NOT_FOUND: i32 = 7;

/// Import a synthetic theme; its digest.
fn import(home: &Home, id: &str, version: &str, surfaces: &[&str]) -> String {
    let dir = home.work().join(format!("{id}-{version}"));
    fs::create_dir_all(&dir).unwrap();
    let mut entries = serde_json::Map::new();
    for surface in surfaces {
        let entry = format!("{surface}.html");
        fs::write(
            dir.join(&entry),
            format!("<!doctype html><html><head></head><body>{id} {surface}</body></html>"),
        )
        .unwrap();
        entries.insert((*surface).to_owned(), json!({ "entry": entry }));
    }
    let manifest = json!({
        "schemaVersion": 1,
        "kind": "theme",
        "id": id,
        "name": id,
        "version": version,
        "author": { "name": "Fixture Author" },
        "license": "MIT",
        "compatibility": { "glint": ">=0.0.0", "platforms": ["windows", "linux", "macos"] },
        "renderer": { "kind": "glint-web", "entrypointVersion": 1 },
        "requiredCapabilities": [],
        "surfaces": entries,
    });
    fs::write(dir.join("glint.json"), manifest.to_string()).unwrap();
    let data = home.data(&["theme", "import", dir.to_str().unwrap()], "themeImport");
    data["package"]["digest"].as_str().unwrap().to_owned()
}

fn profiles(home: &Home) -> Value {
    home.data(&["profile", "list"], "profileList")["profiles"].clone()
}

fn surface(name: &str, id: &str, version: &str) -> Value {
    json!({ "surface": name, "theme": { "id": id, "version": version } })
}

fn pin(id: &str, version: &str, digest: &str) -> Value {
    json!({ "id": id, "version": version, "digest": digest })
}

/// Everything about composing, on whichever route `home` has.
fn mix_three_themes(home: &Home, route: &str) {
    let mono = import(home, MONO, "1.0.0", &["panel", "dock", "notification"]);
    let glass = import(home, GLASS, "1.0.0", &["dock"]);
    let toast = import(home, TOAST, "1.0.0", &["notification"]);

    let created = home.data(
        &["profile", "create", "work", "--theme", MONO],
        "profileChange",
    );
    assert_eq!(created["route"], route);
    assert_eq!(created["profile"]["active"], false);
    assert_eq!(created["profile"]["surfaces"], json!([]));
    assert_eq!(
        created["profile"]["locked"],
        json!([pin(MONO, "1.0.0", &mono)])
    );
    assert_eq!(
        home.data(&["theme", "list"], "themeList")["active"],
        Value::Null,
        "creating a profile activates nothing"
    );

    // Never overwritten, not even by the same command.
    let before = profiles(home);
    let refused = home.json(&["profile", "create", "work"], USAGE);
    assert_eq!(refused["error"]["code"], "GLINT_INSTALL_PROFILE_EXISTS");
    assert_eq!(profiles(home), before);

    for (name, id) in [("dock", GLASS), ("notification", TOAST)] {
        home.data(
            &["profile", "set-surface", "work", name, id],
            "profileChange",
        );
    }
    let mixed = profiles(home)[0].clone();
    assert_eq!(
        mixed["baseTheme"],
        json!({ "id": MONO, "version": "1.0.0" })
    );
    assert_eq!(
        mixed["surfaces"],
        json!([
            surface("dock", GLASS, "1.0.0"),
            surface("notification", TOAST, "1.0.0"),
        ])
    );
    assert_eq!(
        mixed["locked"],
        json!([
            pin(GLASS, "1.0.0", &glass),
            pin(MONO, "1.0.0", &mono),
            pin(TOAST, "1.0.0", &toast),
        ])
    );

    let used = home.data(&["profile", "use", "work"], "themeActivation");
    assert_eq!(used["active"]["profile"], "work");
    assert_eq!(used["package"]["id"], MONO);
    assert_eq!(profiles(home)[0]["active"], true);

    // A newer version is installed; the profile stays on the old one.
    let before = profiles(home);
    let newer = import(home, GLASS, "2.0.0", &["dock"]);
    assert_eq!(profiles(home), before);

    // Changing the active profile's dock changes the dock and its pin only.
    let newer_glass = format!("{GLASS}@2.0.0");
    let changed = home.data(
        &["profile", "set-surface", "work", "dock", &newer_glass],
        "profileChange",
    );
    assert_eq!(changed["profile"]["active"], true);
    assert_eq!(changed["profile"]["baseTheme"], before[0]["baseTheme"]);
    assert_eq!(
        changed["profile"]["surfaces"],
        json!([
            surface("dock", GLASS, "2.0.0"),
            surface("notification", TOAST, "1.0.0"),
        ])
    );
    assert_eq!(
        changed["profile"]["locked"],
        json!([
            pin(GLASS, "2.0.0", &newer),
            pin(MONO, "1.0.0", &mono),
            pin(TOAST, "1.0.0", &toast),
        ])
    );

    // What cannot work is refused by name and changes nothing.
    let before = profiles(home);
    for (args, exit, code) in [
        (
            vec!["profile", "set-surface", "work", "panel", TOAST],
            USAGE,
            "GLINT_DAEMON_INVALID_REQUEST",
        ),
        (
            vec!["profile", "set-surface", "work", "dock", GLASS],
            USAGE,
            "GLINT_INSTALL_AMBIGUOUS",
        ),
        (
            vec!["profile", "set-surface", "work", "dock"],
            USAGE,
            "GLINT_CLI_USAGE",
        ),
        (
            vec!["profile", "set-surface", "work", "panel", "--clear"],
            USAGE,
            "GLINT_DAEMON_INVALID_REQUEST",
        ),
        (
            vec!["profile", "use", "home"],
            NOT_FOUND,
            "GLINT_INSTALL_PROFILE_NOT_FOUND",
        ),
        (
            vec!["profile", "use", "safe-mode"],
            USAGE,
            "GLINT_INSTALL_PROFILE_INVALID",
        ),
        (
            vec!["profile", "create", "../up"],
            USAGE,
            "GLINT_INSTALL_PROFILE_INVALID",
        ),
    ] {
        let refused = home.json(&args, exit);
        assert_eq!(refused["error"]["code"], code, "{args:?}");
    }
    assert_eq!(profiles(home), before);

    let cleared = home.data(
        &["profile", "set-surface", "work", "notification", "--clear"],
        "profileChange",
    );
    assert_eq!(
        cleared["profile"]["surfaces"],
        json!([surface("dock", GLASS, "2.0.0")])
    );
    assert_eq!(
        cleared["profile"]["locked"],
        json!([pin(GLASS, "2.0.0", &newer), pin(MONO, "1.0.0", &mono)])
    );
}

#[test]
fn three_themes_are_mixed_offline() {
    let home = Home::new();
    mix_three_themes(&home, "offline");
}

#[test]
fn three_themes_are_mixed_through_the_running_core() {
    let home = Home::new();
    let daemon = Daemon::start(&home.root());
    mix_three_themes(&home, "daemon");
    // The core resolves every surface from the theme the profile names.
    let status = home.data(&["status"], "status");
    let resolution = status["theme"]["presented"]["resolution"]
        .as_array()
        .unwrap();
    let of = |name: &str| {
        resolution
            .iter()
            .find(|entry| entry["surface"] == name)
            .unwrap_or_else(|| panic!("no {name} in {resolution:?}"))
    };
    assert_eq!(of("dock")["override"], format!("{GLASS}@2.0.0"));
    for unrelated in ["panel", "notification"] {
        assert_eq!(of(unrelated)["override"], Value::Null, "{unrelated}");
        assert_eq!(of(unrelated)["source"], format!("{MONO}@1.0.0"));
    }
    assert_eq!(daemon.stop().0, Some(0));
}

/// A `profile.json` the user edited is honoured and kept, not overwritten.
#[test]
fn an_edited_profile_file_is_kept() {
    let home = Home::new();
    import(&home, MONO, "1.0.0", &["panel", "dock"]);
    import(&home, GLASS, "1.0.0", &["dock"]);
    home.data(
        &["profile", "create", "work", "--theme", MONO],
        "profileChange",
    );
    let dir = home.root().join("config/profiles/work");
    let file = dir.join("profile.json");
    let mut mine: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    mine["name"] = "Mine".into();
    let mine = serde_json::to_string(&mine).unwrap();
    fs::write(&file, &mine).unwrap();

    let changed = home.data(
        &["profile", "set-surface", "work", "dock", GLASS],
        "profileChange",
    );
    assert_eq!(changed["profile"]["name"], "Mine");
    let warning = changed["warnings"][0].as_str().unwrap();
    assert!(warning.contains("profile.json.kept"), "{warning}");
    let kept: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.to_string_lossy().contains(".kept"))
        .map(|path| fs::read_to_string(path).unwrap())
        .collect();
    assert_eq!(kept, [mine]);
}
