//! The registry client against a server on this computer that can be taken
//! offline (REG-001, REG-004): what is downloaded, what is kept, and what is
//! listed without a network.
//!
//! Run with `cargo test -p glint-registry --test registry`.

#[path = "../../glint-sources/tests/support/mod.rs"]
mod support;

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use glint_registry::{
    ListingState, Registry, RegistryClient, RegistryConfig, RegistryErrorCode as C, find, newest,
    search,
};
use glint_sources::http::HttpClient;
use glint_storage::GlintPaths;
use serde_json::{Value, json};
use support::{Internet, Reply, header};

const INDEX: &str = "raw.githubusercontent.com/Astraive/glint-library/main/registry.json";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nnot really an image";

fn entry(id: &str, name: &str, version: &str) -> Value {
    json!({
        "id": id, "kind": "theme", "name": name, "version": version,
        "path": format!("themes/{id}-{version}.glint"),
        "preview": format!("previews/{id}.png"),
        "platforms": ["windows", "linux", "macos"],
        "integrity": format!("sha256:{:064x}", id.len() + version.len()),
    })
}

fn index(packages: &[Value]) -> String {
    json!({
        "schemaVersion": 1, "registryId": "official", "name": "Fixture library",
        "packages": packages,
    })
    .to_string()
}

struct Fixture {
    internet: Internet,
    home: tempfile::TempDir,
    config: RegistryConfig,
}

impl Fixture {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let paths = GlintPaths::under_root(home.path()).unwrap();
        Self {
            internet: Internet::new(),
            config: RegistryConfig::load(&paths).unwrap(),
            home,
        }
    }

    fn paths(&self) -> GlintPaths {
        GlintPaths::under_root(self.home.path()).unwrap()
    }

    fn client(&self) -> RegistryClient {
        let http =
            HttpClient::through_proxy(&self.internet.proxy(), &self.internet.root_der).unwrap();
        RegistryClient::new(http, &self.paths(), &self.config)
    }

    fn official(&self) -> &Registry {
        self.config.get("official").unwrap()
    }

    fn cache_file(&self) -> PathBuf {
        self.paths()
            .cache_dir()
            .join("registries/official/index.json")
    }

    /// Make the cached index look `seconds` older (or younger, below zero).
    fn age(&self, seconds: i64) {
        let text = fs::read_to_string(self.cache_file()).unwrap();
        let mut cache: Value = serde_json::from_str(&text).unwrap();
        let synced = cache["syncedAt"].as_i64().unwrap();
        cache["syncedAt"] = json!(synced - seconds);
        fs::write(self.cache_file(), cache.to_string()).unwrap();
    }
}

#[test]
fn an_index_is_downloaded_once_and_then_only_asked_about() {
    let fixture = Fixture::new();
    let mono = index(&[entry("official.mono", "Mono", "1.0.0")]);
    fixture.internet.serve(INDEX, Reply::tagged(mono, "one"));
    let client = fixture.client();

    assert_eq!(client.cached("official", fixture.official()), None);
    let listing = client.list("official", fixture.official()).unwrap();
    assert_eq!(listing.state, ListingState::Updated);
    assert_eq!(listing.index.packages[0].id, "official.mono");
    assert_eq!(listing.problem, None);
    // One small file: no clone, no theme, no preview.
    assert_eq!(fixture.internet.requests(), [INDEX]);

    // Within the TTL nobody is asked.
    let listing = client.list("official", fixture.official()).unwrap();
    assert_eq!(listing.state, ListingState::Cached);
    assert!(fixture.internet.requests().is_empty());

    // After it the server is asked whether the index changed.
    fixture.age(24 * 3600 + 1);
    let listing = client.list("official", fixture.official()).unwrap();
    assert_eq!(listing.state, ListingState::Unchanged);
    assert_eq!(listing.index.packages[0].id, "official.mono");
    let heads = fixture.internet.heads();
    assert_eq!(heads.len(), 1);
    assert_eq!(
        header(&heads[0].1, "if-none-match").as_deref(),
        Some("\"one\"")
    );
    // Its answer starts the TTL again.
    assert_eq!(
        client.list("official", fixture.official()).unwrap().state,
        ListingState::Cached
    );

    // An explicit refresh always asks, and a changed index replaces the old.
    let carbon = index(&[entry("official.carbon", "Carbon", "1.0.0")]);
    fixture.internet.serve(INDEX, Reply::tagged(carbon, "two"));
    let listing = client.refresh("official", fixture.official()).unwrap();
    assert_eq!(listing.state, ListingState::Updated);
    assert_eq!(listing.index.packages[0].id, "official.carbon");
    let cached = client.cached("official", fixture.official()).unwrap();
    assert_eq!(cached.index, listing.index);

    // A clock that was set back does not make an index current for ever.
    fixture.age(-3600);
    fixture.internet.requests();
    client.list("official", fixture.official()).unwrap();
    assert_eq!(fixture.internet.requests(), [INDEX]);
}

