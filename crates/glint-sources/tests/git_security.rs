//! What a hostile or unlucky Git repository cannot do (SRC-004): nothing in it
//! is run, and a submodule, a symbolic link or a Git LFS pointer is refused
//! with its own code.
//!
//! Run with `cargo test -p glint-sources --test git_security`.

mod support;

use std::fs;

use glint_package::{ErrorCode, PackageError, PathRejection};
use glint_sources::http::HttpClient;
use glint_sources::{
    GitSource, PackageSource, SourceError, SourceErrorCode as C, StagedPackage, ThemeSource,
};
use support::repository::{Entry, LINK, PROGRAM, Repository, SUBMODULE, file, theme};
use support::{Internet, Reply};

const URL: &str = "https://github.com/me/themes.git";
const ADDRESS: &str = "github.com/me/themes.git";

/// Stage the theme with `extra` files from a new repository.
fn stage(extra: &[Entry]) -> Result<StagedPackage, SourceError> {
    let dir = tempfile::tempdir().unwrap();
    let repository = Repository::new(dir.path().join("server.git"));
    let files = [&theme("", "<p>one</p>"), extra].concat();
    repository.commit("main", &files);
    let internet = Internet::new();
    internet.serve_git(ADDRESS, &repository.dir, None);
    let staged = stage_from(&internet, dir.path());
    if staged.is_err() {
        let left = fs::read_dir(dir.path().join("staging")).unwrap().count();
        assert_eq!(left, 0, "a refused theme leaves nothing");
    }
    staged
}

fn stage_from(internet: &Internet, dir: &std::path::Path) -> Result<StagedPackage, SourceError> {
    let staging = dir.join("staging");
    fs::create_dir_all(&staging).unwrap();
    let http = HttpClient::through_proxy(&internet.proxy(), &internet.root_der).unwrap();
    let source = ThemeSource::Git {
        url: URL.into(),
        reference: None,
        subpath: None,
    };
    GitSource::new(http, dir.join("cache")).stage(&source, &staging)
}

fn entry(mode: &'static str, path: &str, content: &str) -> Entry {
    (mode, path.to_owned(), content.as_bytes().to_vec())
}

#[test]
fn submodules_links_and_lfs_pointers_are_refused_by_name() {
    let pointer = "version https://git-lfs.github.com/spec/v1\noid sha256:4d7a\nsize 12345\n";
    for (extra, code) in [
        (
            entry(SUBMODULE, "assets/icons", &"1".repeat(40)),
            C::GitSubmodule,
        ),
        // Out of the repository, within it, and to a whole directory.
        (
            entry(LINK, "assets/a.png", "../../../etc/passwd"),
            C::GitSymlink,
        ),
        (entry(LINK, "assets/a.png", "/etc/passwd"), C::GitSymlink),
        (
            entry(LINK, "assets/a.html", "../dist/panel/index.html"),
            C::GitSymlink,
        ),
        (entry(LINK, "assets", "dist"), C::GitSymlink),
        (entry(LINK, "node_modules", "/tmp"), C::GitSymlink),
        (file("assets/background.png", pointer), C::GitLfsPointer),
    ] {
        let path = extra.1.clone();
        let error = stage(&[extra]).unwrap_err();
        assert_eq!(error.code(), code, "{path}: {error}");
        assert!(error.to_string().contains(&path), "{error}");
    }
}

/// Hooks, filters and submodule settings are files that nobody reads, and an
/// executable is none after the download.
#[test]
fn nothing_in_a_repository_is_run() {
    let marker = std::env::temp_dir().join(format!("glint-hook-{}", std::process::id()));
    let script = format!("#!/bin/sh\ntouch '{}'\n", marker.display());
    let inert = [
        entry(PROGRAM, ".githooks/post-checkout", &script),
        entry(PROGRAM, ".husky/post-merge", &script),
        file(".gitattributes", "* filter=evil diff=evil\n"),
        file(".gitconfig", "[filter \"evil\"]\n\tsmudge = touch x\n"),
        file(
            ".gitmodules",
            "[submodule \"x\"]\n\tpath = x\n\turl = ext::sh -c touch% x\n\tupdate = !touch x\n",
        ),
        file(
            "package.json",
            r#"{ "scripts": { "postinstall": "touch x" } }"#,
        ),
    ];
    let staged = stage(&inert).unwrap();
    let files: Vec<&str> = staged
        .candidate
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    assert_eq!(files.len(), 2, "{files:?}");
    assert!(!marker.exists());

    // In a directory that belongs to the theme a script is refused, whatever
    // its mode, by the rules every package has.
    for hook in [
        entry(PROGRAM, "hooks/post-checkout", &script),
        file("hooks/post-checkout", &script),
        file("setup.exe", "MZ"),
    ] {
        let error = stage(&[hook]).unwrap_err();
        let package = error.package_error().expect("a verdict about the package");
        assert_eq!(package.code(), ErrorCode::ExecutableContent, "{error}");
    }
    assert!(!marker.exists());
}

#[test]
fn hostile_names_never_reach_the_disk() {
    for (path, reason) in [
        ("a\\..\\..\\b", PathRejection::Backslash),
        ("C:evil.txt", PathRejection::DriveOrColon),
        ("con.txt", PathRejection::ReservedDeviceName),
        ("trailing.", PathRejection::TrailingDotOrSpace),
        ("bell\u{7}", PathRejection::ControlChar),
        ("caf\u{e9}", PathRejection::NonAscii),
    ] {
        let error = stage(&[file(path, "x")]).unwrap_err();
        match error.package_error() {
            Some(PackageError::UnsafePath { reason: found, .. }) => assert_eq!(*found, reason),
            _ => panic!("{path}: {error}"),
        }
    }
    let error = stage(&[file("A.txt", "1"), file("a.txt", "2")]).unwrap_err();
    let package = error.package_error().unwrap();
    assert_eq!(package.code(), ErrorCode::PathCollision, "{error}");
    let deep = format!("{}x.txt", "d/".repeat(40));
    let error = stage(&[file(&deep, "x")]).unwrap_err();
    assert_eq!(error.code(), C::PackageRejected, "{error}");
}

