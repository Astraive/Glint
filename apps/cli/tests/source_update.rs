//! `glint theme update` (INS-008) with the real binary against a server that
//! stands in for GitHub, without and with a core running: look, compare, ask,
//! switch, go back.
//!
//! `SSL_CERT_FILE`, which makes the binary trust that server, exists on Linux
//! only; `crates/glint-daemon/tests/source_update.rs` covers what the update
//! does on every system. Run with `cargo test -p glint-cli --test source_update`.

#![cfg(target_os = "linux")]

#[path = "../../../crates/glint-sources/tests/support/mod.rs"]
mod remote;
#[path = "support/online.rs"]
mod server;
mod support;

use std::fs;

use remote::Reply;
use remote::repository::Repository;
use serde_json::{Value, json};
use server::*;
use support::daemon::Daemon;

const USAGE: i32 = 2;
const PERMISSION_DENIED: i32 = 5;
const NOT_FOUND: i32 = 7;
const WRITE: &str = "system.audio.write";

/// Let the official library list `versions` of Mono, each with these
/// permissions.
fn list(fixture: &Fixture, versions: &[(&str, &[&str])]) {
    let library = format!("{RAW}/Astraive/glint-library/main");
    let mut entries = Vec::new();
    for (version, permissions) in versions {
        let (archive, sha256) =
            theme_that_may(&fixture.home, "official.mono", version, permissions);
        let path = format!("themes/mono-{version}.glint");
        fixture
            .internet
            .serve(&format!("{library}/{path}"), Reply::body(archive));
        entries.push(entry("official.mono", "Mono", version, &path, &sha256));
    }
    let index = json!({
        "schemaVersion": 1, "registryId": "official", "name": "official", "packages": entries,
    });
    fixture.internet.serve(
        &format!("{library}/registry.json"),
        Reply::body(index.to_string()),
    );
}

fn active(fixture: &Fixture) -> Value {
    let list = fixture.glint(&["theme", "list"], OK, Some("themeList"));
    let packages = list["data"]["packages"].as_array().unwrap();
    let active: Vec<&Value> = packages.iter().filter(|p| p["active"] == true).collect();
    assert_eq!(active.len(), 1, "{list}");
    active[0].clone()
}

