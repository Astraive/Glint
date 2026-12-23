//! Themes from Git (SRC-003): the commit is resolved and pinned, only the
//! theme is downloaded, and Glint needs no Git program for it.
//!
//! The server is `support::Internet`, which lets the real `git upload-pack`
//! answer. Run with `cargo test -p glint-sources --test git_source`.

mod support;

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use glint_package::ErrorCode;
use glint_sources::git::Credentials;
use glint_sources::http::HttpClient;
use glint_sources::{
    GitSource, LocalSource, PackageSource, SourceError, SourceErrorCode as C, SourceKind,
    StagedPackage, ThemeSource,
};
use support::repository::{MANIFEST, Repository, file, theme};
use support::{Internet, Reply, header};

const URL: &str = "https://github.com/me/themes.git";
const ADDRESS: &str = "github.com/me/themes.git";

struct Fixture {
    internet: Internet,
    dir: tempfile::TempDir,
    repository: Repository,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let repository = Repository::new(dir.path().join("server.git"));
        let internet = Internet::new();
        internet.serve_git(ADDRESS, &repository.dir, None);
        fs::create_dir(dir.path().join("staging")).unwrap();
        Self {
            internet,
            dir,
            repository,
        }
    }

    fn source(&self) -> GitSource {
        let http = HttpClient::through_proxy(&self.internet.proxy(), &self.internet.root_der);
        GitSource::new(http.unwrap(), self.dir.path().join("cache"))
    }

    fn staging(&self) -> PathBuf {
        self.dir.path().join("staging")
    }

    fn stage(
        &self,
        reference: Option<&str>,
        subpath: Option<&str>,
    ) -> Result<StagedPackage, SourceError> {
        self.stage_with(&self.source(), reference, subpath)
    }

    fn stage_with(
        &self,
        source: &GitSource,
        reference: Option<&str>,
        subpath: Option<&str>,
    ) -> Result<StagedPackage, SourceError> {
        let staged = source.stage(
            &ThemeSource::Git {
                url: URL.to_owned(),
                reference: reference.map(str::to_owned),
                subpath: subpath.map(str::to_owned),
            },
            &self.staging(),
        );
        if let Err(error) = &staged {
            let left = fs::read_dir(self.staging()).unwrap().count();
            assert_eq!(left, 0, "a failure leaves nothing: {error}");
        }
        staged
    }

    /// The digest of the theme when it is imported from a local directory.
    fn local_digest(&self, page: &str) -> String {
        let theme = self.dir.path().join("local");
        fs::create_dir_all(theme.join("dist/panel")).unwrap();
        fs::write(theme.join("glint.json"), MANIFEST).unwrap();
        fs::write(theme.join("dist/panel/index.html"), page).unwrap();
        let source = ThemeSource::LocalDirectory { path: theme };
        let staged = LocalSource::new().stage(&source, &self.staging()).unwrap();
        staged.candidate.sha256_hex()
    }
}

#[test]
fn a_theme_at_the_root_of_a_repository_is_staged_from_its_commit() {
    let fixture = Fixture::new();
    let mut files = theme("", "<p>one</p>");
    // Not part of a theme, here as in a local directory.
    files.push(file(".github/workflows/ci.yml", "on: push"));
    files.push(file("package.json", "{}"));
    files.push(file("src/panel.tsx", "export {}"));
    let commit = fixture.repository.commit("main", &files);

    let staged = fixture.stage(None, None).unwrap();

    assert_eq!(staged.candidate.manifest.id, "dev.example.midnight");
    assert_eq!(
        staged.candidate.sha256_hex(),
        fixture.local_digest("<p>one</p>"),
        "the same files are the same package"
    );
    let origin = &staged.origin;
    assert_eq!(origin.kind, SourceKind::Git);
    assert_eq!(origin.locator, URL);
    assert_eq!(origin.git_commit.as_deref(), Some(commit.as_str()));
}

