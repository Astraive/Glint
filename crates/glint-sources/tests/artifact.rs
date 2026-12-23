//! Direct `.glint` links (SRC-005): bounded, `https` only, and nothing is
//! unpacked before its digest is checked.
//!
//! The server is `support::Internet`, on this computer. Run with
//! `cargo test -p glint-sources --test artifact`.

mod support;

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use glint_package::{PackageLimits, pack_directory};
use glint_sources::http::{HttpClient, HttpErrorKind};
use glint_sources::{
    ArtifactSource, PackageSource, SourceErrorCode as C, SourceKind, StagedPackage, ThemeSource,
};
use support::{Internet, Reply, header};

const URL: &str = "https://downloads.example/midnight.glint";
const ADDRESS: &str = "downloads.example/midnight.glint";

const MANIFEST: &str = r#"{
  "schemaVersion": 1,
  "kind": "theme",
  "id": "dev.example.midnight",
  "name": "Midnight",
  "version": "1.2.3",
  "author": { "name": "Fixture Author" },
  "license": "MIT",
  "compatibility": { "glint": ">=0.1.0", "platforms": ["windows", "linux", "macos"] },
  "renderer": { "kind": "glint-web", "entrypointVersion": 1 },
  "requiredCapabilities": ["surface.panel"],
  "surfaces": { "panel": { "entry": "dist/panel/index.html" } }
}"#;

struct Fixture {
    internet: Internet,
    dir: tempfile::TempDir,
    archive: Vec<u8>,
    sha256: String,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let theme = dir.path().join("theme");
        fs::create_dir_all(theme.join("dist/panel")).unwrap();
        fs::write(theme.join("glint.json"), MANIFEST).unwrap();
        fs::write(
            theme.join("dist/panel/index.html"),
            "<!doctype html><p>Midnight</p>",
        )
        .unwrap();
        let path = dir.path().join("midnight.glint");
        let packed = pack_directory(&theme, &path).unwrap();
        fs::create_dir(dir.path().join("staging")).unwrap();
        Self {
            internet: Internet::new(),
            archive: fs::read(path).unwrap(),
            sha256: packed.sha256_hex(),
            dir,
        }
    }

    fn staging(&self) -> PathBuf {
        self.dir.path().join("staging")
    }

    fn client(&self) -> HttpClient {
        HttpClient::through_proxy(&self.internet.proxy(), &self.internet.root_der).unwrap()
    }

    fn stage(&self, sha256: Option<&str>) -> Result<StagedPackage, C> {
        self.stage_from(URL, sha256, PackageLimits::default())
    }

    fn stage_from(
        &self,
        url: &str,
        sha256: Option<&str>,
        limits: PackageLimits,
    ) -> Result<StagedPackage, C> {
        let staged = ArtifactSource::with_limits(self.client(), limits).stage(
            &ThemeSource::ArtifactUrl {
                url: url.to_owned(),
                sha256: sha256.map(str::to_owned),
            },
            &self.staging(),
        );
        staged.map_err(|error| {
            let left = fs::read_dir(self.staging()).unwrap().count();
            assert_eq!(left, 0, "a failed download leaves nothing: {error}");
            error.code()
        })
    }
}

#[test]
fn a_link_becomes_a_staged_package_like_any_other() {
    let fixture = Fixture::new();
    fixture
        .internet
        .serve(ADDRESS, Reply::body(fixture.archive.clone()));

    let staged = fixture.stage(Some(&fixture.sha256)).unwrap();

    assert_eq!(staged.candidate.sha256_hex(), fixture.sha256);
    assert_eq!(staged.candidate.manifest.id, "dev.example.midnight");
    let origin = &staged.origin;
    assert_eq!(origin.kind, SourceKind::ArtifactUrl);
    assert_eq!(origin.locator, URL);
    assert_eq!(origin.local_path, None);
    assert_eq!(origin.archive_sha256_hex(), fixture.sha256);
    // The temporary download is gone; only the package's own directory is left.
    assert_eq!(fs::read_dir(fixture.staging()).unwrap().count(), 1);

    // The digest is optional, and the request says nothing but what it needs.
    drop(staged);
    fixture.stage(None).unwrap();
    let heads = fixture.internet.heads();
    assert_eq!(heads.len(), 2);
    for (_, head) in heads {
        let agent = header(&head, "user-agent").unwrap();
        assert!(agent.starts_with("glint/"), "{agent}");
        for private in ["cookie", "authorization", "referer", "from"] {
            assert_eq!(header(&head, private), None, "{head}");
        }
    }
}

/// SRC-005: a signed or counted link is downloaded as it is, and recorded
/// without what is only good for this one download.
#[test]
fn a_query_belongs_to_the_download_not_to_the_origin() {
    let fixture = Fixture::new();
    fixture.internet.serve(
        &format!("{ADDRESS}?download=1&token=hunter2"),
        Reply::body(fixture.archive.clone()),
    );
    let link = format!("{URL}?download=1&token=hunter2");
    let staged = fixture
        .stage_from(&link, Some(&fixture.sha256), PackageLimits::default())
        .unwrap();
    assert_eq!(staged.origin.locator, URL);
}