#[test]
fn an_update_is_shown_approved_made_and_taken_back() {
    for with_core in [false, true] {
        let (fixture, old) = Fixture::new();
        let core = with_core.then(|| Daemon::start(&fixture.home.root()));
        let route = if with_core { "daemon" } else { "offline" };
        fixture.glint(&["theme", "install", "official/mono"], OK, None);
        fixture.glint(&["theme", "use", "official.mono"], OK, None);
        let update = ["theme", "update", "official.mono"];
        let same = fixture.glint(&update, OK, Some("themeUpdate"));
        assert_eq!(same["data"]["state"], "current");

        list(&fixture, &[("1.1.0", &["surface.panel", WRITE])]);
        let before = fixture.home.state();
        let asked = fixture.glint(&update, USAGE, None);
        assert_eq!(asked["error"]["code"], "GLINT_CLI_CONFIRMATION_REQUIRED");
        let shown = &asked["error"]["details"]["update"];
        assert_eq!(shown["state"], "available");
        assert_eq!(shown["from"]["digest"], old);
        assert_eq!(shown["to"]["version"], "1.1.0");
        assert_eq!(shown["permissions"]["added"][0]["id"], WRITE);
        assert_eq!(shown["permissions"]["added"][0]["access"], "write");
        let profile = &shown["profiles"][0];
        assert_eq!(profile["active"], true);
        let panel = profile["surfaces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|surface| surface["surface"] == "panel")
            .unwrap();
        assert_eq!(panel["before"], "official.mono@1.0.0");
        assert_eq!(panel["after"], "official.mono@1.1.0");
        assert_eq!(panel["effect"], "updated");

        let yes = [&update[..], &["--yes"]].concat();
        let refused = fixture.glint(&yes, PERMISSION_DENIED, None);
        assert_eq!(
            refused["error"]["code"],
            "GLINT_DAEMON_PERMISSION_NOT_APPROVED"
        );
        assert_eq!(fixture.home.state(), before, "refused: nothing changed");

        let allowed = [&yes[..], &["--allow", WRITE]].concat();
        let done = fixture.glint(&allowed, OK, Some("themeUpdate"));
        assert_eq!(done["data"]["state"], "updated");
        assert_eq!(done["data"]["route"], route);
        assert_eq!(active(&fixture)["version"], "1.1.0");
        let grants = fixture.glint(&["permissions", "list"], OK, Some("permissionGrants"));
        assert_eq!(grants["data"]["grants"][0]["permission"], WRITE);
        assert_eq!(grants["data"]["grants"][0]["theme"]["version"], "1.1.0");

        let undo = ["theme", "update", "--undo", "official.mono"];
        let undone = fixture.glint(&undo, OK, Some("themeUpdate"));
        assert_eq!(undone["data"]["state"], "undone");
        assert_eq!(active(&fixture)["digest"], old);
        assert_eq!(
            fixture.error(&undo, NOT_FOUND),
            "GLINT_DAEMON_NO_EARLIER_RELEASE"
        );
        // The profile is on 1.0.0 again, so 1.1.0 is an update again.
        let check = ["theme", "update", "--check"];
        let found = fixture.glint(&check, OK, Some("themeUpdateCheck"));
        assert_eq!(found["data"]["themes"][0]["state"], "available");
        let downloads = fixture.home.root().join("cache/downloads");
        assert_eq!(fs::read_dir(downloads).unwrap().count(), 0);
        drop(core);
    }
}

/// A permission that the newer version did not ask for is not switched on again
/// by going back, unless the user says so.
#[test]
fn going_back_asks_before_it_allows_a_permission_again() {
    for with_core in [false, true] {
        let (fixture, _) = Fixture::new();
        let core = with_core.then(|| Daemon::start(&fixture.home.root()));
        fixture.glint(&["theme", "install", "official/mono"], OK, None);
        fixture.glint(&["theme", "use", "official.mono"], OK, None);
        let update = ["theme", "update", "official.mono", "--yes"];
        list(&fixture, &[("1.1.0", &["surface.panel", WRITE])]);
        let allowed = [&update[..], &["--allow", WRITE]].concat();
        fixture.glint(&allowed, OK, None);
        list(&fixture, &[("1.2.0", &["surface.panel"])]);
        fixture.glint(&update, OK, None);
        let before = fixture.home.state();

        let undo = ["theme", "update", "--undo", "official.mono"];
        let asked = fixture.glint(&undo, USAGE, None);
        assert_eq!(asked["error"]["code"], "GLINT_CLI_CONFIRMATION_REQUIRED");
        let shown = &asked["error"]["details"]["update"]["permissions"];
        assert_eq!(shown["restored"][0]["id"], WRITE);
        assert_eq!(shown["added"], json!([]));
        let revert = fixture.error(&["theme", "revert"], PERMISSION_DENIED);
        assert_eq!(revert, "GLINT_DAEMON_PERMISSION_NOT_APPROVED");
        assert_eq!(fixture.home.state(), before, "asking changes nothing");

        // One route says yes to it, the other one leaves it off.
        let mut answer = [&undo[..], &["--yes"]].concat();
        if with_core {
            answer.extend(["--allow", WRITE]);
        }
        let undone = fixture.glint(&answer, OK, Some("themeUpdate"));
        assert_eq!(undone["data"]["state"], "undone");
        assert_eq!(active(&fixture)["version"], "1.1.0");
        let back = undone["data"]["permissions"]["restored"]
            .as_array()
            .unwrap();
        assert_eq!(back.len(), usize::from(with_core));
        let list = fixture.glint(&["permissions", "list"], OK, Some("permissionGrants"));
        let grants = list["data"]["grants"].as_array().unwrap();
        assert_eq!(grants.len(), usize::from(with_core), "{list}");
        drop(core);
    }
}

/// PRF-007: a theme that its registry no longer has stays as it is.
#[test]
fn a_theme_that_was_deleted_at_its_source_stays() {
    let (fixture, old) = Fixture::new();
    fixture.glint(&["theme", "install", "official/mono"], OK, None);
    fixture.glint(&["theme", "use", "official.mono"], OK, None);
    let before = fixture.home.state();
    list(&fixture, &[]);
    for args in [
        &["theme", "update", "official.mono"][..],
        &["theme", "update", "--check", "official.mono"],
    ] {
        assert_eq!(
            fixture.error(args, NOT_FOUND),
            "GLINT_REGISTRY_PACKAGE_NOT_FOUND"
        );
    }
    let (_, error) = fixture.refused(&["theme", "remove", "official.mono"]);
    assert_eq!(error["code"], "GLINT_INSTALL_IN_USE");
    assert_eq!(fixture.home.state(), before);
    assert_eq!(active(&fixture)["digest"], old);
}

/// Git: the pinned commit is compared, and a branch that moved without a new
/// version is no update.
#[test]
fn a_moved_branch_is_an_update_only_with_a_new_version() {
    let (fixture, _) = Fixture::new();
    let home = &fixture.home;
    let id = "dev.me.midnight";
    let repository = Repository::new(home.work().join("midnight.git"));
    let address = "github.com/me/midnight.git";
    fixture.internet.serve_git(address, &repository.dir, None);
    theme(home, id, "1.0.0");
    let first = repository.commit("main", &files(home, "", id, "1.0.0"));
    let source = format!("https://{address}#main");
    fixture.glint(&["theme", "install", &source], OK, None);
    fixture.glint(&["theme", "use", id], OK, None);

    // Another commit with other content under the same version.
    theme_that_may(home, id, "1.0.0", &["surface.panel", WRITE]);
    repository.commit("main", &files(home, "", id, "1.0.0"));
    let update = ["theme", "update", id, "--yes"];
    let moved = fixture.glint(&update, OK, Some("themeUpdate"));
    assert_eq!(moved["data"]["state"], "changed");
    assert_eq!(active(&fixture)["source"]["commit"], first);

    theme(home, id, "1.1.0");
    let second = repository.commit("main", &files(home, "", id, "1.1.0"));
    let done = fixture.glint(&update, OK, Some("themeUpdate"));
    assert_eq!(done["data"]["state"], "updated");
    let now = active(&fixture);
    assert_eq!(now["version"], "1.1.0");
    assert_eq!(now["source"]["commit"], second);

    // Themes from registries only: its server is not even asked.
    let config = home.root().join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("config.toml"),
        "[packages]\nallow_external_git = false\n",
    )
    .unwrap();
    fixture.internet.requests();
    assert_eq!(
        fixture.error(&update, PERMISSION_DENIED),
        "GLINT_CLI_GIT_NOT_ALLOWED"
    );
    assert!(fixture.internet.requests().is_empty(), "nobody is asked");
}

/// A file has no source, and says so.
#[test]
fn a_local_archive_has_no_update_source() {
    let (fixture, _) = Fixture::new();
    theme(&fixture.home, "dev.me.file", "1.0.0");
    let file = fixture.home.work().join("dev.me.file-1.0.0.glint");
    fixture.glint(&["theme", "import", file.to_str().unwrap()], OK, None);
    fixture.internet.requests();
    let before = fixture.home.state();
    let update = ["theme", "update", "dev.me.file", "--yes"];
    assert_eq!(
        fixture.error(&update, NOT_FOUND),
        "GLINT_CLI_NO_UPDATE_SOURCE"
    );
    assert!(fixture.internet.requests().is_empty(), "nobody is asked");
    assert_eq!(fixture.home.state(), before);
}
