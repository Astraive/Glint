//! Themes from an address and their updates (MGR-006), through the manager's own
//! commands, against servers on this computer and a core over a real store.
//! What the dialogs show is tested in `apps/desktop/test/source-install.test.tsx`.

#[path = "../../../../crates/glint-sources/tests/support/mod.rs"]
mod remote;
mod support;

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use glint_desktop::bridge::Bridge;
use glint_desktop::discover::DiscoverMode;
use glint_desktop::sources::{Download, Looked, UpdateLook, disclose, import_origin};
use glint_ipc::{PackageInfo, UpdateApproval};
use glint_sources::http::HttpClient;
use glint_storage::GlintPaths;
use remote::repository::{Entry, FILE, Repository};
use remote::{Internet, Reply};
use serde_json::json;
use support::{core, entry, packed, write_theme};

const URL: &str = "https://github.com/someone/night.git";
const ID: &str = "dev.example.night";
const WRITE: &str = "system.audio.write";

struct Fixture {
    internet: Internet,
    paths: GlintPaths,
    bridge: Bridge,
    repository: Repository,
    tmp: tempfile::TempDir,
}

fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let paths = GlintPaths::under_root(tmp.path().join("home")).unwrap();
    paths.ensure_dirs().unwrap();
    let internet = Internet::new();
    let repository = Repository::new(tmp.path().join("night.git"));
    internet.serve_git(
        "github.com/someone/night.git",
        &tmp.path().join("night.git"),
        None,
    );
    let http = HttpClient::through_proxy(&internet.proxy(), &internet.root_der).unwrap();
    Fixture {
        bridge: Bridge::new(paths.clone())
            .with_timeout(Duration::from_secs(5))
            .with_http(http),
        internet,
        paths,
        repository,
        tmp,
    }
}

impl Fixture {
    /// Commit the theme to `main`. Returns the commit.
    fn publish(&self, version: &str, permissions: &[&str]) -> String {
        let dir = self.tmp.path().join(format!("night-{version}"));
        write_theme(&dir, ID, version, permissions);
        let files: Vec<Entry> = ["glint.json", "dist/panel/index.html"]
            .map(|file| (FILE, file.to_owned(), fs::read(dir.join(file)).unwrap()))
            .into();
        self.internet.serve(
            "raw.githubusercontent.com/someone/night/HEAD/glint.json",
            Reply::body(files[0].2.clone()),
        );
        self.repository.commit("main", &files)
    }

    fn private(&self, name: &str) -> PathBuf {
        let folder = self.tmp.path().join(name);
        fs::create_dir(&folder).unwrap();
        folder
    }

    /// Download, review and import what is at [`URL`].
    fn install(&self, folder: &str) -> PackageInfo {
        let found = self
            .bridge
            .download_from(URL, &self.private(folder))
            .unwrap();
        let review = self.bridge.review_file(&found.path).unwrap();
        let origin = Some(import_origin(&found.origin));
        self.bridge
            .import(&found.path, review.digest, origin)
            .unwrap()
            .package
    }

    /// The version in use and its digest.
    fn in_use(&self) -> (String, String) {
        let list = self.bridge.themes().unwrap();
        let active = list.active.unwrap().digest;
        let package = list
            .packages
            .into_iter()
            .find(|package| package.digest == active)
            .unwrap();
        (package.version, active)
    }
}

fn newer(looked: Looked) -> (Download, Box<glint_ipc::ThemeUpdateReply>) {
    match looked {
        Looked::Newer(newer) => newer,
        Looked::Nothing(look) => panic!("{look:?}"),
    }
}

#[test]
fn an_address_is_disclosed_before_anything_is_downloaded() {
    let fixture = fixture();
    fixture.publish("1.0.0", &[]);
    let look = |address| fixture.bridge.look_at(address);

    let theme = look(URL).unwrap();
    assert_eq!((theme.kind, theme.source_kind), ("theme", "git"));
    assert_eq!(
        (theme.address.as_str(), theme.host.as_str()),
        (URL, "github.com")
    );
    assert_eq!(theme.id.as_deref(), Some(ID));
    assert_eq!(theme.version.as_deref(), Some("1.0.0"));
    // Two small files were asked for, and no repository.
    let requests = fixture.internet.requests();
    assert!(
        requests.iter().all(|url| url.starts_with("raw.")),
        "{requests:?}"
    );

    let index = json!({
        "schemaVersion": 1, "registryId": "friend", "name": "A friend's themes",
        "packages": [entry(ID, "Night", "1.0.0", "night.glint", &"0".repeat(64))],
    });
    fixture.internet.serve(
        "raw.githubusercontent.com/friend/themes/stable/lists/registry.json",
        Reply::body(index.to_string()),
    );
    let registry = look("https://github.com/friend/themes.git#stable:lists").unwrap();
    assert_eq!((registry.kind, registry.themes), ("registry", Some(1)));
    assert_eq!(registry.name.as_deref(), Some("A friend's themes"));
    assert_eq!(registry.reference.as_deref(), Some("stable"));
    assert_eq!(registry.directory.as_deref(), Some("lists"));

    // What cannot be known yet is not made up, and nobody is asked.
    fixture.internet.requests();
    let link = look("https://downloads.example/night.glint").unwrap();
    assert_eq!((link.source_kind, link.id), ("artifact-url", None));
    let own = look("https://library.example/night.git").unwrap();
    assert_eq!(
        (own.kind, own.id, own.host.as_str()),
        ("theme", None, "library.example")
    );
    assert!(fixture.internet.requests().is_empty());

    for refused in [
        "http://github.com/a/b.git",
        "./night.glint",
        "",
        "https://me:x@github.com/a/b.git",
    ] {
        let problem = look(refused).unwrap_err();
        assert!(!problem.message.contains("me:x"), "{problem:?}");
    }
    assert!(fixture.internet.requests().is_empty());
}

