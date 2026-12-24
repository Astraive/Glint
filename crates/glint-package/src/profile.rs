//! Profile packages (PRF-006): a profile to hand to somebody else.
//!
//! *Proposed* v1 format, documented in `docs/architecture/profile-format.md`.
//! It is a `.glint` archive with exactly these files:
//!
//! | File | Content |
//! |---|---|
//! | `glint.json` | `kind: "profile"`, the profile's ID and name |
//! | `profile.json` | the profile, with nothing but what [`portable_profile`] keeps |
//! | `profile.lock` | the exact release of every theme it uses |
//! | `themes/<sha256>.glint` | an embedded theme: the archive that release is, byte for byte |
//!
//! Themes the package does not embed are only named by the lock. Nothing here
//! decides whether a theme may be embedded; the installer does.
//! [`inspect_archive_in`](crate::inspect_archive_in) installs themes and
//! refuses a profile package as `GLINT_MANIFEST_WRONG_KIND`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use glint_schema::{
    Profile, ProfileLock, ProfilePackage, Sha256Digest, TokenValue, parse_profile,
    parse_profile_lock, parse_profile_package, validate_token_value, verify_profile_lock,
};
use glint_surfaces::is_placement_value;
use serde_json::{Map, Value};

use crate::error::PackageError;
use crate::limits::PackageLimits;
use crate::path::MANIFEST_NAME;
use crate::reader::{Entries, read_entries};
use crate::writer::{PackageDigest, Source, write_package};

const PROFILE_NAME: &str = "profile.json";
const LOCK_NAME: &str = "profile.lock";

/// The content of a profile package.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ProfileArchive {
    /// The profile.
    pub profile: Profile,
    /// The releases it uses.
    pub lock: ProfileLock,
    /// The digests of those that are embedded.
    pub embedded: BTreeSet<Sha256Digest>,
}

fn theme_entry(digest: &Sha256Digest) -> String {
    let digest = digest.as_str();
    format!(
        "themes/{}.glint",
        digest.strip_prefix("sha256:").unwrap_or(digest)
    )
}

/// `profile` as it may be given to somebody else, and the JSON Pointers of the
/// values left out of it: everything local-only
/// ([`Profile::local_only_refs`]), and every layout, monitor, workspace and token value
/// that Glint does not know. Glint ignores the latter in the user's own file,
/// so nobody misses them, and they could say anything, a path included.
pub fn portable_profile(profile: &Profile) -> (Profile, Vec<String>) {
    let mut removed: Vec<String> = profile
        .local_only_refs()
        .into_iter()
        .map(|local| local.pointer)
        .collect();
    let mut portable = profile.without_local_only();
    let mut keep_known = |object: &mut Map<String, Value>, at: String, on_monitor: bool| {
        object.retain(|key, value| {
            let known = is_placement_value(key, value)
                || (on_monitor && key == "visible" && value.is_boolean());
            if !known {
                let key = key.replace('~', "~0").replace('/', "~1");
                removed.push(format!("{at}/{key}"));
            }
            known
        });
    };
    for (surface, placement) in &mut portable.layout {
        keep_known(placement, format!("/layout/{surface}"), false);
    }
    for (monitor, surfaces) in &mut portable.monitors {
        for (surface, placement) in surfaces {
            keep_known(placement, format!("/monitors/{monitor}/{surface}"), true);
        }
    }
    for (workspace, surfaces) in &mut portable.workspaces {
        for (surface, placement) in surfaces {
            keep_known(
                placement,
                format!("/workspaces/{workspace}/{surface}"),
                true,
            );
        }
    }
    portable.token_overrides.retain(|name, value| {
        let json = match value {
            TokenValue::String(text) => Value::String(text.clone()),
            TokenValue::Number(number) => Value::Number(number.clone()),
            _ => Value::Null,
        };
        let known = validate_token_value(name, &json, "").is_ok();
        if !known {
            removed.push(format!("/tokenOverrides/{name}"));
        }
        known
    });
    (portable, removed)
}

