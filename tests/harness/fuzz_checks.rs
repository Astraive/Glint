//! What must hold for every untrusted input (SEC-007). The fuzz targets in
//! `fuzz/` include this file and call it with generated input; the
//! `fuzz-regressions` suite calls it with committed input on every OS.
//!
//! A check panics when an invariant breaks: no panic inside the parser, a
//! typed error for whatever is refused, results within the limits and no
//! write outside the staging root. Time and memory are bounded from outside,
//! by libFuzzer's `-timeout`, `-malloc_limit_mb` and `-rss_limit_mb`.

use std::fs;
use std::path::Path;

use glint_package::{PackageLimits, inspect_archive_in};
use glint_schema::{
    MAX_MANIFEST_BYTES, MAX_PROFILE_BYTES, ProfileError, parse_profile, parse_profile_lock,
    parse_theme_manifest,
};

/// Panics if an invariant does not hold for the input.
pub type Check = fn(&[u8]);

/// The checks by corpus directory name, which is also the fuzz target name.
pub const TARGETS: [(&str, Check); 4] = [
    ("manifest", manifest),
    ("profile", profile),
    ("profile_lock", profile_lock),
    ("archive", archive),
];

/// `glint.json`.
pub fn manifest(input: &[u8]) {
    let Ok(text) = std::str::from_utf8(input) else {
        return; // The parser takes text; `archive` covers raw bytes.
    };
    match parse_theme_manifest(text) {
        Ok(manifest) => {
            assert!(input.len() <= MAX_MANIFEST_BYTES);
            assert!(
                !(cfg!(feature = "planted-panic") && manifest.name.contains('~')),
                "planted panic"
            );
        }
        Err(error) => assert_typed(error.code().as_str(), "GLINT_MANIFEST_"),
    }
}

/// `profile.json`.
pub fn profile(input: &[u8]) {
    check_profile(input, |text| parse_profile(text).map(drop));
}

/// `profile.lock`.
pub fn profile_lock(input: &[u8]) {
    check_profile(input, |text| parse_profile_lock(text).map(drop));
}

fn check_profile(input: &[u8], parse: fn(&str) -> Result<(), ProfileError>) {
    let Ok(text) = std::str::from_utf8(input) else {
        return;
    };
    match parse(text) {
        Ok(()) => assert!(input.len() <= MAX_PROFILE_BYTES),
        Err(error) => assert_typed(error.code().as_str(), "GLINT_PROFILE_"),
    }
}

/// A `.glint` archive, through the real reader and the real file system.
pub fn archive(input: &[u8]) {
    // Small enough that a few kilobytes of input can reach every limit.
    let limits = PackageLimits {
        max_archive_bytes: 1024 * 1024,
        max_entries: 64,
        max_total_uncompressed: 4 * 1024 * 1024,
        max_file_uncompressed: 2 * 1024 * 1024,
        ratio_min_bytes: 64 * 1024,
        max_scanned_text_bytes: 1024 * 1024,
        ..PackageLimits::default()
    };
    let sandbox = tempfile::tempdir().unwrap();
    let source = sandbox.path().join("input.glint");
    let staging = sandbox.path().join("staging");
    fs::write(&source, input).unwrap();
    fs::create_dir(&staging).unwrap();

    match inspect_archive_in(&source, &limits, &staging) {
        Ok(package) => {
            assert!(package.archive_size <= limits.max_archive_bytes);
            assert!(package.files.len() + package.directories.len() <= limits.max_entries);
            assert!(package.total_uncompressed <= limits.max_total_uncompressed);
            for file in &package.files {
                assert!(file.size <= limits.max_file_uncompressed, "{}", file.path);
            }
            assert_eq!(names(&staging).len(), 1);
            assert!(package.staging_dir().starts_with(&staging));
            assert_eq!(
                regular_bytes(&package.extracted_root),
                package.total_uncompressed
            );
        }
        Err(error) => assert_typed(error.code().as_str(), "GLINT_PACKAGE_"),
    }

    // The package, or what was left of a refused one, is gone again and
    // nothing appeared beside the staging root.
    assert_eq!(names(&staging), [""; 0]);
    assert_eq!(names(sandbox.path()), ["input.glint", "staging"]);
    assert_eq!(fs::read(&source).unwrap(), input);
}

fn assert_typed(code: &str, prefix: &str) {
    assert!(code.starts_with(prefix), "untyped rejection: {code}");
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Total size of a tree that must hold only directories and regular files.
fn regular_bytes(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                return regular_bytes(&entry.path());
            }
            assert!(kind.is_file(), "{} is special", entry.path().display());
            entry.metadata().unwrap().len()
        })
        .sum()
}
