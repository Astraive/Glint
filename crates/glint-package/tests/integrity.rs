//! The optional `package-integrity.json` (PKG-006): when a package lists its
//! files, the reader and the packer hold it to the list.
//!
//! Run with `cargo test -p glint-package --test integrity`.

mod support;

use std::fs;

use glint_package::{
    ErrorCode as C, INTEGRITY_NAME, IntegrityStatus, PackageCandidate, PackageError, PackageLimits,
    inspect_archive_in, pack_directory,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use support::*;

fn digest(data: &[u8]) -> String {
    let hex: String = Sha256::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("sha256:{hex}")
}

/// The honest list of the baseline package.
fn list() -> Value {
    let files: serde_json::Map<String, Value> = good_entries()
        .into_iter()
        .filter(|entry| !entry.name.ends_with(b"/"))
        .map(|entry| {
            (
                String::from_utf8(entry.name).unwrap(),
                json!(digest(&entry.data)),
            )
        })
        .collect();
    json!({ "schemaVersion": 1, "fileCount": files.len(), "files": files })
}

fn package(entries: Vec<RawEntry>, list: &Value) -> Vec<u8> {
    let mut entries = entries;
    entries.push(RawEntry::deflated(INTEGRITY_NAME, list.to_string()));
    build_zip(&entries)
}

fn inspect(sandbox: &Sandbox) -> Result<PackageCandidate, PackageError> {
    inspect_archive_in(
        &sandbox.archive,
        &PackageLimits::default(),
        &sandbox.staging_root,
    )
}

/// The reader must refuse the archive and leave nothing behind.
fn refused(bytes: &[u8], code: C) -> String {
    let sandbox = Sandbox::new(bytes);
    let before = sandbox.snapshot();
    let error = inspect(&sandbox).expect_err("the package must be refused");
    assert_eq!(error.code(), code, "{error}");
    assert_eq!(sandbox.snapshot(), before, "{error}");
    error.to_string()
}

#[test]
fn a_package_without_a_list_is_accepted_and_says_so() {
    let sandbox = Sandbox::new(&build_zip(&good_entries()));
    let candidate = inspect(&sandbox).unwrap();
    assert_eq!(candidate.integrity, IntegrityStatus::Absent);
    assert_eq!(candidate.integrity.as_str(), "absent");
}

#[test]
fn a_package_that_matches_its_list_is_verified() {
    let sandbox = Sandbox::new(&package(good_entries(), &list()));
    let candidate = inspect(&sandbox).unwrap();
    assert_eq!(candidate.integrity, IntegrityStatus::Verified);
    assert_eq!(candidate.integrity.as_str(), "verified");
}

#[test]
fn a_changed_file_is_a_hash_mismatch() {
    for (index, entry) in good_entries().iter().enumerate() {
        if entry.name.ends_with(b"/") {
            continue;
        }
        // One more space or line end changes nothing else about these files.
        let mut entries = good_entries();
        entries[index].data.push(b'\n');
        let name = String::from_utf8(entry.name.clone()).unwrap();
        let message = refused(&package(entries, &list()), C::HashMismatch);
        assert!(message.contains(&format!("{name:?}")), "{message}");
    }
}

#[test]
fn a_list_of_other_files_is_refused() {
    let with = |change: &dyn Fn(&mut Value)| {
        let mut list = list();
        change(&mut list);
        list
    };
    let count = with(&|list| list["fileCount"] = json!(4));
    let message = refused(&package(good_entries(), &count), C::FileSetMismatch);
    assert!(message.contains("expects 4 files"), "{message}");

    // A file nobody listed, with a count that hides it and one that does not.
    let mut more = good_entries();
    more.push(RawEntry::deflated("dist/panel/more.js", "export {};"));
    refused(&package(more.clone(), &list()), C::FileSetMismatch);
    let hidden = with(&|list| list["fileCount"] = json!(6));
    let message = refused(&package(more, &hidden), C::FileSetMismatch);
    assert!(message.contains("dist/panel/more.js"), "{message}");

    // A listed file that is gone.
    let mut fewer = good_entries();
    fewer.retain(|entry| entry.name != b"dist/panel/dep.js");
    refused(&package(fewer.clone(), &list()), C::FileSetMismatch);
    let hidden = with(&|list| list["fileCount"] = json!(4));
    let message = refused(&package(fewer, &hidden), C::FileSetMismatch);
    assert!(message.contains("dist/panel/dep.js"), "{message}");

    // A list cannot vouch for itself.
    let own = with(&|list| {
        list["fileCount"] = json!(6);
        list["files"][INTEGRITY_NAME] = json!(digest(b""));
    });
    refused(&package(good_entries(), &own), C::FileSetMismatch);
}

#[test]
fn a_broken_list_is_refused_not_ignored() {
    for text in ["", "{}", "not json", r#"{"schemaVersion":2}"#] {
        let mut entries = good_entries();
        entries.push(RawEntry::deflated(INTEGRITY_NAME, text));
        refused(&build_zip(&entries), C::InvalidIntegrity);
    }
}

#[test]
fn only_the_list_at_the_root_counts() {
    let mut entries = good_entries();
    entries.push(RawEntry::deflated(format!("theme/{INTEGRITY_NAME}"), "{}"));
    let sandbox = Sandbox::new(&build_zip(&entries));
    assert_eq!(
        inspect(&sandbox).unwrap().integrity,
        IntegrityStatus::Absent
    );
}

#[test]
fn the_packer_keeps_a_true_list_and_refuses_a_stale_one() {
    let dir = tempfile::tempdir().unwrap();
    let theme = dir.path().join("theme");
    for entry in good_entries() {
        let name = String::from_utf8(entry.name).unwrap();
        if name.ends_with('/') {
            continue;
        }
        let path = theme.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, entry.data).unwrap();
    }
    fs::write(theme.join(INTEGRITY_NAME), list().to_string()).unwrap();
    let out = dir.path().join("fixture.glint");
    pack_directory(&theme, &out).unwrap();
    let sandbox = Sandbox::new(&fs::read(&out).unwrap());
    assert_eq!(
        inspect(&sandbox).unwrap().integrity,
        IntegrityStatus::Verified
    );

    fs::remove_file(&out).unwrap();
    fs::write(theme.join("dist/panel/dep.js"), "export const x = 2;").unwrap();
    let error = pack_directory(&theme, &out).unwrap_err();
    assert_eq!(error.code(), C::HashMismatch, "{error}");
    assert!(!out.exists());
}