/// Few directories that name each other many times are a huge theme without a
/// single file.
#[test]
fn directories_that_unfold_are_counted() {
    for bottom in [vec![], vec![file(".hidden", "x")]] {
        let dir = tempfile::tempdir().unwrap();
        let repository = Repository::new(dir.path().join("server.git"));
        let mut tree = repository.tree(&bottom);
        for _ in 0..12 {
            let level: String = (0..20)
                .map(|n| format!("040000 tree {tree}\td{n}\0"))
                .collect();
            tree = repository.run(&["mktree", "-z"], level.as_bytes());
        }
        let theme = repository.tree(&theme("", "<p>one</p>"));
        let root = repository.run(&["ls-tree", "-z", &theme], b"");
        let root = format!("{root}040000 tree {tree}\tassets\0");
        let root = repository.run(&["mktree", "-z"], root.as_bytes());
        repository.commit_tree("main", &root);

        let internet = Internet::new();
        internet.serve_git(ADDRESS, &repository.dir, None);
        let error = stage_from(&internet, dir.path()).unwrap_err();
        let package = error.package_error().expect("a verdict about the package");
        assert_eq!(package.code(), ErrorCode::TooManyEntries, "{error}");
    }
}

/// Text of the server can change what a terminal shows, so none of it is
/// repeated as it is: not in the first answer, nor in the list of names, nor in
/// the name of a file.
#[test]
fn nothing_from_a_server_reaches_the_terminal_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let repository = Repository::new(dir.path().join("server.git"));
    let theme = repository.tree(&theme("", "<p>one</p>"));
    let blob = repository.blob(b"x");
    let mut root = repository.run(&["ls-tree", "-z", &theme], b"").into_bytes();
    root.extend(format!("100644 blob {blob}\t").bytes());
    root.extend(b"\x1b]0;owned\x07\xff\0");
    let root = repository.run(&["mktree", "-z"], &root);
    repository.commit_tree("main", &root);

    let refusal = format!("ERR \x1b]0;owned\x07{}", "a".repeat(1000));
    let refusal = format!("{:04x}{refusal}0000", refusal.len() + 4).into_bytes();
    let discovery = format!("{ADDRESS}/info/refs?service=git-upload-pack");
    let service = format!("{ADDRESS}/git-upload-pack");
    for (what, address, reply) in [
        (
            "the first answer",
            &discovery,
            Some(Reply::body(refusal.clone())),
        ),
        ("the names", &service, Some(Reply::Posted(refusal))),
        ("the name of a file", &service, None),
    ] {
        let internet = Internet::new();
        internet.serve_git(ADDRESS, &repository.dir, None);
        if let Some(reply) = reply {
            internet.serve(address, reply);
        }
        let error = stage_from(&internet, dir.path()).unwrap_err();
        assert_eq!(error.code(), C::GitProtocol, "{what}: {error}");
        let text = error.to_string();
        assert!(text.contains("owned"), "{what}: {text}");
        assert!(!text.contains(char::is_control), "{what}: {text}");
        assert!(text.len() < 400, "{what}: {text}");
    }
}

/// A server that lies about the objects, or sends something else.
#[test]
fn a_hostile_server_gets_an_error_not_a_theme() {
    let dir = tempfile::tempdir().unwrap();
    let repository = Repository::new(dir.path().join("server.git"));
    repository.commit("main", &theme("", "<p>one</p>"));
    let other = Repository::new(dir.path().join("other.git"));
    let wrong = other.commit("main", &theme("", "<p>evil</p>"));
    let pack = other.run(&["pack-objects", "--all", "-q", "pack"], b"");
    let pack = fs::read(other.dir.join(format!("pack-{pack}.pack"))).unwrap();
    let service = format!("{ADDRESS}/git-upload-pack");
    let commit = "0123456789012345678901234567890123456789";

    let line = |content: &[u8]| {
        let mut line = format!("{:04x}", content.len() + 4).into_bytes();
        line.extend(content);
        line
    };
    let names = line(format!("{commit} HEAD\n").as_bytes());
    let mut good = [
        line(b"packfile\n"),
        line(&[b"\x01", pack.as_slice()].concat()),
    ]
    .concat();
    good.extend(b"0000");
    for (what, answer) in [
        ("another commit than the one that was asked for", good),
        ("no pack", b"0000".to_vec()),
        ("text", b"hello, this is no packet".to_vec()),
        ("an error", line(b"ERR \x1b[31mno\n")),
        (
            "an error in the pack",
            [line(b"packfile\n"), line(b"\x03fatal: no")].concat(),
        ),
        (
            "rubbish in the pack",
            [line(b"packfile\n"), line(b"\x01PACKrubbish...")].concat(),
        ),
        ("a cut off answer", line(b"packfile\n")[..9].to_vec()),
    ] {
        let internet = Internet::new();
        internet.serve_git(ADDRESS, &repository.dir, None);
        // The first request with a body asks for names, all others for objects.
        internet.serve_once(&service, Reply::Posted([&names[..], b"0000"].concat()));
        internet.serve(&service, Reply::Posted(answer));
        let error = stage_from(&internet, dir.path()).unwrap_err();
        assert_eq!(error.code(), C::GitProtocol, "{what}: {error}");
        assert!(!error.to_string().contains('\u{1b}'), "{what}: {error}");
    }
    assert_ne!(wrong, commit);
}
