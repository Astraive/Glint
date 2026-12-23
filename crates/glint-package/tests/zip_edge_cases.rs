//! ZIP and path features beyond the SPK-007 spike (PKG-008): data
//! descriptors, ZIP64, comments, trailing data, planted end records, hardlink
//! encodings and Unicode names. Each is either accepted within the normal
//! limits or refused with its documented code, on every OS.
//!
//! The decisions are listed in `docs/security/package-fixtures.md`. Run with
//! `cargo test -p glint-package --test zip_edge_cases`.

mod support;

use glint_package::{ErrorCode as C, PackageLimits, PathRejection as P, inspect_archive_in};
use sha2::{Digest, Sha256};
use support::*;

/// The archive must be refused with `code`, leaving the sandbox unchanged.
fn assert_refused(name: &str, bytes: &[u8], code: C) -> glint_package::PackageError {
    let sandbox = Sandbox::new(bytes);
    let before = sandbox.snapshot();
    let error = inspect_archive_in(
        &sandbox.archive,
        &PackageLimits::default(),
        &sandbox.staging_root,
    )
    .err()
    .unwrap_or_else(|| panic!("{name} was accepted"));
    assert_eq!(error.code(), code, "{name}: {error}");
    assert_eq!(sandbox.snapshot(), before, "{name} left files behind");
    error
}

/// The archive must be accepted with its own digest and unchanged baseline
/// content; `extra` names files beyond the baseline.
fn assert_accepted(name: &str, bytes: &[u8], extra: &[&str]) {
    let baseline = good_entries();
    let sandbox = Sandbox::new(bytes);
    let candidate = inspect_archive_in(
        &sandbox.archive,
        &PackageLimits::default(),
        &sandbox.staging_root,
    )
    .unwrap_or_else(|error| panic!("{name}: {error}"));
    assert_eq!(
        candidate.sha256,
        <[u8; 32]>::from(Sha256::digest(bytes)),
        "{name}"
    );
    let regular = baseline.iter().filter(|e| !e.name.ends_with(b"/"));
    assert_eq!(
        candidate.files.len(),
        regular.clone().count() + extra.len(),
        "{name}"
    );
    for entry in regular {
        let file = candidate
            .files
            .iter()
            .find(|f| f.path.as_bytes() == entry.name)
            .unwrap();
        assert_eq!(
            file.sha256,
            <[u8; 32]>::from(Sha256::digest(&entry.data)),
            "{name}: {}",
            file.path
        );
    }
    for path in extra {
        assert!(candidate.extracted_root.join(path).is_file(), "{name}");
    }
}

fn note() -> RawEntry {
    RawEntry::stored("assets/note.txt", "note")
}

#[test]
fn data_descriptors_are_refused() {
    // As written by a streaming tool, and with only the flag or only the
    // record present.
    let flag_only = note().flags(FLAG_UTF8 | FLAG_DATA_DESCRIPTOR);
    let deflated = RawEntry::deflated("assets/note.txt", "note note note").streamed();
    for (name, entry) in [
        ("stored and streamed", note().streamed()),
        ("deflated and streamed", deflated),
        ("flag without a record", flag_only),
    ] {
        assert_refused(name, &good_plus(vec![entry]), C::UnsupportedArchiveFeature);
    }
    // Zeroed local sizes that no flag announces are a header mismatch.
    let unannounced = note().streamed().flags(FLAG_UTF8);
    assert_refused(
        "record without a flag",
        &good_plus(vec![unannounced]),
        C::Malformed,
    );
}

