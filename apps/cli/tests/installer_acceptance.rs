//! The installer's acceptance tests (QA-005) for every kind of source: a
//! registry, a link, a Git repository and a file. The plan lists them in
//! `docs/plan/05-distribution/installer-lifecycle-and-updates.md`; the last one,
//! the theme without a network, is `offline_roundtrip.rs`.
//!
//! The real binary runs against a server on this computer that stands in for
//! GitHub. It trusts that server through `SSL_CERT_FILE`, which only Linux has,
//! so the suite runs there; elsewhere the crates' own tests cover each source.
//! Run with `cargo test -p glint-cli --test installer_acceptance`.

#![cfg(target_os = "linux")]

#[path = "../../../crates/glint-sources/tests/support/mod.rs"]
mod remote;
#[path = "support/online.rs"]
mod server;
mod support;
#[path = "../../../crates/glint-package/tests/support/mod.rs"]
mod zip;

use std::fs;
use std::path::PathBuf;

use glint_installer::{ErrorCode, FaultPoint, Installer};
use glint_sources::{
    LocalSource, PackageSource, RemoteOrigin, ThemeSource, parse_theme_source, stage_download,
};
use glint_storage::GlintPaths;
use remote::Reply;
use remote::repository::{Entry, FILE, LINK, PROGRAM, Repository, SUBMODULE};
use serde_json::{Value, json};
use server::{Fixture, OK, RAW, entry};
use sha2::{Digest, Sha256};
use zip::{RawEntry, build_zip};

const USAGE: i32 = 2;
const PERMISSION_DENIED: i32 = 5;
const NOT_FOUND: i32 = 7;
const MISSING_CAPABILITY: i32 = 13;
const READ: &str = "system.audio.read";
const WRITE: &str = "system.audio.write";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Registry,
    Link,
    Git,
    File,
}

const SOURCES: [Source; 4] = [Source::Registry, Source::Link, Source::Git, Source::File];

/// A theme as the files of its package.
#[derive(Clone)]
struct Theme {
    version: &'static str,
    required: Vec<&'static str>,
    optional: Vec<&'static str>,
    extra: Vec<(&'static str, String, Vec<u8>)>,
}

impl Theme {
    fn new(version: &'static str) -> Self {
        Self {
            version,
            required: Vec::new(),
            optional: vec!["surface.panel", READ],
            extra: Vec::new(),
        }
    }

    fn with(mut self, mode: &'static str, path: &str, content: &[u8]) -> Self {
        self.extra.push((mode, path.to_owned(), content.to_vec()));
        self
    }

    /// Git's mode, path and content of every file.
    fn files(&self, id: &str) -> Vec<Entry> {
        let manifest = json!({
            "schemaVersion": 1, "kind": "theme", "id": id, "name": "Acceptance",
            "version": self.version,
            "author": { "name": "Fixture" }, "license": "MIT",
            "compatibility": { "glint": "*", "platforms": ["windows", "linux", "macos"] },
            "renderer": { "kind": "glint-web", "entrypointVersion": 1 },
            "requiredCapabilities": self.required,
            "optionalCapabilities": self.optional,
            "surfaces": { "panel": { "entry": "dist/panel/index.html" } }
        });
        let page = b"<!doctype html><html><head></head><body><p>x</p></body></html>";
        let mut files = vec![
            (
                FILE,
                "glint.json".to_owned(),
                manifest.to_string().into_bytes(),
            ),
            (FILE, "dist/panel/index.html".to_owned(), page.to_vec()),
        ];
        files.extend(self.extra.iter().cloned());
        files
    }

