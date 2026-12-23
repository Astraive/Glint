//! What the servers of themes learn (SRC-007): the address that was asked for
//! and Glint's version, and in the offline mode nothing at all.
//!
//! `apps/cli/tests/cli_registry.rs` audits the requests of the real binary with
//! other themes installed. Run with `cargo test -p glint-sources --test privacy`.

mod support;

use std::sync::Arc;
use std::time::Duration;

use glint_sources::git::Credentials;
use glint_sources::http::{HttpClient, HttpErrorKind};
use glint_sources::{ArtifactSource, GitSource, PackageSource, SourceErrorCode as C, ThemeSource};
use support::repository::{Repository, theme};
use support::{Internet, Reply};

fn git(reference: &str) -> ThemeSource {
    ThemeSource::Git {
        url: "https://github.com/me/theme.git".into(),
        reference: Some(reference.into()),
        subpath: None,
    }
}

#[test]
fn a_request_holds_the_question_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let repository = Repository::new(dir.path().join("server.git"));
    let commit = repository.commit("main", &theme("", "<p>one</p>"));
    let internet = Internet::new();
    internet.serve_git("github.com/me/theme.git", &repository.dir, None);
    internet.serve("downloads.example/a.glint", Reply::body("no archive"));
    let http = HttpClient::through_proxy(&internet.proxy(), &internet.root_der).unwrap();

    let staging = tempfile::tempdir().unwrap();
    GitSource::new(http.clone(), dir.path().join("cache"))
        .stage(&git("main"), staging.path())
        .unwrap();
    let link = ThemeSource::ArtifactUrl {
        url: "https://downloads.example/a.glint".into(),
        sha256: None,
    };
    let _ = ArtifactSource::new(http).stage(&link, staging.path());

    let heads = internet.heads();
    assert_eq!(heads.len(), 5);
    let known = [
        "accept",
        "content-length",
        "content-type",
        "git-protocol",
        "host",
        "user-agent",
    ];
    for (target, request) in &heads {
        let (head, body) = request.split_once("\r\n\r\n").unwrap();
        for line in head.lines().skip(1) {
            let (name, value) = line.split_once(':').unwrap();
            let name = name.to_ascii_lowercase();
            assert!(known.contains(&name.as_str()), "{target} gets {line}");
            if name == "user-agent" {
                assert_eq!(value.trim(), concat!("glint/", env!("CARGO_PKG_VERSION")));
            }
        }
        // Only the protocol's own words, and what is wanted.
        for word in body.split(['\n', '\0']) {
            let word = word.trim_start_matches("0001").trim_start_matches("0000");
            let Some(word) = word.get(4..) else { continue };
            let expected = [
                "command=",
                "agent=glint/",
                "object-format=sha1",
                "peel",
                "ref-prefix refs/",
                "no-progress",
                "ofs-delta",
                "want ",
                "deepen 1",
                "filter blob:none",
                "done",
            ];
            assert!(
                expected.iter().any(|known| word.starts_with(known)),
                "{target} gets {word:?}"
            );
        }
    }
    assert!(heads[2].1.contains(&commit));
}

#[test]
fn offline_means_that_nobody_is_asked() {
    let dir = tempfile::tempdir().unwrap();
    let repository = Repository::new(dir.path().join("server.git"));
    let commit = repository.commit("main", &theme("", "<p>one</p>"));
    let internet = Internet::new();
    internet.serve_git("github.com/me/theme.git", &repository.dir, None);
    let http = HttpClient::through_proxy(&internet.proxy(), &internet.root_der).unwrap();
    let staging = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");

    let never = Arc::new(|_: &str| -> Option<Credentials> { panic!("no sign-in is needed") });
    let offline = GitSource::new(HttpClient::offline(), cache.clone()).with_credentials(never);
    let error = offline.stage(&git(&commit), staging.path()).unwrap_err();
    assert_eq!(error.code(), C::Offline, "{error}");

    // A commit that is in the cache needs nobody; a name does.
    GitSource::new(http, cache)
        .stage(&git("main"), staging.path())
        .unwrap();
    internet.requests();
    offline.stage(&git(&commit), staging.path()).unwrap();
    let error = offline.stage(&git("main"), staging.path()).unwrap_err();
    assert_eq!(error.code(), C::Offline);

    let error = HttpClient::offline()
        .get("https://github.com/", None, Duration::from_secs(1))
        .unwrap_err();
    assert_eq!(error.kind(), HttpErrorKind::Offline);
    assert!(error.to_string().contains("network.offline"), "{error}");
    assert!(internet.requests().is_empty());
}