#[test]
fn without_a_network_the_cached_index_is_listed() {
    let mut fixture = Fixture::new();
    fixture.internet.disconnect();
    // Never synced: there is nothing to list, and that is what it says.
    let error = fixture
        .client()
        .list("official", fixture.official())
        .unwrap_err();
    assert_eq!(error.code(), C::Offline, "{error}");
    assert!(!fixture.cache_file().exists());

    fixture.internet.connect();
    let mono = index(&[entry("official.mono", "Mono", "1.0.0")]);
    fixture.internet.serve(INDEX, Reply::body(mono));
    fixture
        .client()
        .list("official", fixture.official())
        .unwrap();

    fixture.internet.disconnect();
    let client = fixture.client();
    assert_eq!(
        client.list("official", fixture.official()).unwrap().state,
        ListingState::Cached,
        "current, so nobody noticed"
    );
    fixture.age(24 * 3600 + 1);
    let listing = client.list("official", fixture.official()).unwrap();
    assert_eq!(listing.state, ListingState::Stale);
    assert_eq!(listing.problem.unwrap().code(), C::Offline);
    assert_eq!(listing.index.packages[0].id, "official.mono");
    let age = listing.synced_at.elapsed().unwrap();
    assert!(
        age > Duration::from_secs(24 * 3600),
        "it says how old it is"
    );
    // An explicit refresh says that it failed, and keeps the cache.
    assert_eq!(
        client
            .refresh("official", fixture.official())
            .unwrap_err()
            .code(),
        C::Offline
    );
    assert!(client.cached("official", fixture.official()).is_some());

    fixture.internet.connect();
    let client = fixture.client();
    assert_eq!(
        client.list("official", fixture.official()).unwrap().state,
        ListingState::Updated
    );
}

#[test]
fn a_bad_answer_has_its_own_code_and_never_replaces_a_good_index() {
    let fixture = Fixture::new();
    let client = fixture.client();
    let refresh = || {
        client
            .refresh("official", fixture.official())
            .unwrap_err()
            .code()
    };
    let answers = [
        (Reply::Status(404), C::NoIndex),
        (Reply::Status(403), C::AuthRequired),
        (Reply::Status(503), C::DownloadFailed),
        (Reply::Truncated(b"{".to_vec()), C::DownloadFailed),
        (Reply::Endless, C::TooLarge),
        (Reply::body("<!doctype html>"), C::InvalidIndex),
        (Reply::body([0xff, 0xfe]), C::InvalidIndex),
        (
            Reply::body(index(&[json!({ "id": "official.mono" })])),
            C::InvalidIndex,
        ),
        (
            Reply::Redirect("http://library.example/registry.json".into()),
            C::AddressRefused,
        ),
    ];
    for (reply, code) in answers.clone() {
        fixture.internet.serve(INDEX, reply);
        assert_eq!(refresh(), code);
        assert!(!fixture.cache_file().exists(), "{code}");
    }

    let mono = index(&[entry("official.mono", "Mono", "1.0.0")]);
    fixture.internet.serve(INDEX, Reply::tagged(mono, "one"));
    client.refresh("official", fixture.official()).unwrap();
    let kept = fs::read(fixture.cache_file()).unwrap();
    for (reply, code) in answers {
        fixture.internet.serve(INDEX, reply);
        assert_eq!(refresh(), code);
        assert_eq!(fs::read(fixture.cache_file()).unwrap(), kept, "{code}");
    }
}

#[test]
fn a_cache_is_only_used_for_the_address_it_came_from() {
    let fixture = Fixture::new();
    let mono = index(&[entry("official.mono", "Mono", "1.0.0")]);
    fixture.internet.serve(INDEX, Reply::body(mono));
    let client = fixture.client();
    client.refresh("official", fixture.official()).unwrap();

    let mut moved = fixture.official().clone();
    moved.branch = Some("next".into());
    assert_eq!(client.cached("official", &moved), None);

    fs::write(fixture.cache_file(), "damaged").unwrap();
    assert_eq!(client.cached("official", fixture.official()), None);
    assert_eq!(
        client.list("official", fixture.official()).unwrap().state,
        ListingState::Updated
    );
}

#[test]
fn auto_sync_off_downloads_only_when_told_to() {
    let mut fixture = Fixture::new();
    fixture.config.auto_sync = false;
    let mono = index(&[entry("official.mono", "Mono", "1.0.0")]);
    fixture.internet.serve(INDEX, Reply::body(mono));
    let client = fixture.client();
    let error = client.list("official", fixture.official()).unwrap_err();
    assert_eq!(error.code(), C::NotSynced);
    assert!(fixture.internet.requests().is_empty());

    client.refresh("official", fixture.official()).unwrap();
    fixture.age(365 * 24 * 3600);
    let listing = client.list("official", fixture.official()).unwrap();
    assert_eq!(listing.state, ListingState::Cached);
    assert_eq!(fixture.internet.requests(), [INDEX]);
}