#[test]
fn only_the_asked_directory_is_downloaded() {
    let fixture = Fixture::new();
    let mut files = theme("themes/midnight/", "<p>one</p>");
    files.extend(theme("themes/other/", "<p>other</p>"));
    files.push(file("video.txt", &"large ".repeat(10_000)));
    fixture.repository.commit("main", &files);
    let commit = fixture.repository.commit("main", &files);

    let staged = fixture.stage(Some("main"), Some("themes/midnight"));
    let staged = staged.unwrap();
    assert_eq!(
        staged.candidate.sha256_hex(),
        fixture.local_digest("<p>one</p>")
    );
    assert_eq!(staged.origin.locator, format!("{URL}#main:themes/midnight"));

    let heads = fixture.internet.heads();
    let targets: Vec<&str> = heads.iter().map(|(target, _)| target.as_str()).collect();
    let service = format!("{ADDRESS}/git-upload-pack");
    let discovery = format!("{ADDRESS}/info/refs?service=git-upload-pack");
    assert_eq!(
        targets,
        [&discovery, &service, &service, &service],
        "what it can do, the name, the commit, the files"
    );
    let (names, objects, contents) = (&heads[1].1, &heads[2].1, &heads[3].1);
    assert!(names.contains("command=ls-refs") && names.contains("ref-prefix refs/heads/main\n"));
    assert!(objects.contains(&format!("want {commit}\n")));
    assert!(objects.contains("deepen 1\n") && objects.contains("filter blob:none\n"));
    assert_eq!(contents.matches("want ").count(), 2, "{contents}");
    for (_, head) in &heads {
        assert_eq!(header(head, "authorization"), None);
        assert_eq!(header(head, "git-protocol").as_deref(), Some("version=2"));
    }
}

/// A server that cannot leave files out sends the whole commit, once.
#[test]
fn a_server_without_filters_works_too() {
    let fixture = Fixture::new();
    let offer = ["config", "uploadpack.allowFilter", "false"];
    fixture.repository.run(&offer, b"");
    let files = theme("themes/midnight/", "<p>one</p>");
    fixture.repository.commit("main", &files);
    fixture.stage(None, Some("themes/midnight")).unwrap();
    let requests = fixture.internet.heads();
    assert_eq!(requests.len(), 3);
    assert!(!requests[2].1.contains("filter"));
}

#[test]
fn a_moving_branch_does_not_move_what_was_named() {
    let fixture = Fixture::new();
    let repository = &fixture.repository;
    let first = repository.commit("main", &theme("", "<p>one</p>"));
    repository.run(&["tag", "-a", "-m", "one", "v1", "main"], b"");
    repository.run(&["tag", "light", "main"], b"");
    let before = fixture.stage(None, None).unwrap();
    let second = repository.commit("main", &theme("", "<p>two</p>"));

    for (reference, commit) in [
        (first.as_str(), &first),
        (&first.to_uppercase(), &first),
        ("v1", &first),
        ("light", &first),
        ("refs/tags/v1", &first),
        ("main", &second),
        ("HEAD", &second),
        ("refs/heads/main", &second),
        (second.as_str(), &second),
    ] {
        let staged = fixture.stage(Some(reference), None).unwrap();
        assert_eq!(
            staged.origin.git_commit.as_ref(),
            Some(commit),
            "{reference}"
        );
        let same = staged.candidate.sha256 == before.candidate.sha256;
        assert_eq!(same, *commit == first, "{reference}");
    }

    let source = fixture.source();
    assert_eq!(source.resolve(URL, None).unwrap(), second);
    assert_eq!(source.resolve(URL, Some("v1")).unwrap(), first);
}

#[test]
fn what_is_missing_is_named() {
    let fixture = Fixture::new();
    let empty = fixture.stage(None, None).unwrap_err();
    assert_eq!(empty.code(), C::GitRefNotFound, "{empty}");

    let mut files = theme("theme/", "<p>one</p>");
    files.push(file("empty/readme.md", "nothing"));
    files.push(file("library/registry.json", "{}"));
    files.push(file("library/glint.json", MANIFEST));
    let commit = fixture.repository.commit("main", &files);
    let blob = fixture.repository.blob(b"<p>one</p>");

    for (reference, subpath, code) in [
        (Some("next"), None, C::GitRefNotFound),
        // Part of a name, and of an ID.
        (Some("mai"), None, C::GitRefNotFound),
        (Some(&commit[..12]), None, C::GitRefNotFound),
        (Some(&*"1".repeat(40)), None, C::GitRefNotFound),
        (Some(&*blob), None, C::GitRefNotFound),
        (None, Some("themes"), C::GitPathNotFound),
        (None, Some("theme/glint.json"), C::GitPathNotFound),
        (None, Some("library"), C::GitRegistry),
        (None, Some("empty"), C::PackageRejected),
        (None, None, C::PackageRejected),
    ] {
        let error = fixture.stage(reference, subpath).unwrap_err();
        assert_eq!(error.code(), code, "{reference:?} {subpath:?}: {error}");
        if code == C::PackageRejected {
            let package = error.package_error().unwrap();
            assert_eq!(package.code(), ErrorCode::MissingManifest);
        }
    }
}

