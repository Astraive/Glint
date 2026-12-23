//! Staging through directory handles, and the limit on full paths (PKG-007).
//!
//! The deterministic cases, a directory swapped for a link between two
//! entries and a swapped staging directory, are unit tests of the `staging`
//! module. Here another thread interferes with a real extraction.
//!
//! Run with `cargo test -p glint-package --test staging_handles`.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use glint_package::{
    ErrorCode as C, MAX_PACKAGE_PATH_LEN, PackageCandidate, PackageError, PackageLimits,
    check_path_len, inspect_archive_in,
};
use support::*;

fn inspect_at(archive: &Path, staging_root: &Path) -> Result<PackageCandidate, PackageError> {
    inspect_archive_in(archive, &PackageLimits::default(), staging_root)
}

/// A link to the directory `target` at `link`: a symlink, or on Windows a
/// junction, which needs no privilege.
fn link_dir(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        let output = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .unwrap();
        assert!(output.status.success(), "mklink /J failed: {output:?}");
    }
}

/// Until `done`, look for the extracted `bulk` directory. Move it out of
/// staging and put `link` in its place. Returns whether it was moved.
fn swap_bulk(staging_root: &Path, aside: &Path, link: &Path, done: &AtomicBool) -> bool {
    while !done.load(Ordering::Relaxed) {
        let Some(package) = fs::read_dir(staging_root)
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .next()
        else {
            continue;
        };
        let bulk = package.join("root/bulk");
        if fs::rename(&bulk, aside).is_ok() {
            // Fails if the extraction has made a new `bulk` by now.
            let _ = fs::rename(link, &bulk);
            return true;
        }
    }
    false
}

#[test]
fn a_directory_swapped_during_extraction_is_refused_with_no_write_outside() {
    let mut entries = good_entries();
    entries.extend((0..2000).map(|n| RawEntry::stored(format!("bulk/{n}.txt"), "x")));
    let bytes = build_zip(&entries);

    // The other thread may come too late, so try until it was in time once.
    for _ in 0..50 {
        let sandbox = Sandbox::new(&bytes);
        let outside = sandbox.dir.path().join("outside");
        fs::create_dir(&outside).unwrap();
        let link = sandbox.dir.path().join("link");
        link_dir(&outside, &link);
        let aside = sandbox.dir.path().join("aside");
        let done = AtomicBool::new(false);
        let (result, swapped) = thread::scope(|scope| {
            let other = scope.spawn(|| swap_bulk(&sandbox.staging_root, &aside, &link, &done));
            let result = inspect_at(&sandbox.archive, &sandbox.staging_root);
            done.store(true, Ordering::Relaxed);
            (result, other.join().unwrap())
        });
        assert_eq!(
            fs::read_dir(&outside).unwrap().count(),
            0,
            "nothing is written through the link"
        );
        if swapped {
            let error = result.expect_err("a swapped directory must be refused");
            // `Io`: an entry vanished while the tree was being sealed.
            assert!(
                matches!(error.code(), C::StagingConflict | C::Io),
                "{error}"
            );
            assert_eq!(
                fs::read_dir(&sandbox.staging_root).unwrap().count(),
                0,
                "no partial state"
            );
            return;
        }
        result.expect("an undisturbed extraction succeeds");
    }
    panic!("the directory was never swapped in time");
}

#[test]
fn the_path_limit_counts_the_whole_path() {
    let root = PathBuf::from("r".repeat(300));
    let fits = MAX_PACKAGE_PATH_LEN - 301;
    check_path_len(&root, &"e".repeat(fits)).unwrap();
    let error = check_path_len(&root, &"e".repeat(fits + 1)).unwrap_err();
    assert_eq!(error.code(), C::PathTooLong);
    assert!(error.to_string().contains("521 bytes"), "{error}");
}

/// Entry names of `len` bytes with components of legal length.
fn long_name(len: usize) -> String {
    let name = format!("{}/{}", "d".repeat(100), "f".repeat(len - 101));
    assert_eq!(name.len(), len);
    name
}

#[test]
fn a_staged_path_fits_up_to_the_limit_and_not_beyond() {
    let sandbox = Sandbox::new(&build_zip(&good_entries()));
    // Deep enough that a legal entry name reaches the limit, on Windows far
    // beyond `MAX_PATH`.
    let mut staging_root = sandbox.staging_root.clone();
    while staging_root.as_os_str().len() < 260 {
        staging_root.push("s".repeat(30));
    }
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(&staging_root).unwrap();

    // All staging directories of one process have names of one length here.
    let candidate = inspect_at(&sandbox.archive, &staging_root).unwrap();
    let fits = MAX_PACKAGE_PATH_LEN - candidate.extracted_root.as_os_str().len() - 1;
    drop(candidate);
    let stage = |name: &str| {
        fs::write(
            &sandbox.archive,
            good_plus(vec![RawEntry::stored(name, "long")]),
        )
        .unwrap();
        inspect_at(&sandbox.archive, &staging_root)
    };

    let name = long_name(fits);
    let candidate = stage(&name).unwrap();
    let path = candidate.extracted_root.join(&name);
    assert_eq!(path.as_os_str().len(), MAX_PACKAGE_PATH_LEN);
    assert_eq!(fs::read(&path).unwrap(), b"long");
    drop(candidate);

    let error = stage(&long_name(fits + 1)).unwrap_err();
    assert_eq!(error.code(), C::PathTooLong, "{error}");
    assert_eq!(fs::read_dir(&staging_root).unwrap().count(), 0);
}
