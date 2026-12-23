//! Reading profile packages (PRF-006): what the exporter never writes is
//! refused. The exporter's own tests are in `glint-installer`.
//!
//! Run with `cargo test -p glint-package --test profile_archive`.

mod support;

use glint_package::{ErrorCode as C, PackageError, PackageLimits, read_profile_archive};
use sha2::{Digest, Sha256};
use support::*;

const MANIFEST: &str = r#"{ "schemaVersion": 1, "kind": "profile", "id": "work", "name": "Work" }"#;
const PROFILE: &str = r#"{ "schemaVersion": 1, "id": "work", "name": "Work",
  "baseTheme": { "id": "dev.example.fixture", "version": "1.0.0" } }"#;

fn hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A valid package that embeds `theme`.
fn entries(theme: &[u8]) -> Vec<RawEntry> {
    let digest = hex(theme);
    let lock = format!(
        r#"{{ "schemaVersion": 1, "profile": "work", "packages": [ {{ "kind": "theme",
           "id": "dev.example.fixture", "version": "1.0.0", "origin": "local",
           "digest": "sha256:{digest}" }} ] }}"#
    );
    vec![
        RawEntry::deflated("glint.json", MANIFEST),
        RawEntry::deflated("profile.json", PROFILE),
        RawEntry::deflated("profile.lock", lock),
        RawEntry::stored(format!("themes/{digest}.glint"), theme),
    ]
}

fn read(entries: &[RawEntry]) -> Result<usize, PackageError> {
    let sandbox = Sandbox::new(&build_zip(entries));
    let before = sandbox.snapshot();
    let read = read_profile_archive(&sandbox.archive, &PackageLimits::default());
    assert_eq!(sandbox.snapshot(), before, "reading writes nothing");
    read.map(|archive| archive.embedded.len())
}

#[test]
fn only_a_profile_with_its_lock_and_its_own_themes_is_accepted() {
    let theme = build_zip(&good_entries());
    assert_eq!(read(&entries(&theme)).unwrap(), 1);
    assert_eq!(read(&entries(&theme)[..3]).unwrap(), 0, "only named");

    let with = |index: usize, from: &str, to: &str| {
        let mut entries = entries(&theme);
        let text = String::from_utf8(entries[index].data.clone()).unwrap();
        assert!(text.contains(from));
        entries[index].data = text.replace(from, to).into_bytes();
        entries
    };
    let without = |index: usize| {
        let mut entries = entries(&theme);
        entries.remove(index);
        entries
    };
    let mut extra = entries(&theme);
    extra.push(RawEntry::stored("notes.txt", "/home/somebody"));
    let mut changed = entries(&theme);
    changed[3].data = b"another theme".to_vec();
    for (what, entries, code) in [
        ("no manifest", without(0), C::InvalidProfile),
        ("no profile", without(1), C::InvalidProfile),
        ("no lock", without(2), C::InvalidProfile),
        (
            "a theme",
            with(0, "\"profile\"", "\"theme\""),
            C::InvalidProfile,
        ),
        (
            "an unknown field",
            with(0, "\"kind\"", "\"by\": \"me\", \"kind\""),
            C::InvalidProfile,
        ),
        (
            "another profile",
            with(0, "\"work\"", "\"home\""),
            C::InvalidProfile,
        ),
        (
            "a private file",
            with(
                1,
                "\"baseTheme\"",
                "\"wallpaper\": { \"path\": \"user-assets/me.png\" }, \"baseTheme\"",
            ),
            C::InvalidProfile,
        ),
        (
            "a value no surface can have",
            with(
                1,
                "\"baseTheme\"",
                "\"layout\": { \"panel\": { \"note\": \"/home/me\" } }, \"baseTheme\"",
            ),
            C::InvalidProfile,
        ),
        (
            "an unlocked theme",
            with(1, "1.0.0", "2.0.0"),
            C::InvalidProfile,
        ),
        ("another file", extra, C::InvalidProfile),
        ("another theme", changed, C::HashMismatch),
    ] {
        let error = read(&entries).expect_err(what);
        assert_eq!(error.code(), code, "{what}: {error}");
    }
}