/// A complete ZIP64 end-of-central-directory record and locator before an end
/// record whose fields are all markers.
fn with_zip64_end_records() -> Vec<u8> {
    let bytes = build_zip(&good_entries());
    let end = eocd_offset(&bytes);
    let field = |at: usize, len: usize| {
        let mut wide = [0u8; 8];
        wide[..len].copy_from_slice(&bytes[end + at..end + at + len]);
        wide
    };
    let (entries, size, offset) = (field(10, 2), field(12, 4), field(16, 4));
    let mut out = bytes[..end].to_vec();
    out.extend_from_slice(b"PK\x06\x06");
    out.extend_from_slice(&44u64.to_le_bytes());
    out.extend_from_slice(&[45, 0, 45, 0]); // versions
    out.extend_from_slice(&[0; 8]); // disk numbers
    for value in [entries, entries, size, offset] {
        out.extend_from_slice(&value);
    }
    out.extend_from_slice(b"PK\x06\x07");
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(end as u64).to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&[0xFF; 12]);
    out.extend_from_slice(&[0; 2]);
    out
}

#[test]
fn zip64_is_refused_in_end_records_and_entries() {
    let entry = |local, central| good_plus(vec![note().zip64(local, central)]);
    // A field no size marker asks for.
    let unused = good_plus(vec![note().extra_field(0x0001, &[0; 16])]);
    for (name, bytes) in [
        ("end records", with_zip64_end_records()),
        ("both headers", entry(true, true)),
        ("central header only", entry(false, true)),
        ("local header only", entry(true, false)),
        ("unused field", unused),
    ] {
        assert_refused(name, &bytes, C::UnsupportedArchiveFeature);
    }
}

/// `bytes` with `comment` as its archive comment.
fn with_comment(mut bytes: Vec<u8>, comment: &[u8]) -> Vec<u8> {
    let len = u16::try_from(comment.len()).unwrap();
    let at = bytes.len() - 2;
    bytes[at..].copy_from_slice(&len.to_le_bytes());
    bytes.extend_from_slice(comment);
    bytes
}

#[test]
fn archive_comments_and_planted_end_records_are_refused() {
    let good = build_zip(&good_entries());
    assert_refused(
        "plain comment",
        &with_comment(good.clone(), b"made by a tool"),
        C::UnsupportedArchiveFeature,
    );
    // The last end record in the file is a copy of the real one: the central
    // directory does not end where it stands.
    let copy = good[eocd_offset(&good)..].to_vec();
    assert_refused(
        "copied end record",
        &with_comment(good.clone(), &copy),
        C::Malformed,
    );
    // The comment is a second, self-consistent archive. A reader that takes
    // the last end record sees it, one that takes the first sees the other.
    let mut hidden = good_entries();
    hidden.push(note());
    let planted = build_zip_at(good.len(), &hidden);
    assert_refused(
        "whole archive in the comment",
        &with_comment(good.clone(), &planted),
        C::Malformed,
    );
    // An end record that claims a comment longer than what follows it.
    let mut lying = good;
    let at = lying.len() - 2;
    lying[at..].copy_from_slice(&9u16.to_le_bytes());
    assert_refused("comment length past the end", &lying, C::Malformed);
}

#[test]
fn trailing_data_is_refused() {
    let good = build_zip(&good_entries());
    for (name, tail) in [
        ("one byte", vec![0u8]),
        ("zero padding", vec![0u8; 512]),
        ("text", b"trailing".to_vec()),
        ("more than a maximal comment", vec![b'x'; 70_000]),
    ] {
        assert_refused(name, &[good.clone(), tail].concat(), C::Malformed);
    }
}

#[test]
fn hardlink_encodings_are_refused() {
    // PKWARE Unix (0x000d): times, UID, GID, then the link target.
    let mut pkware = vec![0u8; 12];
    pkware.extend_from_slice(b"glint.json");
    // ASi Unix (0x756e): CRC, mode, target length, UID, GID, then the target.
    let mut asi = vec![0u8; 4];
    asi.extend_from_slice(&0o100_644u16.to_le_bytes());
    asi.extend_from_slice(&10u32.to_le_bytes());
    asi.extend_from_slice(&[0; 4]);
    asi.extend_from_slice(b"glint.json");
    let link = || RawEntry::stored("assets/link.txt", "");
    for (name, entry) in [
        ("PKWARE Unix", link().extra_field(0x000d, &pkware)),
        ("ASi Unix", link().extra_field(0x756e, &asi)),
        // The central directory looks clean; a streaming extractor links.
        (
            "PKWARE Unix, local only",
            link().local_extra_field(0x000d, &pkware),
        ),
        (
            "ASi Unix, local only",
            link().local_extra_field(0x756e, &asi),
        ),
    ] {
        assert_refused(name, &good_plus(vec![entry]), C::ForbiddenExtraField);
    }
    // Two names for one stored copy of the data.
    let shared = RawEntry::stored("assets/link.txt", "").reuse_local_of(0);
    assert_refused(
        "shared local header",
        &good_plus(vec![shared]),
        C::OverlappingEntries,
    );
}