    fn archive(&self, id: &str) -> Vec<u8> {
        let entries: Vec<RawEntry> = self
            .files(id)
            .into_iter()
            .map(|(mode, path, content)| {
                let mode = u32::from_str_radix(mode, 8).unwrap();
                RawEntry::deflated(path, content).unix_mode(mode)
            })
            .collect();
        build_zip(&entries)
    }
}

/// A computer with one other theme active, and one of the sources.
struct Case {
    fixture: Fixture,
    source: Source,
    repository: Repository,
    /// The state before the source offered anything.
    before: Value,
    /// Every script below creates this file when it is run.
    marker: PathBuf,
}

impl Case {
    fn new(source: Source) -> Self {
        let (fixture, _) = Fixture::new();
        let repository = Repository::new(fixture.home.work().join("theme.git"));
        fixture
            .internet
            .serve_git("github.com/me/theme.git", &repository.dir, None);
        fixture.glint(&["theme", "use", "default"], OK, None);
        let before = fixture.home.state();
        let marker = fixture.home.work().join("executed");
        Self {
            fixture,
            source,
            repository,
            before,
            marker,
        }
    }

    fn id(&self) -> &'static str {
        match self.source {
            Source::Registry => "official.accepted",
            Source::Link => "dev.me.linked",
            Source::Git => "dev.me.cloned",
            Source::File => "dev.me.filed",
        }
    }

    fn file(&self) -> PathBuf {
        self.fixture.home.work().join("accepted.glint")
    }

    /// Let the source have `theme` as its newest version.
    fn offer(&self, theme: &Theme) {
        if self.source == Source::Git {
            self.repository.commit("main", &theme.files(self.id()));
        } else {
            self.offer_archive(theme.version, theme.archive(self.id()));
        }
    }

    /// The same for an archive whatever is in it.
    fn offer_archive(&self, version: &str, archive: Vec<u8>) {
        match self.source {
            Source::Registry => {
                let digest = Sha256::digest(&archive);
                let digest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
                let library = format!("{RAW}/Astraive/glint-library/main");
                let path = format!("themes/accepted-{version}.glint");
                let listed = entry(self.id(), "Accepted", version, &path, &digest);
                let index = json!({
                    "schemaVersion": 1, "registryId": "official", "name": "official",
                    "packages": [listed],
                });
                let internet = &self.fixture.internet;
                internet.serve(
                    &format!("{library}/registry.json"),
                    Reply::body(index.to_string()),
                );
                internet.serve(&format!("{library}/{path}"), Reply::body(archive));
                self.fixture.glint(&["registry", "sync"], OK, None);
            }
            Source::Link => self
                .fixture
                .internet
                .serve("downloads.example/accepted.glint", Reply::body(archive)),
            Source::File => fs::write(self.file(), archive).unwrap(),
            Source::Git => unreachable!("a repository has no archive"),
        }
    }

    fn address(&self) -> String {
        match self.source {
            Source::Registry => "official/official.accepted".to_owned(),
            Source::Link => "https://downloads.example/accepted.glint".to_owned(),
            Source::Git => "https://github.com/me/theme.git#main".to_owned(),
            Source::File => self.file().display().to_string(),
        }
    }

    fn command(&self) -> [&'static str; 2] {
        match self.source {
            Source::File => ["theme", "import"],
            _ => ["theme", "install"],
        }
    }

    fn install(&self) -> Value {
        let [theme, verb] = self.command();
        self.fixture
            .glint(&[theme, verb, &self.address()], OK, Some("themeImport"))["data"]
            .clone()
    }

    /// The error code of a refused install, which changed nothing.
    fn refused(&self) -> String {
        let [theme, verb] = self.command();
        let (_, error) = self.fixture.refused(&[theme, verb, &self.address()]);
        assert_eq!(self.fixture.home.state(), self.before, "{error}");
        assert!(!self.marker.exists(), "something of the package was run");
        error["code"].as_str().unwrap().to_owned()
    }

    fn active(&self) -> Value {
        self.fixture.home.state()["active"].clone()
    }
}

