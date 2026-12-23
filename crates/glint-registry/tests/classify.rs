//! A repository with a `registry.json` is a registry; one with only a
//! `glint.json` is a theme (REG-003).
//!
//! Run with `cargo test -p glint-registry --test classify`. The ignored test
//! reads public repositories at pinned commits and needs a network.

#[path = "../../glint-sources/tests/support/mod.rs"]
mod support;

use glint_registry::{RegistryErrorCode as C, Repository, RepositoryKind};
use glint_sources::http::HttpClient;
use glint_sources::parse_theme_source;
use support::{Internet, Reply};

const MANIFEST: &str = include_str!("../../../tests/package-fixtures/valid-minimal/glint.json");
const INDEX: &str =
    r#"{ "schemaVersion": 1, "registryId": "mine", "name": "Mine", "packages": [] }"#;
const THEMES: &str = "raw.githubusercontent.com/me/themes";

/// Public repositories and what they are. Glint's own repository is no
/// registry, but has the default theme in a directory.
const PINNED: &[(&str, &str)] = &[
    (
        "https://github.com/octocat/Hello-World.git#7fd1a60b01f91b314f59955a4e4d4e80d8edf11d",
        "GLINT_REGISTRY_NO_INDEX",
    ),
    (
        "https://github.com/Astraive/Glint.git#1b6cb4e5583bdba22655fcff0898c61ed41bdd83:themes/default",
        "theme official.default 0.1.0",
    ),
];

fn repository(source: &str) -> Repository {
    Repository::of_source(&parse_theme_source(source).unwrap()).unwrap()
}

struct Fixture {
    internet: Internet,
}

impl Fixture {
    fn new() -> Self {
        Self {
            internet: Internet::new(),
        }
    }

    fn classify(&self, source: &str) -> Result<RepositoryKind, C> {
        let http =
            HttpClient::through_proxy(&self.internet.proxy(), &self.internet.root_der).unwrap();
        repository(source)
            .classify(&http)
            .map_err(|error| error.code())
    }
}

#[test]
fn a_repository_with_only_a_manifest_is_a_theme() {
    let fixture = Fixture::new();
    fixture
        .internet
        .serve(&format!("{THEMES}/HEAD/glint.json"), Reply::body(MANIFEST));
    let kind = fixture
        .classify("https://github.com/me/themes.git")
        .unwrap();
    assert!(matches!(kind, RepositoryKind::Theme { .. }), "{kind:?}");

    // With an index it is a registry, whatever else is in it.
    fixture
        .internet
        .serve(&format!("{THEMES}/HEAD/registry.json"), Reply::body(INDEX));
    let RepositoryKind::Registry(index) = fixture
        .classify("https://github.com/me/themes.git")
        .unwrap()
    else {
        panic!("not a registry");
    };
    assert_eq!(index.name, "Mine");
}

#[test]
fn the_branch_and_the_directory_decide_what_is_looked_at() {
    let fixture = Fixture::new();
    fixture
        .internet
        .serve(&format!("{THEMES}/main/registry.json"), Reply::body(INDEX));
    fixture.internet.serve(
        &format!("{THEMES}/v1.0.0/themes/midnight/glint.json"),
        Reply::body(MANIFEST),
    );
    assert!(matches!(
        fixture.classify("https://github.com/me/themes.git#main"),
        Ok(RepositoryKind::Registry(_))
    ));
    assert!(matches!(
        fixture.classify("https://github.com/me/themes.git#v1.0.0:themes/midnight"),
        Ok(RepositoryKind::Theme { .. })
    ));
    fixture.internet.requests();
    assert_eq!(
        fixture.classify("https://github.com/me/themes.git#v1.0.0"),
        Err(C::NoIndex)
    );
    assert_eq!(
        fixture.internet.requests(),
        [
            format!("{THEMES}/v1.0.0/registry.json"),
            format!("{THEMES}/v1.0.0/glint.json"),
        ]
    );
}

#[test]
fn what_is_neither_is_not_taken_for_one() {
    let mut fixture = Fixture::new();
    let source = "https://github.com/me/themes.git";
    // A broken index does not turn a registry into a theme.
    fixture
        .internet
        .serve(&format!("{THEMES}/HEAD/glint.json"), Reply::body(MANIFEST));
    let index = format!("{THEMES}/HEAD/registry.json");
    fixture.internet.serve(&index, Reply::body("{}"));
    assert_eq!(fixture.classify(source), Err(C::InvalidIndex));
    // Nor does a server that fails.
    fixture.internet.serve(&index, Reply::Status(500));
    assert_eq!(fixture.classify(source), Err(C::DownloadFailed));

    fixture.internet.serve(&index, Reply::Status(404));
    fixture.internet.serve(
        &format!("{THEMES}/HEAD/glint.json"),
        Reply::body("{ \"name\": \"another tool's file\" }"),
    );
    assert_eq!(fixture.classify(source), Err(C::NoIndex));

    assert_eq!(
        fixture.classify("https://git.example.org/me/themes.git"),
        Err(C::HostUnsupported)
    );
    fixture.internet.disconnect();
    assert_eq!(fixture.classify(source), Err(C::Offline));
}

/// Public repositories at pinned commits. Run by hand, never in CI:
/// `cargo test -p glint-registry --test classify -- --ignored --nocapture`.
#[test]
#[ignore = "reads public repositories over the network"]
fn public_repositories_at_pinned_commits() {
    let http = HttpClient::new();
    for (source, expected) in PINNED {
        let kind = repository(source).classify(&http);
        println!("{source}: {kind:?}");
        let found = match kind {
            Ok(RepositoryKind::Theme { id, version }) => format!("theme {id} {version}"),
            Ok(RepositoryKind::Registry(index)) => format!("registry {}", index.name),
            Err(error) => error.code().to_string(),
        };
        assert_eq!(found, *expected);
    }
}