#[test]
fn a_theme_from_git_is_reviewed_with_its_real_source_and_installed() {
    let fixture = fixture();
    let commit = fixture.publish("1.0.0", &[WRITE]);
    let folder = fixture.private("first");

    // Without a core the download would be for nothing.
    fixture.internet.requests();
    let offline = fixture.bridge.download_from(URL, &folder).unwrap_err();
    assert_eq!(offline.category, "unavailable");
    assert!(fixture.internet.requests().is_empty());

    let server = core(&fixture.paths);
    let found = fixture.bridge.download_from(URL, &folder).unwrap();
    let review = disclose(
        fixture.bridge.review_file(&found.path).unwrap(),
        &found.origin,
    );
    assert_eq!(
        (review.source_kind.as_str(), review.source_locator.as_str()),
        ("git", URL)
    );
    assert!(review.origin.starts_with("git:"), "{}", review.origin);
    assert!(review.permissions.iter().any(|asked| asked.id == WRITE));
    assert!(review.permissions.iter().all(|asked| !asked.granted));
    assert!(!review.installed);
    assert!(fixture.bridge.themes().unwrap().packages.is_empty());

    let origin = Some(import_origin(&found.origin));
    let installed = fixture
        .bridge
        .import(&found.path, review.digest, origin)
        .unwrap()
        .package;
    assert_eq!(installed.commit.as_ref(), Some(&commit));
    assert_eq!(installed.source_locator, URL);

    // `packages.allow_external_git = false` holds here too.
    let config = "[packages]\nallow_external_git = false\n";
    fs::write(fixture.paths.config_file(), config).unwrap();
    let second = fixture.private("second");
    let refused = fixture.bridge.download_from(URL, &second).unwrap_err();
    assert_eq!(refused.code, "GLINT_DESKTOP_GIT_NOT_ALLOWED");
    assert_eq!(refused.category, "permission-denied");
    server.stop();
}

#[test]
fn an_update_changes_nothing_until_every_new_permission_has_a_yes() {
    let fixture = fixture();
    let server = core(&fixture.paths);
    fixture.publish("1.0.0", &[]);
    let old = fixture.install("first").digest;
    fixture.bridge.use_theme(old.clone()).unwrap();
    let nothing = fixture
        .bridge
        .look_for_update(&old, &fixture.private("same"))
        .unwrap();
    assert!(matches!(nothing, Looked::Nothing(UpdateLook::Current)));

    fixture.publish("1.1.0", &[WRITE]);
    let folder = fixture.private("newer");
    let (file, update) = newer(fixture.bridge.look_for_update(&old, &folder).unwrap());
    assert_eq!(
        (update.from.version.as_str(), update.to.version.as_str()),
        ("1.0.0", "1.1.0")
    );
    assert_eq!(update.added, [WRITE]);
    assert_eq!(update.to.source_locator, URL);
    assert!(!update.applied);
    let panel = &update.profiles[0].surfaces;
    let panel = panel
        .iter()
        .find(|change| change.surface == "panel")
        .unwrap();
    assert_eq!(panel.effect, "updated");

    // Both beside each other, before it is installed.
    let preview = fixture
        .bridge
        .preview(std::slice::from_ref(&old), Some(&file), "windows")
        .unwrap();
    let state = preview.state();
    assert_eq!(state["desktops"][0]["title"], format!("{ID} 1.0.0"));
    assert_eq!(state["desktops"][1]["title"], format!("{ID} 1.1.0"));
    drop(preview);

    // No answer, an answer without the permission, and one for another file.
    let answer = |digest: &str, permissions: &[&str]| {
        fixture.bridge.update(
            &old,
            Some(&file),
            Some(UpdateApproval {
                digest: digest.to_owned(),
                permissions: permissions.iter().map(|id| (*id).to_owned()).collect(),
            }),
        )
    };
    let refused = answer(&update.to.digest, &[]).unwrap_err();
    assert_eq!(refused.code, "GLINT_DAEMON_PERMISSION_NOT_APPROVED");
    assert_eq!(refused.category, "permission-denied");
    assert!(answer(&"0".repeat(64), &[WRITE]).is_err());
    assert_eq!(fixture.in_use(), ("1.0.0".to_owned(), old.clone()));
    assert_eq!(fixture.bridge.themes().unwrap().packages.len(), 1);

    let done = answer(&update.to.digest, &[WRITE]).unwrap();
    assert!(done.applied);
    let new = update.to.digest.clone();
    assert_eq!(fixture.in_use(), ("1.1.0".to_owned(), new.clone()));

    // The way back: listed, shown first, then made.
    let from = |digest: &str| {
        let packages = fixture.bridge.themes().unwrap().packages;
        let package = packages
            .into_iter()
            .find(|package| package.digest == digest);
        package.unwrap().updated_from
    };
    assert_eq!(from(&new).as_deref(), Some("1.0.0"));
    let back = fixture.bridge.update(&new, None, None).unwrap();
    assert_eq!((back.to.version.as_str(), back.applied), ("1.0.0", false));
    assert_eq!(fixture.in_use().0, "1.1.0");
    let approval = UpdateApproval {
        digest: back.to.digest,
        permissions: Vec::new(),
    };
    assert!(
        fixture
            .bridge
            .update(&new, None, Some(approval))
            .unwrap()
            .applied
    );
    assert_eq!(from(&new), None);
    assert_eq!(fixture.in_use(), ("1.0.0".to_owned(), old));
    server.stop();
}