/// REG-004: searching reads the index alone, and a preview is loaded when it
/// is asked for.
#[test]
fn a_search_loads_no_preview() {
    let fixture = Fixture::new();
    let packages: Vec<Value> = (0..1000)
        .map(|n| {
            entry(
                &format!("official.theme-{n}"),
                &format!("Theme {n}"),
                "1.0.0",
            )
        })
        .collect();
    fixture.internet.serve(INDEX, Reply::body(index(&packages)));
    let preview =
        "raw.githubusercontent.com/Astraive/glint-library/main/previews/official.theme-7.png";
    fixture.internet.serve(preview, Reply::body(PNG));
    let client = fixture.client();

    let listing = client.list("official", fixture.official()).unwrap();
    assert_eq!(newest(&listing.index).len(), 1000);
    let found = search(&listing.index, "theme 99");
    assert_eq!(found[0].name, "Theme 99", "the exact name comes first");
    assert_eq!(found.len(), 19, "99, 990 to 999 and n99 up to 899");
    assert_eq!(fixture.internet.requests(), [INDEX]);

    let entry = find(&listing.index, "theme-7", None).unwrap();
    let path = client
        .preview("official", fixture.official(), entry)
        .unwrap();
    assert_eq!(fs::read(&path).unwrap(), PNG);
    assert!(path.starts_with(fixture.paths().cache_dir()));
    assert_eq!(fixture.internet.requests(), [preview]);
    // The second time it is there already.
    let again = client
        .preview("official", fixture.official(), entry)
        .unwrap();
    assert_eq!(again, path);
    assert!(fixture.internet.requests().is_empty());

    // Only images are kept.
    let other = find(&listing.index, "theme-10", None).unwrap();
    let missing = client
        .preview("official", fixture.official(), other)
        .unwrap_err();
    assert_eq!(missing.code(), C::InvalidPreview);
    fixture.internet.serve(
        "raw.githubusercontent.com/Astraive/glint-library/main/previews/official.theme-10.png",
        Reply::body("<svg onload=alert(1)>"),
    );
    let script = client
        .preview("official", fixture.official(), other)
        .unwrap_err();
    assert_eq!(script.code(), C::InvalidPreview);
}

#[test]
fn a_package_is_found_by_id_or_by_a_short_name_that_is_its_own() {
    let text = index(&[
        entry("official.mono", "Mono", "1.9.0"),
        entry("official.mono", "Mono", "1.10.0"),
        entry("dev.example.carbon", "Carbon", "1.0.0"),
        entry("dev.other.carbon", "Carbon Copy", "2.0.0"),
    ]);
    let index = glint_schema::parse_registry_index(&text).unwrap();
    let version = |package: &str, version: Option<&str>| {
        find(&index, package, version)
            .map(|entry| entry.version.to_string())
            .map_err(|error| error.code())
    };
    assert_eq!(version("mono", None).unwrap(), "1.10.0", "by precedence");
    assert_eq!(version("official.mono", Some("1.9.0")).unwrap(), "1.9.0");
    assert_eq!(version("mono", Some("3.0.0")), Err(C::PackageNotFound));
    assert_eq!(version("graphite", None), Err(C::PackageNotFound));
    assert_eq!(version("carbon", None), Err(C::AmbiguousPackage));
    assert_eq!(version("dev.other.carbon", None).unwrap(), "2.0.0");

    let names = |query: &str| -> Vec<&str> {
        search(&index, query)
            .into_iter()
            .map(|entry| entry.id.as_str())
            .collect()
    };
    assert_eq!(names("CARBON"), ["dev.example.carbon", "dev.other.carbon"]);
    assert_eq!(names("copy carbon"), ["dev.other.carbon"]);
    assert_eq!(names("dev."), ["dev.example.carbon", "dev.other.carbon"]);
    assert!(names("graphite").is_empty());
}

/// A picture that was corrected, or that another address has, is not hidden
/// by the one that was there before.
#[test]
fn a_replaced_preview_is_loaded_again() {
    let mut fixture = Fixture::new();
    let mono = index(&[entry("official.mono", "Mono", "1.0.0")]);
    fixture.internet.serve(INDEX, Reply::body(mono));
    let library = "raw.githubusercontent.com/Astraive/glint-library";
    let picture = |branch: &str| format!("{library}/{branch}/previews/official.mono.png");
    fixture.internet.serve(&picture("main"), Reply::body(PNG));
    let listing = fixture
        .client()
        .list("official", fixture.official())
        .unwrap();
    let mono = &listing.index.packages[0];
    let show = |fixture: &Fixture| {
        let path = fixture
            .client()
            .preview("official", fixture.official(), mono)
            .unwrap();
        fs::read(path).unwrap()
    };
    assert_eq!(show(&fixture), PNG);

    // Another address of the same release.
    let jpeg = b"\xff\xd8\xff second".as_slice();
    fixture.internet.serve(&picture("next"), Reply::body(jpeg));
    let moved = fixture.config.entries.get_mut("official").unwrap();
    moved.branch = Some("next".to_owned());
    assert_eq!(show(&fixture), jpeg);

    // The same address: asked for again once the cache is outdated, and kept
    // while there is no network.
    fixture.internet.serve(&picture("next"), Reply::body(PNG));
    assert_eq!(show(&fixture), jpeg);
    fixture.config.cache_ttl = Duration::ZERO;
    assert_eq!(show(&fixture), PNG);
    fixture.internet.disconnect();
    assert_eq!(show(&fixture), PNG);
}
