//! The manifest's tokens file (PKG-009): the reader and the packer run the
//! token validator, so a package with a bad tokens file is refused with
//! `GLINT_PACKAGE_INVALID_TOKENS`, the `GLINT_TOKENS_*` problems and their
//! JSON Pointers.
//!
//! The documents are the corpus shared with the TypeScript validator
//! (`tests/package-fixtures/tokens/`). Run with
//! `cargo test -p glint-package --test tokens`.

mod support;

use std::fs;

use glint_package::{
    ErrorCode as C, PackageCandidate, PackageError, PackageLimits, inspect_archive_in,
    pack_directory,
};
use glint_schema::{MAX_TOKENS_BYTES, TokenErrorCode as T};
use serde_json::{Value, json};
use support::*;

fn inspect(sandbox: &Sandbox) -> Result<PackageCandidate, PackageError> {
    inspect_archive_in(
        &sandbox.archive,
        &PackageLimits::default(),
        &sandbox.staging_root,
    )
}

fn with_tokens(tokens: impl AsRef<[u8]>) -> Vec<u8> {
    let mut entries = good_entries();
    entries.retain(|entry| entry.name != b"theme/tokens.json");
    entries.push(RawEntry::deflated("theme/tokens.json", tokens));
    build_zip(&entries)
}

/// The archive must be refused for its tokens file, leaving nothing behind.
fn refused(bytes: &[u8]) -> PackageError {
    let sandbox = Sandbox::new(bytes);
    let before = sandbox.snapshot();
    let error = inspect(&sandbox).expect_err("the tokens file must be refused");
    assert_eq!(error.code(), C::InvalidTokens, "{error}");
    assert_eq!(sandbox.snapshot(), before, "{error}");
    error
}

fn problems(error: &PackageError) -> Value {
    error
        .token_errors()
        .iter()
        .map(|p| json!({ "code": p.code().as_str(), "pointer": p.pointer() }))
        .collect()
}

#[test]
fn valid_tokens_are_accepted() {
    for case in tokens_cases("valid") {
        let sandbox = Sandbox::new(&with_tokens(tokens_case_text(&case)));
        let candidate =
            inspect(&sandbox).unwrap_or_else(|error| panic!("{}: {error}", case["name"]));
        assert_eq!(
            candidate.manifest.tokens.as_deref(),
            Some("theme/tokens.json")
        );
    }
}

#[test]
fn invalid_tokens_are_refused_by_the_reader_and_the_packer() {
    for case in tokens_cases("invalid") {
        let text = tokens_case_text(&case);
        let error = refused(&with_tokens(&text));
        assert_eq!(problems(&error), case["problems"], "{}", case["name"]);

        let dir = tempfile::tempdir().unwrap();
        let theme = dir.path().join("theme");
        for entry in good_entries() {
            let name = String::from_utf8(entry.name).unwrap();
            if name.ends_with('/') {
                continue;
            }
            let path = theme.join(&name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            if name == "theme/tokens.json" {
                fs::write(path, &text).unwrap();
            } else {
                fs::write(path, entry.data).unwrap();
            }
        }
        let out = dir.path().join("out.glint");
        let packed = pack_directory(&theme, &out).expect_err("the packer must refuse it too");
        assert_eq!(packed.to_string(), error.to_string(), "{}", case["name"]);
        assert!(!out.exists());
    }
}

#[test]
fn the_size_limit_is_checked_before_reading() {
    let padded = |size: usize| {
        let mut bytes = GOOD_TOKENS.as_bytes().to_vec();
        bytes.resize(size, b' ');
        bytes
    };
    inspect(&Sandbox::new(&with_tokens(padded(MAX_TOKENS_BYTES)))).expect("at the limit");
    let error = refused(&with_tokens(padded(MAX_TOKENS_BYTES + 1)));
    assert_eq!(error.token_errors()[0].code(), T::TooLarge);

    // The declared size decides. Reading the content would report a mismatch.
    let mut entries = good_entries();
    entries[2] = RawEntry::deflated("theme/tokens.json", GOOD_TOKENS).declared(900_000);
    let error = refused(&build_zip(&entries));
    assert_eq!(error.token_errors()[0].code(), T::TooLarge);
}

#[test]
fn tokens_that_are_not_text_are_refused() {
    let error = refused(&with_tokens(b"\xff\xfe{\0}\0"));
    assert_eq!(error.token_errors()[0].code(), T::InvalidJson);
}

/// Only the file the manifest names is a tokens file.
#[test]
fn a_theme_without_a_tokens_reference_is_not_checked() {
    let manifest = GOOD_MANIFEST.replace("\"tokens\": \"theme/tokens.json\",", "");
    let mut entries = good_entries();
    entries[0] = RawEntry::deflated("glint.json", manifest);
    entries[2] = RawEntry::deflated("theme/tokens.json", "{}");
    let sandbox = Sandbox::new(&build_zip(&entries));
    assert_eq!(inspect(&sandbox).unwrap().manifest.tokens, None);
}