#[test]
fn inert_extra_fields_do_not_change_the_result() {
    // Extended timestamp (modification time) and Info-ZIP UID/GID, in both
    // headers or only the local one, as Info-ZIP writes them.
    let time = [1, 0, 0, 0, 0];
    let owner = [1, 4, 0, 0, 0, 0, 4, 0, 0, 0, 0];
    let extra = ["assets/note.txt"];
    let both = note()
        .extra_field(0x5455, &time)
        .extra_field(0x7875, &owner);
    let local = note()
        .local_extra_field(0x5455, &time)
        .local_extra_field(0x7875, &owner);
    assert_accepted("both headers", &good_plus(vec![both]), &extra);
    assert_accepted("local header only", &good_plus(vec![local]), &extra);
    assert_accepted("no extra field", &good_plus(vec![note()]), &extra);
}

/// Free text next to an entry says nothing about the package and would travel
/// with every export of it, so it is refused like an archive comment.
#[test]
fn entry_comments_are_refused() {
    let mut bytes = good_plus(vec![note()]);
    let comment = b"packed in /home/someone/themes";
    let eocd = eocd_offset(&bytes);
    let last = bytes.windows(4).rposition(|w| w == b"PK\x01\x02").unwrap();
    let len = u16::try_from(comment.len()).unwrap();
    bytes[last + 32..last + 34].copy_from_slice(&len.to_le_bytes());
    let size = u32::from_le_bytes(bytes[eocd + 12..eocd + 16].try_into().unwrap());
    let size = (size + u32::from(len)).to_le_bytes();
    bytes[eocd + 12..eocd + 16].copy_from_slice(&size);
    bytes.splice(eocd..eocd, comment.iter().copied());
    assert_refused("entry comment", &bytes, C::UnsupportedArchiveFeature);
}

/// Package paths are ASCII, so no two spellings of a Unicode name can ever
/// meet: neither alone nor next to the name it would collide with.
#[test]
fn unicode_names_are_refused_before_any_collision_check() {
    for (name, first, second) in [
        ("NFC and NFD", "caf\u{e9}.png", "cafe\u{301}.png"),
        (
            "simple case folding",
            "\u{c9}t\u{e9}.png",
            "\u{e9}t\u{e9}.png",
        ),
        ("full case folding", "stra\u{df}e.png", "strasse.png"),
        ("Turkish dotted I", "\u{130}con.png", "icon.png"),
        ("Kelvin sign", "\u{212a}ey.png", "key.png"),
        ("fullwidth letters", "\u{ff49}con.png", "icon.png"),
        ("ligature", "\u{fb01}le.png", "file.png"),
        ("ignorable character", "ico\u{200d}n.png", "icon.png"),
        (
            "Hangul syllable and jamo",
            "\u{ac00}.png",
            "\u{1100}\u{1161}.png",
        ),
    ] {
        let entry = |file: &str| RawEntry::stored(format!("assets/{file}"), file);
        for (what, entries) in [
            ("alone", vec![entry(first)]),
            ("with its twin", vec![entry(second), entry(first)]),
        ] {
            let error = assert_refused(
                &format!("{name}, {what}"),
                &good_plus(entries),
                C::UnsafePath,
            );
            assert_eq!(error.path_rejection(), Some(P::NonAscii), "{name}, {what}");
        }
    }
}