#[test]
fn a_wrong_digest_is_refused_before_anything_is_unpacked() {
    let fixture = Fixture::new();
    // Not even an archive: were it opened, the package reader would say so.
    fixture
        .internet
        .serve(ADDRESS, Reply::body("not an archive"));
    assert_eq!(
        fixture.stage(Some(&fixture.sha256)).unwrap_err(),
        C::HashMismatch
    );
    assert_eq!(fixture.stage(None).unwrap_err(), C::PackageRejected);

    // A good archive that is not the expected one is refused just the same.
    fixture
        .internet
        .serve(ADDRESS, Reply::body(fixture.archive.clone()));
    let other = "0".repeat(64);
    assert_eq!(fixture.stage(Some(&other)).unwrap_err(), C::HashMismatch);
}

#[test]
fn an_oversize_download_is_aborted() {
    let fixture = Fixture::new();
    let limits = |max_archive_bytes| PackageLimits {
        max_archive_bytes,
        ..PackageLimits::default()
    };
    let size = fixture.archive.len() as u64;
    fixture
        .internet
        .serve(ADDRESS, Reply::body(fixture.archive.clone()));
    assert!(fixture.stage_from(URL, None, limits(size)).is_ok());
    assert_eq!(
        fixture.stage_from(URL, None, limits(size - 1)).unwrap_err(),
        C::TooLarge
    );

    // A server that announces no length and never stops.
    fixture.internet.serve(ADDRESS, Reply::Endless);
    let start = Instant::now();
    assert_eq!(
        fixture
            .stage_from(URL, None, limits(1024 * 1024))
            .unwrap_err(),
        C::TooLarge
    );
    assert!(start.elapsed() < Duration::from_secs(20));
}

#[test]
fn redirects_stay_on_public_https() {
    let fixture = Fixture::new();
    fixture
        .internet
        .serve(ADDRESS, Reply::body(fixture.archive.clone()));
    let from = |target: &str| {
        fixture.internet.serve(
            "github.com/me/theme/midnight.glint",
            Reply::Redirect(target.to_owned()),
        );
        fixture.stage_from(
            "https://github.com/me/theme/midnight.glint",
            Some(&fixture.sha256),
            PackageLimits::default(),
        )
    };

    let staged = from(URL).unwrap();
    assert_eq!(
        staged.origin.locator, "https://github.com/me/theme/midnight.glint",
        "the address the user gave, not the one of the moment"
    );
    drop(staged);
    fixture.internet.requests();

    for refused in [
        "http://downloads.example/midnight.glint",
        "file:///etc/passwd",
        "https://127.0.0.1/midnight.glint",
        "https://localhost/midnight.glint",
        "https://user:secret@downloads.example/midnight.glint",
    ] {
        assert_eq!(from(refused).unwrap_err(), C::AddressRefused, "{refused}");
        assert_eq!(
            fixture.internet.requests(),
            ["github.com/me/theme/midnight.glint"],
            "{refused} is not even connected to"
        );
    }
    // In a circle.
    assert_eq!(
        from("/me/theme/midnight.glint").unwrap_err(),
        C::DownloadFailed
    );
}

#[test]
fn every_way_a_server_fails_has_its_own_code() {
    let mut fixture = Fixture::new();
    for (reply, code) in [
        (Reply::Status(404), C::RemoteNotFound),
        (Reply::Status(410), C::RemoteNotFound),
        (Reply::Status(401), C::AuthRequired),
        (Reply::Status(403), C::AuthRequired),
        (Reply::Status(500), C::DownloadFailed),
        (Reply::Status(304), C::DownloadFailed),
        (Reply::Truncated(fixture.archive.clone()), C::DownloadFailed),
    ] {
        fixture.internet.serve(ADDRESS, reply);
        assert_eq!(fixture.stage(None).unwrap_err(), code);
    }

    // The certificate is for other hosts than this one.
    let stranger = "https://stranger.example/midnight.glint";
    assert_eq!(
        fixture
            .stage_from(stranger, None, PackageLimits::default())
            .unwrap_err(),
        C::DownloadFailed
    );
    assert_eq!(fixture.internet.requests().len(), 7, "no request was sent");

    fixture.internet.serve(ADDRESS, Reply::Silence);
    let error = fixture
        .client()
        .get(URL, None, Duration::from_millis(500))
        .unwrap_err();
    assert_eq!(error.kind(), HttpErrorKind::Timeout, "{error}");

    fixture.internet.disconnect();
    assert_eq!(fixture.stage(None).unwrap_err(), C::Offline);
}

#[test]
fn an_error_does_not_repeat_the_token_of_a_signed_link() {
    let fixture = Fixture::new();
    let error = fixture
        .client()
        .get(
            "https://downloads.example/midnight.glint?token=hunter2",
            None,
            Duration::from_secs(10),
        )
        .unwrap_err();
    assert_eq!(error.kind(), HttpErrorKind::NotFound);
    assert!(!error.to_string().contains("hunter2"), "{error}");
}

#[test]
fn only_theme_links_are_downloaded() {
    let source = ArtifactSource::default();
    assert!(source.supports(SourceKind::ArtifactUrl));
    for other in [
        SourceKind::Git,
        SourceKind::Registry,
        SourceKind::LocalArchive,
    ] {
        assert!(!source.supports(other));
    }
    let staging = tempfile::tempdir().unwrap();
    let git = ThemeSource::Git {
        url: "https://github.com/me/theme.git".into(),
        reference: None,
        subpath: None,
    };
    let error = source.stage(&git, staging.path()).unwrap_err();
    assert_eq!(error.code(), C::Unsupported);
}