/// SRC-007: a private repository is read with what the system's credential
/// manager has for its host, and only after the server asked.
#[test]
fn a_private_repository_needs_a_sign_in_that_goes_nowhere_else() {
    let fixture = Fixture::new();
    fixture
        .repository
        .commit("main", &theme("", "<p>secret</p>"));
    // base64 of `me:hunter2`
    let expected = "Basic bWU6aHVudGVyMg==";
    let internet = &fixture.internet;
    internet.serve_git(ADDRESS, &fixture.repository.dir, Some(expected));

    let error = fixture.stage(None, None).unwrap_err();
    assert_eq!(error.code(), C::AuthRequired);
    let nothing = fixture.source().with_credentials(Arc::new(|_| None));
    let error = fixture.stage_with(&nothing, None, None).unwrap_err();
    assert_eq!(error.code(), C::AuthRequired);
    let wrong = |_: &str| {
        Some(Credentials {
            username: "me".into(),
            password: "wrong".into(),
        })
    };
    let wrong = fixture.source().with_credentials(Arc::new(wrong));
    let error = fixture.stage_with(&wrong, None, None).unwrap_err();
    assert_eq!(error.code(), C::AuthRequired);
    assert!(!format!("{error} {error:?} {wrong:?}").contains("wrong"));

    let right = |host: &str| {
        assert_eq!(host, "github.com");
        Some(Credentials {
            username: "me".into(),
            password: "hunter2".into(),
        })
    };
    let right = fixture.source().with_credentials(Arc::new(right));
    internet.heads();
    let staged = fixture.stage_with(&right, None, None).unwrap();
    let heads = internet.heads();
    assert_eq!(header(&heads[0].1, "authorization"), None, "asked first");
    for (target, head) in &heads[1..] {
        let sent = header(head, "authorization");
        assert_eq!(sent.as_deref(), Some(expected), "{target}");
    }
    let kept = format!("{:?}", staged.origin);
    assert!(
        !kept.contains("hunter2") && !kept.contains("bWU6"),
        "{kept}"
    );

    // The repository was moved, for those who sign in: the sign-in is not for
    // the new host.
    let discovery = "/info/refs?service=git-upload-pack";
    internet.serve_git("gitlab.com/me/moved.git", &fixture.repository.dir, None);
    internet.serve(
        &format!("{ADDRESS}{discovery}"),
        Reply::Redirect(format!("https://gitlab.com/me/moved.git{discovery}")),
    );
    internet.serve_once(&format!("{ADDRESS}{discovery}"), Reply::Status(401));
    internet.heads();
    fixture.stage_with(&right, None, None).unwrap();
    let heads = internet.heads();
    assert!(header(&heads[1].1, "authorization").is_some());
    for (target, head) in &heads[2..] {
        assert!(target.starts_with("gitlab.com/"), "{target}");
        assert_eq!(header(head, "authorization"), None, "{target}");
    }
}

#[test]
fn only_git_repositories_are_read() {
    let fixture = Fixture::new();
    let source = fixture.source();
    assert!(source.supports(SourceKind::Git));
    assert!(!source.supports(SourceKind::ArtifactUrl));
    let link = ThemeSource::ArtifactUrl {
        url: "https://downloads.example/midnight.glint".into(),
        sha256: None,
    };
    let error = source.stage(&link, &fixture.staging()).unwrap_err();
    assert_eq!(error.code(), C::Unsupported);

    // A web page, and a server that knows only the old protocol.
    let discovery = format!("{ADDRESS}/info/refs?service=git-upload-pack");
    for answer in [
        "<!doctype html>",
        "001e# service=git-upload-pack\n0000003e0123456789012345678901234567890123456789 HEAD\0ofs-delta\n0000",
        "000eversion 2\n000eagent=old\n0000",
    ] {
        fixture.internet.serve(&discovery, Reply::body(answer));
        let error = fixture.stage(None, None).unwrap_err();
        assert_eq!(error.code(), C::GitProtocol, "{error}");
    }
}
