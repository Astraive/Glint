//! The Discover commands against registries on this computer that can be
//! taken offline (MGR-005), with an in-process core that only records what it
//! is asked. Nothing leaves the computer.

#[path = "../../../../crates/glint-sources/tests/support/mod.rs"]
mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use glint_desktop::bridge::Bridge;
use glint_desktop::discover::{DiscoverMode, RegistryList};
use glint_ipc::{
    Control, CoreSnapshot, GlintRequest, Hub, IpcError, ResponseBody, ServerOptions,
    ThemeReviewReply, serve,
};
use glint_sources::http::HttpClient;
use glint_storage::GlintPaths;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use support::{Internet, Reply};

const LIBRARY: &str = "raw.githubusercontent.com/Astraive/glint-library/main";
const ARCHIVE: &[u8] = b"the core reads it, not the manager";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nnot really an image";

fn entry(id: &str, name: &str, path: &str, platforms: &[&str]) -> Value {
    let digest: String = Sha256::digest(ARCHIVE)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    json!({
        "id": id, "kind": "theme", "name": name, "version": "1.0.0", "path": path,
        "preview": format!("previews/{id}.png"), "platforms": platforms,
        "integrity": format!("sha256:{digest}"),
    })
}

struct Fixture {
    internet: Internet,
    paths: GlintPaths,
    bridge: Bridge,
    _home: tempfile::TempDir,
}

/// The official registry with two themes, and a second one that is down.
fn fixture() -> Fixture {
    let home = tempfile::tempdir().unwrap();
    let paths = GlintPaths::under_root(home.path()).unwrap();
    paths.ensure_dirs().unwrap();
    std::fs::write(
        paths.config_file(),
        "[registries.a-friend]\ntype = \"git\"\nurl = \"https://github.com/friend/themes.git\"\n",
    )
    .unwrap();
    let internet = Internet::new();
    let index = json!({
        "schemaVersion": 1, "registryId": "official", "name": "Fixture library",
        "packages": [
            entry("official.mono", "Mono", "themes/mono.glint", &["windows", "linux", "macos"]),
            entry("official.carbon", "Carbon", "themes/carbon", &["linux"]),
        ],
    });
    internet.serve(
        &format!("{LIBRARY}/registry.json"),
        Reply::body(index.to_string()),
    );
    internet.serve(
        "raw.githubusercontent.com/friend/themes/HEAD/registry.json",
        Reply::Status(503),
    );
    internet.serve(
        &format!("{LIBRARY}/previews/official.mono.png"),
        Reply::body(PNG),
    );
    internet.serve(
        &format!("{LIBRARY}/themes/mono.glint"),
        Reply::body(ARCHIVE),
    );
    let http = HttpClient::through_proxy(&internet.proxy(), &internet.root_der).unwrap();
    Fixture {
        bridge: Bridge::new(paths.clone())
            .with_timeout(Duration::from_millis(500))
            .with_http(http),
        internet,
        paths,
        _home: home,
    }
}

fn lists(fixture: &Fixture, mode: DiscoverMode) -> Vec<RegistryList> {
    fixture.bridge.discover(mode).unwrap().registries
}

fn ids(list: &RegistryList) -> Vec<&str> {
    list.themes.iter().map(|theme| theme.id.as_str()).collect()
}

