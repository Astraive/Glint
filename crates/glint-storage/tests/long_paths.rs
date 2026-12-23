//! Data paths beyond Windows' `MAX_PATH` (INS-010): the state database opens
//! where the caller asked for it, or the path is refused with its length
//! before SQLite is called. Nothing is lost and no other directory is used.
//!
//! The lengths apply on every platform, so the same cases run everywhere;
//! only on Windows does 260 mean anything to the operating system.
//!
//! Run with `cargo test -p glint-storage --test long_paths`.

use std::fs;
use std::path::{Path, PathBuf};

use glint_storage::{
    ErrorCategory, ErrorCode, GlintPaths, MAX_DATABASE_PATH_BYTES, Storage, read_active_theme,
};

const DIGEST: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// What `data/glint.sqlite3` adds to a root, with both separators.
const TAIL: usize = "/data/glint.sqlite3".len();

/// A root below `base` that makes the database path `total` bytes long, when
/// `base` itself counts as `base_length` bytes.
fn root_for(base: &Path, base_length: usize, total: usize) -> PathBuf {
    let mut root = base.to_owned();
    let mut left = total - base_length - TAIL;
    assert!(left >= 2, "the temporary directory is too deep: {base:?}");
    while left > 0 {
        // Never leave a rest of one byte: a component needs a separator too.
        let take = match left {
            0..=100 => left,
            101 => 99,
            _ => 100,
        };
        root.push("d".repeat(take - 1));
        left -= take;
    }
    root
}

/// A root whose database path is `total` bytes long in the form SQLite gets.
fn root_for_sqlite(base: &Path, total: usize) -> PathBuf {
    let canonical = fs::canonicalize(base).unwrap();
    root_for(base, canonical.as_os_str().len(), total)
}

/// Every file below `dir`, relative to it.
fn files(dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, base: &Path, out: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, base, out);
            } else {
                out.push(path.strip_prefix(base).unwrap().to_owned());
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// Open, write, reopen and read back, with every file inside `paths`.
fn assert_usable(tmp: &Path, paths: &GlintPaths) {
    let mut storage = Storage::open(paths).unwrap();
    assert!(storage.recovery().is_none());
    storage.set_active_theme("default", DIGEST).unwrap();
    drop(storage);

    let storage = Storage::open(paths).unwrap();
    assert!(storage.recovery().is_none());
    let active = storage.active_theme().unwrap().unwrap();
    assert_eq!(active.package_digest, DIGEST);
    drop(storage);
    assert_eq!(read_active_theme(paths).unwrap(), active);

    assert!(paths.database_file().is_file());
    for file in files(tmp) {
        assert!(
            tmp.join(&file).starts_with(paths.data_dir()),
            "{file:?} is outside the data directory"
        );
    }
}

#[test]
fn a_path_of_259_characters_opens() {
    let tmp = tempfile::tempdir().unwrap();
    let root = root_for(tmp.path(), tmp.path().as_os_str().len(), 259);
    let paths = GlintPaths::under_root(root).unwrap();
    assert_eq!(paths.database_file().as_os_str().len(), 259);
    assert_usable(tmp.path(), &paths);
}

#[test]
fn a_path_over_max_path_opens_in_the_requested_directory() {
    for total in [260, 261, 268, 400] {
        let tmp = tempfile::tempdir().unwrap();
        let root = root_for(tmp.path(), tmp.path().as_os_str().len(), total);
        let paths = GlintPaths::under_root(root).unwrap();
        assert_eq!(paths.database_file().as_os_str().len(), total);
        assert_usable(tmp.path(), &paths);
    }
}

#[test]
fn state_written_at_a_short_path_is_still_there_at_a_long_one() {
    let tmp = tempfile::tempdir().unwrap();
    let short = GlintPaths::under_root(tmp.path().join("glint")).unwrap();
    Storage::open(&short)
        .unwrap()
        .set_active_theme("default", DIGEST)
        .unwrap();

    let root = root_for(tmp.path(), tmp.path().as_os_str().len(), 300);
    fs::create_dir_all(root.parent().unwrap()).unwrap();
    fs::rename(tmp.path().join("glint"), &root).unwrap();
    let long = GlintPaths::under_root(root).unwrap();
    let storage = Storage::open(&long).unwrap();
    assert!(storage.recovery().is_none());
    assert_eq!(
        storage.active_theme().unwrap().unwrap().package_digest,
        DIGEST
    );
}

#[test]
fn the_longest_supported_path_opens_and_one_more_byte_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let longest = root_for_sqlite(tmp.path(), MAX_DATABASE_PATH_BYTES);
    assert_usable(tmp.path(), &GlintPaths::under_root(longest).unwrap());

    let tmp = tempfile::tempdir().unwrap();
    let root = root_for_sqlite(tmp.path(), MAX_DATABASE_PATH_BYTES + 1);
    let paths = GlintPaths::under_root(&root).unwrap();
    let error = Storage::open(&paths).unwrap_err();
    assert_eq!(error.code(), ErrorCode::Database);
    assert_eq!(error.category(), ErrorCategory::Unsupported);
    let message = error.to_string();
    for part in [
        "GLINT_STORAGE_DATABASE",
        &format!("{} bytes", MAX_DATABASE_PATH_BYTES + 1),
        &format!("at most {MAX_DATABASE_PATH_BYTES}"),
    ] {
        assert!(message.contains(part), "{part} missing: {message}");
    }
    assert!(!message.contains("dddd"), "the path is not shown");
    assert_eq!(files(tmp.path()), Vec::<PathBuf>::new());
}

/// Safe mode moves databases aside; an over-long path is no reason to.
#[test]
fn a_refused_path_keeps_the_existing_state() {
    let tmp = tempfile::tempdir().unwrap();
    let short = GlintPaths::under_root(tmp.path().join("glint")).unwrap();
    Storage::open(&short)
        .unwrap()
        .set_active_theme("default", DIGEST)
        .unwrap();

    let root = root_for_sqlite(tmp.path(), MAX_DATABASE_PATH_BYTES + 1);
    fs::create_dir_all(root.parent().unwrap()).unwrap();
    fs::rename(tmp.path().join("glint"), &root).unwrap();
    let long = GlintPaths::under_root(&root).unwrap();
    let files_before = files(tmp.path());
    let bytes_before = fs::read(long.database_file()).unwrap();

    for result in [Storage::open(&long), Storage::open_or_set_aside(&long)] {
        assert_eq!(result.unwrap_err().code(), ErrorCode::Database);
    }
    assert_eq!(files(tmp.path()), files_before);
    assert_eq!(fs::read(long.database_file()).unwrap(), bytes_before);
    // The record beside the database still names the active theme.
    assert_eq!(read_active_theme(&long).unwrap().package_digest, DIGEST);

    fs::rename(&root, tmp.path().join("glint")).unwrap();
    let storage = Storage::open(&short).unwrap();
    assert!(storage.recovery().is_none());
    assert_eq!(
        storage.active_theme().unwrap().unwrap().package_digest,
        DIGEST
    );
}

/// Scratch only: shows what the ordinary path does without `sqlite_file`.
#[test]
fn control_ordinary_path() {
    let tmp = tempfile::tempdir().unwrap();
    for total in [259, 260, 300] {
        let root = root_for(tmp.path(), tmp.path().as_os_str().len(), total);
        let paths = GlintPaths::under_root(root).unwrap();
        paths.ensure_dirs().unwrap();
        let result = glint_storage::rusqlite::Connection::open(paths.database_file());
        println!("CONTROL {total}: opened={}", result.is_ok());
    }
}