/// The way back says which permission it would switch on again, and does so only
/// after a yes to it.
#[test]
fn going_back_allows_a_permission_again_only_after_a_yes() {
    let fixture = fixture();
    let server = core(&fixture.paths);
    fixture.publish("1.0.0", &[]);
    let first = fixture.install("first").digest;
    fixture.bridge.use_theme(first.clone()).unwrap();
    // Each release and what it asks for: the last one does without.
    let update = |from: &str, version: &str, asks: &[&str]| {
        fixture.publish(version, asks);
        let folder = fixture.private(version);
        let (file, look) = newer(fixture.bridge.look_for_update(from, &folder).unwrap());
        let approval = UpdateApproval {
            digest: look.to.digest.clone(),
            permissions: [look.kept, look.added].concat(),
        };
        let done = fixture.bridge.update(from, Some(&file), Some(approval));
        assert!(done.unwrap().applied);
        look.to.digest
    };
    let second = update(&first, "1.1.0", &[WRITE]);
    let third = update(&second, "1.2.0", &[]);

    let go_back = |approval| fixture.bridge.update(&third, None, approval).unwrap();
    let back = go_back(None);
    assert!(back.added.is_empty());
    assert_eq!(back.restored, [WRITE]);
    let done = go_back(Some(UpdateApproval {
        digest: second.clone(),
        permissions: back.kept,
    }));
    assert!(done.restored.is_empty());
    let review = fixture.bridge.review_installed(&second).unwrap();
    assert!(review.permissions.iter().all(|asked| !asked.granted));
    assert_eq!(fixture.in_use(), ("1.1.0".to_owned(), second));
    server.stop();
}

#[test]
fn a_registry_is_added_only_after_its_list_was_read() {
    let fixture = fixture();
    fixture.publish("1.0.0", &[]);
    let add = |name, address| fixture.bridge.add_registry(name, address);
    let theme = add("someone", URL).unwrap_err();
    assert_eq!(theme.code, "GLINT_REGISTRY_THEME_SOURCE");
    assert!(!fixture.paths.config_file().exists());

    let (archive, sha256) = packed("official.night", "1.0.0", &[]);
    let index = json!({
        "schemaVersion": 1, "registryId": "official", "name": "Glint Library",
        "packages": [entry("official.night", "Official Night", "1.0.0", "night.glint", &sha256)],
    });
    let base = "raw.githubusercontent.com/friend/themes/HEAD";
    fixture.internet.serve(
        &format!("{base}/registry.json"),
        Reply::body(index.to_string()),
    );
    fixture
        .internet
        .serve(&format!("{base}/night.glint"), Reply::body(archive));
    let address = "https://github.com/friend/themes.git";
    assert_eq!(
        add("official", address).unwrap_err().code,
        "GLINT_REGISTRY_ALREADY_EXISTS"
    );
    add("friend", address).unwrap();
    let lists = fixture.bridge.discover(DiscoverMode::Cached).unwrap();
    let [official, friend] = lists.registries.as_slice() else {
        panic!("{lists:?}");
    };
    // It calls itself the official one, and is not (MGR-013).
    assert_eq!(friend.title.as_deref(), Some("Glint Library"));
    assert!(official.official && !friend.official);
    // Not even when it takes the name.
    let config =
        "[registries.official]\ntype = \"git\"\nurl = \"https://github.com/friend/themes.git\"\n";
    fs::write(fixture.paths.config_file(), config).unwrap();
    let lists = fixture.bridge.discover(DiscoverMode::Cached).unwrap();
    assert!(lists.registries.iter().all(|registry| !registry.official));
}