#[test]
fn the_same_package_twice_is_installed_once() {
    for source in SOURCES {
        let case = Case::new(source);
        case.offer(&Theme::new("1.0.0"));
        let first = case.install();
        assert_eq!(first["alreadyInstalled"], false, "{source:?}");
        let once = case.fixture.home.state();
        let second = case.install();
        assert_eq!(second["alreadyInstalled"], true, "{source:?}");
        assert_eq!(second["package"]["digest"], first["package"]["digest"]);
        assert_eq!(case.fixture.home.state(), once, "{source:?}");
        assert_eq!(once["active"], case.before["active"], "not activated");
    }
}

#[test]
fn damaged_archives_and_escaping_paths_stay_outside() {
    let good = Theme::new("1.0.0");
    for source in SOURCES {
        let case = Case::new(source);
        let outside = case.fixture.home.root().join("data/escaped");
        if source == Source::Git {
            case.offer(&good.clone().with(LINK, "assets/link", b"../../../escaped"));
            assert_eq!(case.refused(), "GLINT_SOURCE_GIT_SYMLINK");
        } else {
            let whole = good.archive(case.id());
            case.offer_archive("1.0.0", whole[..whole.len() / 2].to_vec());
            let code = case.refused();
            assert!(code.starts_with("GLINT_PACKAGE_"), "{source:?}: {code}");
            for path in ["../../escaped", "/escaped", "C:/escaped"] {
                case.offer(&good.clone().with(FILE, path, b"x"));
                let code = case.refused();
                assert!(
                    code.starts_with("GLINT_PACKAGE_"),
                    "{source:?} {path}: {code}"
                );
            }
        }
        assert!(!outside.exists());
    }
}

/// A crash at every step before the commit, for the package of every source;
/// then the real binary cleans up, still has the old theme and installs it.
#[test]
fn an_interrupted_install_leaves_the_active_profile() {
    for source in SOURCES {
        for point in [
            FaultPoint::InstallAfterJournal,
            FaultPoint::InstallAfterMove,
            FaultPoint::InstallBeforeCommit,
        ] {
            let case = Case::new(source);
            let theme = Theme::new("1.0.0");
            case.offer(&theme);
            // What the command downloads, handed to an installer that dies.
            fs::write(case.file(), theme.archive(case.id())).unwrap();
            {
                let paths = GlintPaths::under_root(case.fixture.home.root()).unwrap();
                let mut installer = Installer::open(&paths).unwrap();
                let root = installer.staging_root();
                let staged = match source {
                    Source::File => LocalSource::new()
                        .stage(&ThemeSource::LocalArchive { path: case.file() }, &root),
                    Source::Link => {
                        stage_download(&case.file(), &RemoteOrigin::of_link(&case.address()), &root)
                    }
                    Source::Registry => {
                        let origin = RemoteOrigin::Registry {
                            name: "official".to_owned(),
                            url: "https://github.com/Astraive/glint-library.git".to_owned(),
                        };
                        stage_download(&case.file(), &origin, &root)
                    }
                    Source::Git => {
                        let Ok(ThemeSource::Git { url, .. }) = parse_theme_source(&case.address())
                        else {
                            panic!("a Git address");
                        };
                        let origin = RemoteOrigin::Git {
                            url,
                            reference: Some("main".to_owned()),
                            subpath: None,
                            commit: "0".repeat(40),
                        };
                        stage_download(&case.file(), &origin, &root)
                    }
                }
                .unwrap();
                installer.set_fault_injector(move |at: FaultPoint| at == point);
                let error = installer
                    .install(staged.candidate, staged.origin)
                    .unwrap_err();
                assert_eq!(error.code(), ErrorCode::Interrupted);
            }
            let after = case.fixture.home.state();
            assert_eq!(after, case.before, "{source:?} {point:?}");
            assert_eq!(case.install()["alreadyInstalled"], false);
        }
    }
}

