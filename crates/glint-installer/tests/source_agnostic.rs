//! One pipeline for every source (INS-007): the same theme from a registry, a
//! Git repository, a link, a local archive and a local directory is the same
//! package and the same installed release. Only where it came from differs.
//!
//! The registry's archive is downloaded and staged the way `glint theme
//! install` does it; the server is the fixture of `glint-sources`. Run with
//! `cargo test -p glint-installer --test source_agnostic`.

#[path = "../../glint-sources/tests/support/mod.rs"]
mod remote;
mod support;

use std::fs;
use std::path::{Path, PathBuf};

use glint_installer::InstalledPackage;
use glint_sources::http::HttpClient;
use glint_sources::{
    ArtifactSource, GitSource, LocalSource, PackageSource, RemoteOrigin, StagedPackage,
    ThemeSource, stage_download,
};
use remote::repository::{Entry, FILE, Repository};
use remote::{Internet, Reply};
use support::Home;

const ID: &str = "dev.example.midnight";
const LINK: &str = "https://downloads.example/midnight.glint";
const REPOSITORY: &str = "https://github.com/me/themes.git";

/// Every file below `dir`, with `base` in front of its name.
fn files(dir: &Path, base: &str) -> Vec<Entry> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = format!("{base}{}", path.file_name().unwrap().to_str().unwrap());
        if path.is_dir() {
            found.extend(files(&path, &format!("{name}/")));
        } else {
            found.push((FILE, name, fs::read(path).unwrap()));
        }
    }
    found
}

/// What an installed release is, without its origin and the times. The path is
/// relative to the store.
fn release(home: &Home, package: &InstalledPackage) -> Vec<String> {
    let below = |path: &PathBuf| {
        let path = path.strip_prefix(home.paths.store_dir()).unwrap();
        path.display().to_string()
    };
    vec![
        package.digest.clone(),
        package.kind.clone(),
        package.id.clone(),
        package.version.clone(),
        package.archive_size.to_string(),
        below(&package.path),
        below(&package.archive_path),
        package.signing.clone(),
        fs::read_to_string(package.path.join("glint.json")).unwrap(),
    ]
}

#[test]
fn the_same_theme_is_the_same_release_from_every_source() {
    let sources = Home::new();
    let archive = sources.archive(ID, "1.2.3");
    let directory = sources.sources.join(format!("{ID}-1.2.3"));
    let internet = Internet::new();
    internet.serve(
        "downloads.example/midnight.glint",
        Reply::body(fs::read(&archive).unwrap()),
    );
    let repository = Repository::new(sources.tmp.path().join("server.git"));
    let commit = repository.commit("main", &files(&directory, "themes/midnight/"));
    internet.serve_git("github.com/me/themes.git", &repository.dir, None);
    let http = HttpClient::through_proxy(&internet.proxy(), &internet.root_der).unwrap();

    let links = ArtifactSource::new(http.clone());
    let git = GitSource::new(http, sources.tmp.path().join("git"));
    let link = ThemeSource::ArtifactUrl {
        url: LINK.into(),
        sha256: None,
    };
    let in_git = ThemeSource::Git {
        url: REPOSITORY.into(),
        reference: None,
        subpath: Some("themes/midnight".into()),
    };
    let from_registry = |staging: &Path| {
        let download = links.download(LINK, None, staging).unwrap();
        let origin = RemoteOrigin::Registry {
            name: "official".into(),
            url: "https://github.com/me/library.git".into(),
        };
        stage_download(download.path(), &origin, staging).unwrap()
    };
    let local = LocalSource::new();
    let file = ThemeSource::LocalArchive { path: archive };
    let folder = ThemeSource::LocalDirectory { path: directory };
    type Stage<'a> = Box<dyn Fn(&Path) -> StagedPackage + 'a>;
    let cases: Vec<(&str, Stage<'_>)> = vec![
        (
            "local",
            Box::new(|staging| local.stage(&file, staging).unwrap()),
        ),
        (
            "local",
            Box::new(|staging| local.stage(&folder, staging).unwrap()),
        ),
        (
            "registry:https://github.com/me/library.git",
            Box::new(from_registry),
        ),
        (
            "git:https://github.com/me/themes.git#themes/midnight",
            Box::new(|staging| git.stage(&in_git, staging).unwrap()),
        ),
        (
            "artifact:https://downloads.example/midnight.glint",
            Box::new(|staging| links.stage(&link, staging).unwrap()),
        ),
    ];

    let mut first = None;
    for (origin, stage) in &cases {
        let home = Home::new();
        let mut installer = home.open();
        let staged = stage(&installer.staging_root());
        let candidate = &staged.candidate;
        let package = (
            candidate.sha256,
            candidate.manifest.clone(),
            candidate.files.clone(),
            candidate.archive_size,
        );
        let installed = installer.install(staged.candidate, staged.origin).unwrap();
        assert_eq!(installed.origin, *origin);
        let is_git = origin.starts_with("git:");
        assert_eq!(installed.git_commit.is_some(), is_git, "{origin}");
        assert!(installed.git_commit.is_none_or(|found| found == commit));
        let installed = installer.package(&installed.digest).unwrap().unwrap();

        let found = (package, release(&home, &installed));
        let first = first.get_or_insert_with(|| found.clone());
        assert_eq!(*first, found, "{origin}");
    }
}