#[test]
fn every_registry_answers_for_itself_and_keeps_its_last_list_offline() {
    let mut fixture = fixture();
    // Before anything was synced the page has names and no lists, and asking
    // for what is on this computer uses no network.
    let before = lists(&fixture, DiscoverMode::Cached);
    assert_eq!(before[0].name, "official");
    assert_eq!(before[0].state, None);
    assert_eq!(before[0].problem, None);
    assert!(fixture.internet.requests().is_empty());

    let current = lists(&fixture, DiscoverMode::Current);
    let [official, friend] = current.as_slice() else {
        panic!("{current:?}");
    };
    assert!(official.default && !friend.default);
    assert_eq!(official.state, Some("updated"));
    assert_eq!(official.title.as_deref(), Some("Fixture library"));
    assert_eq!(ids(official), ["official.carbon", "official.mono"]);
    assert_eq!(official.themes[0].platforms, ["linux"]);
    assert!(!official.themes[0].archive && official.themes[1].archive);
    assert!(official.synced_at.is_some() && official.problem.is_none());
    // The other one failed on its own, with its reason.
    assert_eq!((friend.state, friend.themes.len()), (None, 0));
    let problem = friend.problem.as_ref().unwrap();
    assert_eq!(problem.code, "GLINT_REGISTRY_DOWNLOAD_FAILED");
    assert_eq!(problem.category, "unavailable");
    assert_eq!(problem.failure.as_deref(), Some("download-failed"));
    // Two indexes, no theme and no picture.
    assert_eq!(fixture.internet.requests().len(), 2);

    fixture.internet.disconnect();
    let offline = lists(&fixture, DiscoverMode::Refresh);
    assert_eq!(offline[0].state, Some("stale"));
    assert_eq!(ids(&offline[0]), ids(official));
    assert_eq!(offline[0].synced_at, official.synced_at);
    let problem = offline[0].problem.as_ref().unwrap();
    assert_eq!(problem.code, "GLINT_REGISTRY_OFFLINE");
}

#[test]
fn one_picture_is_downloaded_when_it_is_asked_for() {
    let fixture = fixture();
    lists(&fixture, DiscoverMode::Current);
    fixture.internet.requests();
    let preview = |id| fixture.bridge.registry_image("official", id, "1.0.0");
    assert_eq!(preview("official.mono").unwrap(), PNG);
    assert_eq!(
        fixture.internet.requests(),
        [format!("{LIBRARY}/previews/official.mono.png")]
    );
    assert_eq!(preview("official.mono").unwrap(), PNG);
    assert!(fixture.internet.requests().is_empty(), "it is cached");

    let missing = preview("official.carbon").unwrap_err();
    assert_eq!(missing.code, "GLINT_REGISTRY_INVALID_PREVIEW");
    let unlisted = preview("official.other").unwrap_err();
    assert_eq!(unlisted.code, "GLINT_REGISTRY_PACKAGE_NOT_FOUND");
}

/// SRC-007: what was listed stays, and no list, picture or theme is asked for.
#[test]
fn with_network_offline_no_server_is_asked() {
    let fixture = fixture();
    lists(&fixture, DiscoverMode::Current);
    fixture.internet.requests();
    std::fs::write(fixture.paths.config_file(), "[network]\noffline = true\n").unwrap();

    let refreshed = lists(&fixture, DiscoverMode::Refresh);
    assert_eq!(refreshed[0].state, Some("stale"));
    assert_eq!(ids(&refreshed[0]), ["official.carbon", "official.mono"]);
    let problem = refreshed[0].problem.as_ref().unwrap();
    assert_eq!(problem.code, "GLINT_REGISTRY_OFFLINE");
    assert!(problem.message.contains("network.offline"), "{problem:?}");
    let picture = fixture
        .bridge
        .registry_image("official", "official.mono", "1.0.0")
        .unwrap_err();
    assert_eq!(picture.code, "GLINT_REGISTRY_OFFLINE");

    let server = serve(
        &fixture.paths,
        Arc::new(Hub::new(CoreSnapshot::new(1))),
        Arc::new(Recording(Mutex::default())),
        ServerOptions::named("glint-test/0"),
    )
    .unwrap();
    let folder = tempfile::tempdir().unwrap();
    let get = || {
        fixture
            .bridge
            .download("official", "official.mono", "1.0.0", folder.path())
    };
    assert_eq!(get().unwrap_err().code, "GLINT_SOURCE_OFFLINE");
    assert!(fixture.internet.requests().is_empty());

    // The setting counts from the next click on.
    std::fs::write(fixture.paths.config_file(), "").unwrap();
    assert!(get().is_ok());
    assert_eq!(fixture.internet.requests().len(), 1);
    server.stop();
}

/// A core that calls every file Mono 1.0.0 and records the imports.
struct Recording(Mutex<Vec<GlintRequest>>);