#[test]
fn scripts_and_submodules_are_refused_and_never_run() {
    for source in SOURCES {
        let case = Case::new(source);
        let good = Theme::new("1.0.0");
        let script = format!("#!/bin/sh\ntouch '{}'\n", case.marker.display());
        for path in ["postinstall.sh", "assets/readme.txt"] {
            case.offer(&good.clone().with(PROGRAM, path, script.as_bytes()));
            assert_eq!(
                case.refused(),
                "GLINT_PACKAGE_EXECUTABLE_CONTENT",
                "{source:?} {path}"
            );
        }
        if source == Source::Git {
            let commit = "1".repeat(40);
            case.offer(&good.clone().with(SUBMODULE, "vendor", commit.as_bytes()));
            assert_eq!(case.refused(), "GLINT_SOURCE_GIT_SUBMODULE");
        }
        // An npm script is text in a file that nobody reads.
        let touch = format!("touch '{}'", case.marker.display());
        let package = json!({ "scripts": { "preinstall": touch, "postinstall": touch } });
        case.offer(&good.with(FILE, "package.json", package.to_string().as_bytes()));
        case.install();
        assert!(!case.marker.exists(), "{source:?}");
    }
}

#[test]
fn a_required_capability_that_is_not_there_keeps_the_old_theme() {
    for source in SOURCES {
        let case = Case::new(source);
        // One that no version of Glint has.
        let mut unknown = Theme::new("1.0.0");
        unknown.required = vec!["system.shell.exec"];
        case.offer(&unknown);
        assert_eq!(case.refused(), "GLINT_PACKAGE_UNKNOWN_CAPABILITY");

        // One that this computer lacks: installed, but not switched to.
        let mut lacking = Theme::new("1.0.0");
        lacking.required = vec![WRITE];
        case.offer(&lacking);
        case.install();
        let refused = case
            .fixture
            .glint(&["theme", "use", case.id()], MISSING_CAPABILITY, None);
        assert_eq!(refused["error"]["code"], "GLINT_DAEMON_THEME_INCOMPATIBLE");
        assert_eq!(case.active(), case.before["active"], "{source:?}");
    }
}

#[test]
fn an_update_with_more_permissions_needs_a_yes_to_them() {
    for source in SOURCES {
        let case = Case::new(source);
        case.offer(&Theme::new("1.0.0"));
        let old = case.install()["package"]["digest"].clone();
        case.fixture.glint(&["theme", "use", case.id()], OK, None);
        let installed = case.fixture.home.state();

        let mut newer = Theme::new("1.1.0");
        newer.optional.push(WRITE);
        case.offer(&newer);
        let update = ["theme", "update", case.id()];
        if source == Source::File {
            let refused = case.fixture.glint(&update, NOT_FOUND, None);
            assert_eq!(refused["error"]["code"], "GLINT_CLI_NO_UPDATE_SOURCE");
            assert_eq!(case.fixture.home.state(), installed);
            continue;
        }
        let asked = case.fixture.glint(&update, USAGE, None);
        assert_eq!(asked["error"]["code"], "GLINT_CLI_CONFIRMATION_REQUIRED");
        let added = &asked["error"]["details"]["update"]["permissions"]["added"];
        assert_eq!(added[0]["id"], WRITE, "{source:?}: {asked}");
        let yes = [&update[..], &["--yes"]].concat();
        let refused = case.fixture.glint(&yes, PERMISSION_DENIED, None);
        assert_eq!(
            refused["error"]["code"],
            "GLINT_DAEMON_PERMISSION_NOT_APPROVED"
        );
        assert_eq!(refused["error"]["details"]["permissions"], json!([WRITE]));
        assert_eq!(case.fixture.home.state(), installed, "{source:?}");

        let allowed = [&yes[..], &["--allow", WRITE]].concat();
        let done = case.fixture.glint(&allowed, OK, Some("themeUpdate"));
        assert_eq!(done["data"]["state"], "updated");
        assert_eq!(done["data"]["from"]["digest"], old);
        assert_eq!(case.active()["digest"], done["data"]["to"]["digest"]);
        let packages = case.fixture.home.state()["packages"].clone();
        let versions = packages
            .as_array()
            .unwrap()
            .iter()
            .filter(|package| package["id"] == case.id())
            .count();
        assert_eq!(versions, 2, "{source:?}: the old version stays");
    }
}