/// Write `profile` and its `lock` to the profile package `dest`, with the
/// archives `embed` of releases in the lock. The result is read back before it
/// is moved into place.
///
/// # Errors
///
/// Those of [`read_profile_archive`]: a profile that is not a
/// [`portable_profile`], a lock that does not fit, an archive that is not the release it is
/// said to be. Size limits and I/O errors. On an error `dest` is untouched.
pub fn pack_profile(
    profile: &Profile,
    lock: &ProfileLock,
    embed: &[(Sha256Digest, PathBuf)],
    dest: &Path,
    limits: &PackageLimits,
) -> Result<PackageDigest, PackageError> {
    let manifest = ProfilePackage::of(profile).to_json_string();
    let mut files = vec![
        (MANIFEST_NAME.to_owned(), Source::Text(manifest)),
        (
            PROFILE_NAME.to_owned(),
            Source::Text(profile.to_json_string()),
        ),
        (LOCK_NAME.to_owned(), Source::Text(lock.to_json_string())),
    ];
    for (digest, archive) in embed {
        files.push((theme_entry(digest), Source::File(archive.clone())));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let (sha256, size) = write_package(&files, dest, limits, |temp| {
        read_profile_archive(temp, limits).map(|_| ())
    })?;
    Ok(PackageDigest {
        sha256,
        size,
        entries: files.len(),
        excluded: Vec::new(),
    })
}

/// Read a profile package. Extracts and writes nothing.
///
/// # Errors
///
/// [`PackageError::InvalidProfile`] when it is not a profile package, or has a
/// value [`portable_profile`] leaves out, another file or a theme that is not the one it is named
/// after; the archive errors of the theme reader.
pub fn read_profile_archive(
    path: &Path,
    limits: &PackageLimits,
) -> Result<ProfileArchive, PackageError> {
    let invalid = |detail: String| PackageError::InvalidProfile(detail);
    let Entries { files, mut texts } =
        read_entries(path, limits, &[MANIFEST_NAME, PROFILE_NAME, LOCK_NAME])?;
    let mut text = |name: &str| {
        let bytes = texts
            .remove(name)
            .ok_or_else(|| invalid(format!("no {name}")))?;
        String::from_utf8(bytes).map_err(|_| invalid(format!("{name} is not valid UTF-8")))
    };
    let named = |name: &'static str| {
        move |error: glint_schema::ProfileError| {
            PackageError::InvalidProfile(format!("{name}: {error}"))
        }
    };
    let manifest = parse_profile_package(&text(MANIFEST_NAME)?).map_err(named(MANIFEST_NAME))?;
    let profile = parse_profile(&text(PROFILE_NAME)?).map_err(named(PROFILE_NAME))?;
    let lock = parse_profile_lock(&text(LOCK_NAME)?).map_err(named(LOCK_NAME))?;

    if manifest != ProfilePackage::of(&profile) {
        return Err(invalid(format!(
            "{MANIFEST_NAME} and {PROFILE_NAME} describe different profiles"
        )));
    }
    if let Some(pointer) = portable_profile(&profile).1.first() {
        return Err(invalid(format!(
            "{PROFILE_NAME} has a value that no exported profile may have at {pointer}"
        )));
    }
    if let Some(problem) = verify_profile_lock(&profile, &lock).first() {
        return Err(invalid(format!("{LOCK_NAME}: {}", problem.message)));
    }
    let mut embedded = BTreeSet::new();
    for file in &files {
        if [MANIFEST_NAME, PROFILE_NAME, LOCK_NAME].contains(&file.path.as_str()) {
            continue;
        }
        let Some(release) = lock
            .packages
            .iter()
            .find(|release| theme_entry(&release.digest) == file.path)
        else {
            return Err(invalid(format!("unexpected file {:?}", file.path)));
        };
        if theme_entry(&Sha256Digest::from_bytes(file.sha256)) != file.path {
            return Err(PackageError::HashMismatch {
                name: file.path.clone(),
            });
        }
        embedded.insert(release.digest.clone());
    }
    Ok(ProfileArchive {
        profile,
        lock,
        embedded,
    })
}