impl Control for Recording {
    fn shutdown(&self) -> Result<bool, IpcError> {
        panic!("only on the user's word");
    }

    fn operate(&self, request: &GlintRequest) -> Result<ResponseBody, IpcError> {
        self.0.lock().unwrap().push(request.clone());
        Ok(ResponseBody::ThemeReviewed(Box::new(review())))
    }
}

fn review() -> ThemeReviewReply {
    serde_json::from_value(json!({
        "id": "official.mono", "version": "1.0.0", "name": "Mono",
        "publisher": { "name": "Fixture Author" }, "license": "MIT",
        "digest": "0".repeat(64), "size": 1, "origin": "local",
        "source_kind": "local-archive", "source_locator": "/tmp/x.glint",
        "signing": "unsigned", "platforms": ["windows"], "host": "windows",
        "permissions": [], "profile_id": "default", "installed": false,
    }))
    .unwrap()
}

#[test]
fn a_picked_theme_is_downloaded_checked_and_keeps_its_origin() {
    let fixture = fixture();
    lists(&fixture, DiscoverMode::Current);
    fixture.internet.requests();
    let folder = tempfile::tempdir().unwrap();
    let get = |id| {
        fixture
            .bridge
            .download("official", id, "1.0.0", folder.path())
    };
    let files = || std::fs::read_dir(folder.path()).unwrap().count();

    // Without a core the download would be for nothing.
    assert_eq!(get("official.mono").unwrap_err().category, "unavailable");
    assert!(fixture.internet.requests().is_empty());

    let core = Arc::new(Recording(Mutex::default()));
    let server = serve(
        &fixture.paths,
        Arc::new(Hub::new(CoreSnapshot::new(1))),
        core.clone(),
        ServerOptions::named("glint-test/0"),
    )
    .unwrap();

    let directory = get("official.carbon").unwrap_err();
    assert_eq!(directory.code, "GLINT_SOURCE_UNSUPPORTED");
    assert_eq!(directory.category, "unsupported");

    let (path, listed) = get("official.mono").unwrap();
    assert!(path.ends_with("official.mono-1.0.0.glint"));
    assert_eq!(std::fs::read(&path).unwrap(), ARCHIVE);
    assert_eq!(files(), 1);

    // The review names the registry, not the temporary file.
    let shown = listed
        .check(fixture.bridge.review_file(&path).unwrap())
        .unwrap();
    assert_eq!(shown.source_kind, "registry");
    assert_eq!(
        shown.source_locator,
        "https://github.com/Astraive/glint-library.git"
    );
    assert!(shown.origin.starts_with("registry:https://"), "{shown:?}");
    // A registry that lists another package than it serves is refused.
    let mut other = review();
    other.version = "2.0.0".to_owned();
    let refused = listed.check(other).unwrap_err();
    assert_eq!(refused.code, "GLINT_REGISTRY_NOT_AS_LISTED");

    // The import carries where it came from; this core's answer is no import.
    let answer = fixture
        .bridge
        .import(&path, "0".repeat(64), Some(listed.origin()));
    assert_eq!(answer.unwrap_err().code, "GLINT_DESKTOP_BRIDGE_FAILED");
    let asked = core.0.lock().unwrap().clone();
    let Some(GlintRequest::ThemeImport { origin, .. }) = asked.last() else {
        panic!("{asked:?}");
    };
    assert_eq!(
        serde_json::to_value(origin).unwrap(),
        json!({
            "kind": "registry", "name": "official",
            "url": "https://github.com/Astraive/glint-library.git",
        })
    );

    // Another file than the list says is refused and leaves nothing behind.
    std::fs::remove_file(&path).unwrap();
    fixture.internet.serve(
        &format!("{LIBRARY}/themes/mono.glint"),
        Reply::body(b"changed".as_slice()),
    );
    let changed = get("official.mono").unwrap_err();
    assert_eq!(changed.code, "GLINT_SOURCE_HASH_MISMATCH");
    assert_eq!(changed.failure.as_deref(), Some("hash-mismatch"));
    assert_eq!(files(), 0);
    server.stop();
}
