//! The cache of Git objects (SRC-006): shared safely, used again, and never
//! trusted.
//!
//! Run with `cargo test -p glint-sources --test cache`.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Barrier;
use std::thread;

use glint_sources::http::HttpClient;
use glint_sources::{GitSource, PackageSource, SourceError, StagedPackage, ThemeSource};
use support::Internet;
use support::repository::{Repository, file, theme};

const URL: &str = "https://github.com/me/themes.git";
const ADDRESS: &str = "github.com/me/themes.git";

struct Fixture {
    internet: Internet,
    dir: tempfile::TempDir,
    commit: String,
}

impl Fixture {
    /// A repository with two themes and more.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let repository = Repository::new(dir.path().join("server.git"));
        let mut files = theme("one/", "<p>one</p>");
        files.extend(theme("two/", "<p>two</p>"));
        files.push(file("rest.txt", "rest"));
        let commit = repository.commit("main", &files);
        let internet = Internet::new();
        internet.serve_git(ADDRESS, &repository.dir, None);
        fs::create_dir(dir.path().join("staging")).unwrap();
        Self {
            internet,
            dir,
            commit,
        }
    }

    fn cache(&self) -> PathBuf {
        self.dir.path().join("cache")
    }

    fn stage(&self, reference: &str, subpath: &str) -> Result<StagedPackage, SourceError> {
        let http = HttpClient::through_proxy(&self.internet.proxy(), &self.internet.root_der);
        GitSource::new(http.unwrap(), self.cache()).stage(
            &ThemeSource::Git {
                url: URL.into(),
                reference: Some(reference.into()),
                subpath: Some(subpath.into()),
            },
            &self.dir.path().join("staging"),
        )
    }

    /// What was asked for since the last time.
    fn wants(&self) -> usize {
        let heads = self.internet.heads();
        heads
            .iter()
            .map(|(_, head)| head.matches("want ").count())
            .sum()
    }
}

/// Every object in the cache.
fn objects(cache: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(cache).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(objects(&path));
        } else if path.extension().is_none() {
            found.push(path);
        }
    }
    found
}

#[test]
fn a_second_theme_shares_what_the_first_one_downloaded() {
    let fixture = Fixture::new();
    fixture.stage("main", "one").unwrap();
    assert_eq!(fixture.wants(), 1 + 2, "the commit, then the two files");
    let count = objects(&fixture.cache()).len();

    // The manifest is the same file in both.
    fixture.stage("main", "two").unwrap();
    assert_eq!(fixture.wants(), 1, "only the page that is not there yet");
    assert_eq!(objects(&fixture.cache()).len(), count + 1);

    // The same again: only the name is looked up, and a commit not even that.
    fixture.stage("main", "two").unwrap();
    assert_eq!(fixture.wants(), 0);
    let commit = fixture.commit.clone();
    fixture.stage(&commit, "two").unwrap();
    assert!(fixture.internet.requests().is_empty());
}

#[test]
fn two_installs_at_once_share_the_cache() {
    let fixture = Fixture::new();
    let start = Barrier::new(4);
    let digests: Vec<[u8; 32]> = thread::scope(|scope| {
        let installs: Vec<_> = ["one", "two", "one", "two"]
            .into_iter()
            .map(|theme| {
                let (fixture, start) = (&fixture, &start);
                scope.spawn(move || {
                    start.wait();
                    fixture.stage("main", theme).unwrap().candidate.sha256
                })
            })
            .collect();
        installs
            .into_iter()
            .map(|install| install.join().unwrap())
            .collect()
    });
    assert_eq!(digests[0], digests[2]);
    assert_eq!(digests[1], digests[3]);
    assert_ne!(digests[0], digests[1]);
    assert_eq!(
        fixture.wants(),
        1 + 3,
        "the commit once, and each of the three files once"
    );
}

#[test]
fn a_damaged_cache_is_downloaded_again() {
    let mut fixture = Fixture::new();
    let good = fixture.stage("main", "one").unwrap();
    let commit = fixture.commit.clone();

    for damage in [
        // Another content, cut off, and gone.
        (|path: &Path| fs::write(path, "blob 5\0other").unwrap()) as fn(&Path),
        |path| {
            let half = fs::read(path).unwrap();
            fs::write(path, &half[..half.len() / 2]).unwrap();
        },
        |path| fs::remove_file(path).unwrap(),
    ] {
        for path in objects(&fixture.cache()) {
            damage(&path);
            let again = fixture.stage(&commit, "one").unwrap();
            assert_eq!(again.candidate.sha256, good.candidate.sha256, "{path:?}");
        }
        objects(&fixture.cache())
            .iter()
            .for_each(|path| damage(path));
        let again = fixture.stage(&commit, "one").unwrap();
        assert_eq!(again.candidate.sha256, good.candidate.sha256);
    }

    // Without a network a damaged object is an error, never a wrong theme.
    fixture.internet.disconnect();
    fixture.stage(&commit, "one").unwrap();
    for path in objects(&fixture.cache()) {
        fs::write(path, "blob 5\0other").unwrap();
    }
    assert!(fixture.stage(&commit, "one").is_err());
}
