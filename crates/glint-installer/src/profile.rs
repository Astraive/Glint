//! Profile documents: `profile.json`, `profile.lock` and their committed
//! copies (PRF-002, COR-005, COR-011).
//!
//! Every activation writes both documents of the profile it activates. The
//! lock is generated with [`glint_profiles::generate_lock`] from the
//! installed releases, and its pins become the profile's install locks, so a
//! pinned release cannot be removed.
//!
//! # Where the documents live
//!
//! The state database holds the committed text of both documents, stored in
//! the same transaction as the activation: that is the **last known-good
//! profile**. The files `<config>/profiles/<id>/profile.json` and
//! `profile.lock` are written from it right after the commit. What a crash or
//! a file that cannot be replaced leaves is finished by the next
//! [`Installer::open`]; the activation stands either way.
//!
//! `profile.json` is the user's: a valid edit is honoured by
//! [`Installer::profile_state`] (themes the lock does not pin are then
//! reported, never loaded). `profile.lock` is Glint's: only the committed
//! lock is ever used, so editing the file cannot make another release load.
//! Replacing a `profile.json` that Glint did not write keeps the old file
//! beside the new one as `profile.json.kept-<n>`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use glint_package::{PackageLimits, archive_files, is_reserved_device_name};
use glint_profiles::{LockCode, generate_lock};
use glint_schema::{
    MAX_PROFILE_BYTES, PackageKey, PackageKind, PackageRelease, Profile, ProfileLock, Sha256Digest,
    ThemeRef, parse_profile, parse_profile_lock,
};
use glint_storage::rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use glint_storage::{ActiveTheme, PreviousTheme, activate_in, unix_now};

use crate::bundled::{DEFAULT_THEME_ID, SAFE_MODE_PROFILE};
use crate::error::InstallError;
use crate::fault::FaultPoint;
use crate::fsutil;
use crate::install::{InstalledPackage, Installer, unique_name};
use crate::provenance::installed_release;
use crate::rollback::ApplyPlan;

/// File name of the profile document inside a profile directory.
pub const PROFILE_FILE: &str = "profile.json";
/// File name of the profile lock beside it.
pub const PROFILE_LOCK_FILE: &str = "profile.lock";
/// Where the user's `profile.json` is kept when a new one replaces it; a
/// number that is not taken yet is appended.
const KEPT_FILE: &str = "profile.json.kept";

/// Stable codes for profile files that were not used as they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ProfileNoticeCode {
    /// `profile.json` is missing; the last known-good profile is used.
    FileMissing,
    /// `profile.json` cannot be read or is invalid; the last known-good
    /// profile is used.
    FileRejected,
    /// `profile.lock` is missing or was changed outside Glint; the
    /// committed lock is used.
    LockFileIgnored,
    /// The files of the last activation could not be written yet; the
    /// committed copy is used.
    FilesNotWritten,
    /// `profile.json` was changed after an activation whose files are not
    /// written yet; the activation is used.
    FileIgnored,
}

impl ProfileNoticeCode {
    /// The stable string form.
    pub const fn as_str(self) -> &'static str {
        match self {
            ProfileNoticeCode::FileMissing => "GLINT_PROFILE_FILE_MISSING",
            ProfileNoticeCode::FileRejected => "GLINT_PROFILE_FILE_REJECTED",
            ProfileNoticeCode::LockFileIgnored => "GLINT_PROFILE_LOCK_FILE_IGNORED",
            ProfileNoticeCode::FilesNotWritten => "GLINT_PROFILE_FILES_NOT_WRITTEN",
            ProfileNoticeCode::FileIgnored => "GLINT_PROFILE_FILE_IGNORED",
        }
    }
}

impl fmt::Display for ProfileNoticeCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A profile file that was not used as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ProfileNotice {
    /// Stable code.
    pub code: ProfileNoticeCode,
    /// Human-readable detail (not stable).
    pub message: String,
}

impl fmt::Display for ProfileNotice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

/// A profile as it is to be resolved.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ProfileState {
    /// The user's `profile.json`, or the last known-good profile.
    pub profile: Profile,
    /// The committed lock.
    pub lock: ProfileLock,
    /// Files that were not used as they are.
    pub notices: Vec<ProfileNotice>,
}

/// A profile as it is stored, for lists and editors (PRF-004).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct StoredProfile {
    /// What it says now: the user's `profile.json`, or the last known-good
    /// profile.
    pub profile: Profile,
    /// The exact releases it is locked to.
    pub locked: Vec<PackageRelease>,
    /// It is the active one.
    pub active: bool,
    /// Counts its changes.
    pub revision: u64,
}

/// A capability the user granted to one release in one profile (CAP-004).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Grant {
    /// The profile it counts in.
    pub profile_id: String,
    /// The theme's ID.
    pub id: String,
    /// Its version.
    pub version: String,
    /// The release's store digest.
    pub digest: String,
    /// The registered capability ID.
    pub capability: String,
}

/// A profile and its lock, ready to commit.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Documents {
    profile: Profile,
    lock: ProfileLock,
    /// Store digest of the base theme (of the bundled default theme for a
    /// profile without one).
    pub(crate) base_digest: String,
}

impl Documents {
    pub(crate) fn profile_id(&self) -> &str {
        &self.profile.id
    }
}

struct Committed {
    profile_json: String,
    lock_json: String,
    files_written: bool,
    written_json: Option<String>,
}

impl InstalledPackage {
    /// The release identity a profile lock pins. `None` only when the index
    /// row does not parse, which a damaged database could cause.
    pub fn release(&self) -> Option<PackageRelease> {
        let kind = PackageKind::from_name(&self.kind)?;
        let key = PackageKey::new(kind, &self.id).ok()?;
        installed_release(self, &key)
    }
}

/// The store digest (bare lowercase hex) of a release digest.
pub fn store_digest(digest: &Sha256Digest) -> &str {
    let text = digest.as_str();
    text.strip_prefix("sha256:").unwrap_or(text)
}

/// Safe mode must work without a writable configuration directory, so for it
/// the files are best effort; the committed copy is what counts.
fn required(profile_id: &str, result: Result<(), InstallError>) -> Result<(), InstallError> {
    if profile_id == SAFE_MODE_PROFILE {
        Ok(())
    } else {
        result
    }
}

/// What the system said, without the path: these texts reach IPC clients.
fn cause(error: &InstallError) -> String {
    let mut cause: &dyn std::error::Error = error;
    while let Some(source) = cause.source() {
        cause = source;
    }
    cause.to_string()
}

fn invalid(detail: impl fmt::Display) -> InstallError {
    InstallError::ProfileInvalid(detail.to_string())
}

fn read_document(path: &Path) -> io::Result<String> {
    let cap = u64::try_from(MAX_PROFILE_BYTES).unwrap_or(u64::MAX);
    let mut text = String::new();
    File::open(path)?
        .take(cap.saturating_add(1))
        .read_to_string(&mut text)?;
    Ok(text)
}

/// Parse `text` as the profile `profile_id`.
fn parse_own_profile(text: &str, profile_id: &str) -> Result<Profile, String> {
    let profile = parse_profile(text).map_err(|error| error.to_string())?;
    if profile.id == profile_id {
        Ok(profile)
    } else {
        Err(format!("it describes profile {:?}", profile.id))
    }
}

impl Installer {
    /// Every installed release, as profile locks pin them.
    ///
    /// # Errors
    ///
    /// Storage errors.
    pub fn releases(&self) -> Result<Vec<PackageRelease>, InstallError> {
        Ok(self
            .installed()?
            .iter()
            .filter_map(InstalledPackage::release)
            .collect())
    }

    /// The profile and lock to resolve for `profile_id`; `None` when it was
    /// never activated. The safe-mode profile always comes from its
    /// committed copy, so nothing on disk can change safe mode.
    ///
    /// # Errors
    ///
    /// Storage errors, or
    /// [`ErrorCode::ProfileInvalid`](crate::ErrorCode::ProfileInvalid) when
    /// even the committed copy does not parse.
    pub fn profile_state(&self, profile_id: &str) -> Result<Option<ProfileState>, InstallError> {
        let Some(committed) = self.committed(profile_id)? else {
            return Ok(None);
        };
        let known_good = parse_own_profile(&committed.profile_json, profile_id).map_err(invalid)?;
        let lock = parse_profile_lock(&committed.lock_json).map_err(invalid)?;
        let mut state = ProfileState {
            profile: known_good,
            lock,
            notices: Vec::new(),
        };
        if profile_id == SAFE_MODE_PROFILE {
            return Ok(Some(state));
        }
        let dir = self.paths.profile_dir(profile_id);
        let on_disk = read_document(&dir.join(PROFILE_FILE));
        let mut notice = |code, message| state.notices.push(ProfileNotice { code, message });
        if !committed.files_written {
            notice(
                ProfileNoticeCode::FilesNotWritten,
                format!(
                    "{profile_id}/{PROFILE_FILE} and {PROFILE_LOCK_FILE} could not be written yet; the last activation applies, and Glint writes them when it starts again"
                ),
            );
            let ignored = match &on_disk {
                Ok(text) => {
                    committed.written_json.as_ref() != Some(text)
                        && parse_own_profile(text, profile_id).as_ref() != Ok(&state.profile)
                }
                Err(error) => error.kind() != io::ErrorKind::NotFound,
            };
            if ignored {
                notice(
                    ProfileNoticeCode::FileIgnored,
                    format!(
                        "{profile_id}/{PROFILE_FILE} is not used, because it is not the one the last activation wrote; Glint keeps it as {KEPT_FILE}-<n> when it writes the new one"
                    ),
                );
            }
            return Ok(Some(state));
        }
        match on_disk {
            Ok(text) if text == committed.profile_json => {}
            Ok(text) => match parse_own_profile(&text, profile_id) {
                Ok(edited) => state.profile = edited,
                Err(detail) => notice(
                    ProfileNoticeCode::FileRejected,
                    format!(
                        "{profile_id}/{PROFILE_FILE} is not used ({detail}); the last known-good profile applies"
                    ),
                ),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => notice(
                ProfileNoticeCode::FileMissing,
                format!(
                    "{profile_id}/{PROFILE_FILE} is missing; the last known-good profile applies"
                ),
            ),
            Err(error) => notice(
                ProfileNoticeCode::FileRejected,
                format!(
                    "{profile_id}/{PROFILE_FILE} cannot be read ({error}); the last known-good profile applies"
                ),
            ),
        }
        if !read_document(&dir.join(PROFILE_LOCK_FILE))
            .is_ok_and(|text| text == committed.lock_json)
        {
            notice(
                ProfileNoticeCode::LockFileIgnored,
                format!(
                    "{profile_id}/{PROFILE_LOCK_FILE} is missing or was changed outside Glint; the lock Glint committed applies"
                ),
            );
        }
        Ok(Some(state))
    }

    /// Every profile, ordered by ID, safe mode's included once it was used.
    ///
    /// # Errors
    ///
    /// Storage errors.
    pub fn profiles(&self) -> Result<Vec<StoredProfile>, InstallError> {
        let active = self.active_theme()?.map(|active| active.profile_id);
        let rows: Vec<(String, u64)> = {
            let conn = self.storage.connection();
            let mut stmt = conn
                .prepare("SELECT profile_id, revision FROM profiles ORDER BY profile_id")
                .map_err(InstallError::db("list profiles"))?;
            let rows = stmt
                .query_map([], |row| {
                    let revision: i64 = row.get(1)?;
                    Ok((row.get(0)?, u64::try_from(revision).unwrap_or(0)))
                })
                .map_err(InstallError::db("list profiles"))?;
            rows.collect::<Result<_, _>>()
                .map_err(InstallError::db("list profiles"))?
        };
        rows.into_iter()
            .map(|(id, revision)| {
                let committed = self.committed(&id)?;
                let known_good = committed
                    .as_ref()
                    .and_then(|committed| parse_own_profile(&committed.profile_json, &id).ok());
                Ok(StoredProfile {
                    profile: match known_good {
                        // Safe mode never reads its file.
                        Some(profile) if id == SAFE_MODE_PROFILE => profile,
                        _ => self.current_profile(&id)?,
                    },
                    locked: committed
                        .and_then(|committed| parse_profile_lock(&committed.lock_json).ok())
                        .map_or_else(Vec::new, |lock| lock.packages),
                    active: active.as_ref() == Some(&id),
                    revision,
                })
            })
            .collect()
    }

    /// The profile `profile_id` as a starting point for a change: the user's
    /// file, or the last known-good profile. A profile that only exists as a
    /// file (restored dotfiles) counts.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::ProfileNotFound`](crate::ErrorCode::ProfileNotFound),
    /// [`ErrorCode::ProfileInvalid`](crate::ErrorCode::ProfileInvalid) for an
    /// ID that cannot name a profile or is reserved, storage errors.
    pub fn editable_profile(&self, profile_id: &str) -> Result<Profile, InstallError> {
        self.new_profile(profile_id)?;
        if self.committed(profile_id)?.is_none() && self.profile_file(profile_id).is_none() {
            return Err(InstallError::ProfileNotFound(profile_id.to_owned()));
        }
        self.current_profile(profile_id)
    }

    /// An empty profile with an ID the user may choose.
    fn new_profile(&self, profile_id: &str) -> Result<Profile, InstallError> {
        let profile = Profile::new(profile_id, profile_id).map_err(invalid)?;
        if profile_id == SAFE_MODE_PROFILE {
            return Err(invalid(format!(
                "{SAFE_MODE_PROFILE} is reserved for safe mode"
            )));
        }
        Ok(profile)
    }

    /// Create the profile `profile_id` with the installed release `digest` as
    /// its base theme. It is locked to that release and does not become
    /// active. Returns what
    /// [`mirror_activation`](Self::mirror_activation) has to say.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::ProfileExists`](crate::ErrorCode::ProfileExists), also
    /// when there is only a `profile.json` for it: an existing profile is never
    /// replaced. As [`save_profile`](Self::save_profile)
    /// otherwise.
    pub fn create_profile(
        &mut self,
        profile_id: &str,
        digest: &str,
    ) -> Result<Vec<String>, InstallError> {
        let mut profile = self.new_profile(profile_id)?;
        let taken = self
            .profiles()?
            .iter()
            .any(|stored| stored.profile.id == profile_id)
            || (!is_reserved_device_name(profile_id)
                && fs::symlink_metadata(self.paths.profile_dir(profile_id).join(PROFILE_FILE))
                    .is_ok());
        if taken {
            return Err(InstallError::ProfileExists(profile_id.to_owned()));
        }
        let base = self.installed_base(digest)?;
        profile.base_theme = Some(ThemeRef::new(base.key, base.version));
        self.save_profile(profile, digest)
    }

    /// Store `profile` and lock it to the installed releases, without
    /// activating it. `digest` is its base release. A `profile.json` that
    /// Glint did not write is kept beside the new one. The active profile is
    /// changed with [`apply`](Self::apply) instead, which also presents it.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::ProfileInvalid`](crate::ErrorCode::ProfileInvalid),
    /// [`ErrorCode::NotInstalled`](crate::ErrorCode::NotInstalled) for a theme
    /// that is not installed, storage and I/O errors. Nothing changed then.
    pub fn save_profile(
        &mut self,
        profile: Profile,
        digest: &str,
    ) -> Result<Vec<String>, InstallError> {
        self.new_profile(&profile.id)?;
        let base = self.installed_base(digest)?;
        let documents = self.documents(profile, &base)?;
        self.stage_profile_files(&documents)?;
        let tx = self
            .storage
            .connection_mut()
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(InstallError::db("begin profile change"))?;
        store_profile(&tx, &documents)?;
        tx.commit()
            .map_err(InstallError::db("commit profile change"))?;
        self.fault(FaultPoint::ActivateBeforeFiles)?;
        Ok(self.mirror_activation(documents.profile_id()))
    }

    /// Check an installed release against its content address: the stored
    /// archive still hashes to `digest` and the extracted tree holds exactly
    /// the files of that archive. Writes nothing.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::NotInstalled`](crate::ErrorCode::NotInstalled),
    /// [`ErrorCode::StoreCorrupt`](crate::ErrorCode::StoreCorrupt) when the
    /// entry was changed or damaged, storage and I/O errors.
    pub fn verify(&self, digest: &str) -> Result<(), InstallError> {
        let package = self
            .package(digest)?
            .ok_or_else(|| InstallError::NotInstalled(digest.to_owned()))?;
        let corrupt = |reason| InstallError::StoreCorrupt {
            digest: digest.to_owned(),
            reason,
        };
        if !glint_storage::is_real_dir(&package.path) {
            return Err(corrupt("the extracted package tree is missing"));
        }
        match fsutil::sha256_file(&package.archive_path) {
            Ok(actual) if actual == digest => {}
            Ok(_) => return Err(corrupt("the stored archive no longer matches its digest")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(corrupt("the stored archive is missing"));
            }
            Err(error) => {
                return Err(InstallError::io(
                    "hash stored archive",
                    &package.archive_path,
                )(error));
            }
        }
        // The archive is the one the reader accepted at install, so failing
        // to read it now is an I/O problem.
        let files =
            archive_files(&package.archive_path, &PackageLimits::default()).map_err(|error| {
                InstallError::io("read stored archive", &package.archive_path)(io::Error::other(
                    error.to_string(),
                ))
            })?;
        let mut found = BTreeSet::new();
        if !list_files(&package.path, "", &mut found)
            .map_err(InstallError::io("list package tree", &package.path))?
        {
            return Err(corrupt("the extracted package tree contains a link"));
        }
        let expected: BTreeMap<&str, &[u8; 32]> = files
            .iter()
            .map(|file| (file.path.as_str(), &file.sha256))
            .collect();
        if !found
            .iter()
            .map(String::as_str)
            .eq(expected.keys().copied())
        {
            return Err(corrupt(
                "files were added to or removed from the package tree",
            ));
        }
        for (name, sha256) in expected {
            let path = name
                .split('/')
                .fold(package.path.clone(), |path, part| path.join(part));
            let actual =
                fsutil::sha256_file(&path).map_err(InstallError::io("hash package file", &path))?;
            if actual != fsutil::to_hex(sha256) {
                return Err(corrupt("a file in the package tree was changed"));
            }
        }
        Ok(())
    }

    /// Capabilities the user granted to the release `digest` in
    /// `profile_id`, for diagnostics. Never an authorization: a use is
    /// checked by the permission engine.
    ///
    /// # Errors
    ///
    /// Storage errors.
    pub fn granted_capabilities(
        &self,
        profile_id: &str,
        digest: &str,
    ) -> Result<BTreeSet<String>, InstallError> {
        let conn = self.storage.connection();
        let mut stmt = conn
            .prepare("SELECT capability FROM profile_grants WHERE profile_id = ?1 AND digest = ?2")
            .map_err(InstallError::db("read grants"))?;
        let rows = stmt
            .query_map([profile_id, digest], |row| row.get(0))
            .map_err(InstallError::db("read grants"))?;
        rows.collect::<Result<BTreeSet<String>, _>>()
            .map_err(InstallError::db("read grants"))
    }

    /// Every capability granted to an installed release, by profile.
    ///
    /// # Errors
    ///
    /// Storage errors.
    pub fn grants(&self) -> Result<Vec<Grant>, InstallError> {
        let conn = self.storage.connection();
        let mut stmt = conn
            .prepare(
                "SELECT profile_id, package_id, version, digest, capability FROM profile_grants
                 ORDER BY profile_id, package_id, version, digest, capability",
            )
            .map_err(InstallError::db("list grants"))?;
        let rows = stmt
            .query_map([], |row| {
                Ok(Grant {
                    profile_id: row.get(0)?,
                    id: row.get(1)?,
                    version: row.get(2)?,
                    digest: row.get(3)?,
                    capability: row.get(4)?,
                })
            })
            .map_err(InstallError::db("list grants"))?;
        rows.collect::<Result<_, _>>()
            .map_err(InstallError::db("list grants"))
    }

    /// Take back one capability of the release `digest` in `profile_id`. The
    /// release stays installed and every other grant stays. `false` when it
    /// was not granted. The next use is refused: a grant is read from the
    /// database for every call that needs it.
    ///
    /// # Errors
    ///
    /// Storage errors.
    pub fn revoke_capability(
        &mut self,
        profile_id: &str,
        digest: &str,
        capability: &str,
    ) -> Result<bool, InstallError> {
        self.storage
            .connection_mut()
            .execute(
                "DELETE FROM profile_grants
                  WHERE profile_id = ?1 AND digest = ?2 AND capability = ?3",
                [profile_id, digest, capability],
            )
            .map(|rows| rows != 0)
            .map_err(InstallError::db("revoke grant"))
    }

    /// The profile and base release that were active before the present ones.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::NoPreviousTheme`](crate::ErrorCode::NoPreviousTheme) or
    /// storage errors.
    pub fn previous_theme(&self) -> Result<PreviousTheme, InstallError> {
        self.storage
            .previous_theme()?
            .ok_or(InstallError::NoPreviousTheme)
    }

    /// The profile and lock [`Installer::apply`] would commit for `plan`.
    /// Changes nothing.
    ///
    /// # Errors
    ///
    /// As [`Installer::activate`].
    pub fn planned_profile(&self, plan: &ApplyPlan) -> Result<ProfileState, InstallError> {
        let documents = self.planned_documents(plan)?;
        Ok(ProfileState {
            profile: documents.profile,
            lock: documents.lock,
            notices: Vec::new(),
        })
    }

    pub(crate) fn planned_documents(&self, plan: &ApplyPlan) -> Result<Documents, InstallError> {
        let base = self.installed_base(&plan.digest)?;
        match &plan.profile {
            None => self.documents_with_base(&plan.profile_id, &base),
            Some(profile) if profile.id == SAFE_MODE_PROFILE => Err(invalid(format!(
                "{SAFE_MODE_PROFILE} is reserved for safe mode"
            ))),
            Some(profile) if profile.id == plan.profile_id => {
                self.documents(profile.clone(), &base)
            }
            Some(profile) => Err(invalid(format!(
                "the plan activates {:?} but describes {:?}",
                plan.profile_id, profile.id
            ))),
        }
    }

    /// The release of the installed package `digest`.
    pub(crate) fn installed_base(&self, digest: &str) -> Result<PackageRelease, InstallError> {
        self.package(digest)?
            .ok_or_else(|| InstallError::NotInstalled(digest.to_owned()))?
            .release()
            .ok_or_else(|| InstallError::StoreCorrupt {
                digest: digest.to_owned(),
                reason: "its index entry does not name a valid release",
            })
    }

    /// Documents that make `base` the base theme of `profile_id` and keep
    /// everything else the profile says.
    pub(crate) fn documents_with_base(
        &self,
        profile_id: &str,
        base: &PackageRelease,
    ) -> Result<Documents, InstallError> {
        let mut profile = self.current_profile(profile_id)?;
        profile.base_theme = Some(ThemeRef::new(base.key.clone(), base.version.clone()));
        self.documents(profile, base)
    }

    /// What `profile_id` says now: the user's file, else the last known-good
    /// profile, else an empty one. A committed copy that is missing (after
    /// database recovery) or damaged never hides a valid file.
    fn current_profile(&self, profile_id: &str) -> Result<Profile, InstallError> {
        let empty = Profile::new(profile_id, profile_id).map_err(invalid)?;
        if profile_id == SAFE_MODE_PROFILE {
            return Ok(empty); // safe mode never depends on an earlier profile
        }
        let known_good = match self.committed(profile_id)? {
            Some(committed) => {
                let parsed = parse_own_profile(&committed.profile_json, profile_id).ok();
                if !committed.files_written
                    && let Some(profile) = parsed
                {
                    return Ok(profile); // the file is older than the activation
                }
                parsed
            }
            None => None,
        };
        Ok(self
            .profile_file(profile_id)
            .or(known_good)
            .unwrap_or(empty))
    }

    /// The profile in `profile.json`, when it is there and valid.
    fn profile_file(&self, profile_id: &str) -> Option<Profile> {
        if profile_id == SAFE_MODE_PROFILE || is_reserved_device_name(profile_id) {
            return None;
        }
        let path = self.paths.profile_dir(profile_id).join(PROFILE_FILE);
        parse_own_profile(&read_document(&path).ok()?, profile_id).ok()
    }

    /// The lock in `profile.lock`, when it is there and valid. Only for
    /// recovery, when the committed one is gone.
    fn lock_file(&self, profile_id: &str) -> Option<ProfileLock> {
        if profile_id == SAFE_MODE_PROFILE || is_reserved_device_name(profile_id) {
            return None;
        }
        let path = self.paths.profile_dir(profile_id).join(PROFILE_LOCK_FILE);
        parse_profile_lock(&read_document(&path).ok()?)
            .ok()
            .filter(|lock| lock.profile == profile_id)
    }

    /// Lock `profile` to the installed releases. `base` is its base theme
    /// (or the bundled default theme), possibly not indexed yet. A pinned
    /// release that is gone keeps its pin: there is nothing to replace it.
    pub(crate) fn documents(
        &self,
        profile: Profile,
        base: &PackageRelease,
    ) -> Result<Documents, InstallError> {
        // What is written must read back.
        parse_profile(&profile.to_json_string()).map_err(invalid)?;
        if is_reserved_device_name(&profile.id) {
            return Err(invalid(format!(
                "{:?} cannot be a profile directory on Windows",
                profile.id
            )));
        }
        let mut releases = self.releases()?;
        releases.retain(|release| {
            release.key != base.key || release.version != base.version || release == base
        });
        if !releases.contains(base) {
            releases.push(base.clone());
        }
        let previous = self
            .committed(&profile.id)?
            .and_then(|committed| parse_profile_lock(&committed.lock_json).ok())
            .or_else(|| self.lock_file(&profile.id));
        if let Some(previous) = previous {
            for pin in previous.packages {
                if !releases
                    .iter()
                    .any(|release| release.key == pin.key && release.version == pin.version)
                {
                    releases.push(pin);
                }
            }
        }
        let lock = generate_lock(&profile, &releases).map_err(|issues| {
            let query = issues.first().map_or_else(String::new, |issue| {
                format!(
                    "{} (named by profile {} at {})",
                    issue.key.id(),
                    profile.id,
                    issue.pointer
                )
            });
            match issues.first().map(|issue| issue.code) {
                Some(LockCode::Ambiguous) => InstallError::Ambiguous {
                    query,
                    candidates: Vec::new(),
                },
                _ => InstallError::NotInstalled(query),
            }
        })?;
        Ok(Documents {
            profile,
            lock,
            base_digest: store_digest(&base.digest).to_owned(),
        })
    }

    /// Activate the documents' profile: one transaction for the profile,
    /// its documents and its install locks, then the files. Also returns what
    /// [`mirror_activation`](Self::mirror_activation) has to say.
    pub(crate) fn commit_documents(
        &mut self,
        documents: &Documents,
    ) -> Result<(ActiveTheme, Vec<String>), InstallError> {
        self.stage_profile_files(documents)?;
        let active = {
            let tx = self
                .storage
                .connection_mut()
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(InstallError::db("begin activation"))?;
            let active = activate_in(&tx, documents.profile_id(), &documents.base_digest)?;
            store_documents(&tx, documents)?;
            tx.commit().map_err(InstallError::db("commit activation"))?;
            active
        };
        self.fault(FaultPoint::ActivateBeforeFiles)?;
        let warnings = self.mirror_activation(documents.profile_id());
        Ok((active, warnings))
    }

    /// Take the release `removed` out of `profiles` and give `fallback` to
    /// those that had it as their base theme (INS-009). Surfaces that showed
    /// it go back to the base theme; everything else in the profiles stays.
    /// One transaction for all of them. The active profile stays the active
    /// one. Also returns what
    /// [`mirror_activation`](Self::mirror_activation) has to say.
    pub(crate) fn replace_in_profiles(
        &mut self,
        profiles: &[String],
        removed: &PackageRelease,
        fallback: &PackageRelease,
    ) -> Result<Vec<String>, InstallError> {
        let releases = self.releases()?;
        let mut changed = Vec::new();
        for profile_id in profiles {
            let mut profile = self.current_profile(profile_id)?;
            profile
                .surfaces
                .retain(|_, theme| theme.key != removed.key || theme.version != removed.version);
            let base = releases
                .iter()
                .filter(|release| *release != removed)
                .find(|release| {
                    profile.base_theme.as_ref().is_some_and(|theme| {
                        theme.key == release.key && theme.version == release.version
                    })
                })
                .unwrap_or(fallback);
            profile.base_theme = Some(ThemeRef::new(base.key.clone(), base.version.clone()));
            let documents = self.documents(profile, base)?;
            self.stage_profile_files(&documents)?;
            changed.push(documents);
        }
        let active = self.storage.active_theme()?.map(|theme| theme.profile_id);
        let tx = self
            .storage
            .connection_mut()
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(InstallError::db("begin fallback"))?;
        for documents in &changed {
            if active.as_deref() == Some(documents.profile_id()) {
                activate_in(&tx, documents.profile_id(), &documents.base_digest)?;
            } else {
                tx.execute(
                    "UPDATE profiles
                        SET base_digest = ?2, revision = revision + 1, updated_at = ?3
                      WHERE profile_id = ?1",
                    params![documents.profile_id(), documents.base_digest, unix_now()],
                )
                .map_err(InstallError::db("give the profile its fallback"))?;
            }
            store_documents(&tx, documents)?;
        }
        tx.commit().map_err(InstallError::db("commit fallback"))?;
        self.fault(FaultPoint::ActivateBeforeFiles)?;
        Ok(changed
            .iter()
            .flat_map(|documents| self.mirror_activation(documents.profile_id()))
            .collect())
    }

    /// Write both documents to temporary files, so an unwritable directory
    /// is found before anything is committed.
    pub(crate) fn stage_profile_files(&self, documents: &Documents) -> Result<(), InstallError> {
        let staged = self.write_temporaries(
            documents.profile_id(),
            &documents.profile.to_json_string(),
            &documents.lock.to_json_string(),
        );
        required(documents.profile_id(), staged.map(drop))
    }

    /// Bring the files that mirror an activation of `profile_id` up to date.
    /// It is committed and stands whatever happens here, so a file that
    /// cannot be written is a warning: the committed copy applies, and the
    /// next open writes the file.
    pub(crate) fn mirror_activation(&self, profile_id: &str) -> Vec<String> {
        let mut warnings = Vec::new();
        if let Err(error) = self.storage.write_active_record() {
            let error = InstallError::from(error);
            warnings.push(format!(
                "the active-theme record could not be written ({}); Glint tries again when it stops or starts",
                cause(&error)
            ));
        }
        match self.write_profile_files(profile_id) {
            Ok(None) => {}
            Ok(Some(kept)) => warnings.push(format!(
                "{profile_id}/{PROFILE_FILE} was replaced; the file you had is kept as {kept}"
            )),
            // Safe mode never reads its files.
            Err(_) if profile_id == SAFE_MODE_PROFILE => {}
            Err(error) => warnings.push(format!(
                "{profile_id}/{PROFILE_FILE} and {PROFILE_LOCK_FILE} could not be written ({}); the activation applies, and Glint writes them when it starts again",
                cause(&error)
            )),
        }
        warnings
    }

    /// Put the committed documents of `profile_id` in place. Returns the name
    /// of the copy when the user had changed `profile.json`.
    fn write_profile_files(&self, profile_id: &str) -> Result<Option<String>, InstallError> {
        let Some(committed) = self.committed(profile_id)? else {
            return Ok(None);
        };
        // A damaged committed copy never replaces a file.
        let profile = parse_own_profile(&committed.profile_json, profile_id).map_err(invalid)?;
        let [lock, document] =
            self.write_temporaries(profile_id, &committed.profile_json, &committed.lock_json)?;
        let replace = |(temporary, target): &(PathBuf, PathBuf)| {
            fs::rename(temporary, target).map_err(InstallError::io("replace profile file", target))
        };
        replace(&lock)?;

        let dir = self.paths.profile_dir(profile_id);
        let current = dir.join(PROFILE_FILE);
        let on_disk = read_document(&current);
        let parsed = on_disk
            .as_ref()
            .ok()
            .and_then(|text| parse_own_profile(text, profile_id).ok());
        let mut kept = None;
        if parsed.as_ref() == Some(&profile) {
            // It says the same already, perhaps in the user's own layout.
            let _ = fs::remove_file(&document.0);
        } else if fs::symlink_metadata(&current).is_err()
            || (parsed.is_some() && on_disk.ok() == committed.written_json)
        {
            replace(&document)?;
        } else {
            let name = unique_name(&dir, KEPT_FILE);
            let copy = dir.join(&name);
            fs::rename(&current, &copy).map_err(InstallError::io("keep profile file", &copy))?;
            if let Err(error) = replace(&document) {
                let _ = fs::rename(&copy, &current);
                return Err(error);
            }
            kept = Some(name);
        }
        // The files must survive a power loss before the database says so.
        fsutil::sync_dir(&dir).map_err(InstallError::io("flush profile directory", &dir))?;
        self.storage
            .connection()
            .execute(
                "UPDATE profile_documents SET files_written = 1, written_json = profile_json
                  WHERE profile_id = ?1",
                [profile_id],
            )
            .map_err(InstallError::db("mark profile files written"))?;
        Ok(kept)
    }

    /// Finish what an interrupted activation left, and give an active
    /// profile without committed documents (activated by an older version,
    /// or restored after database recovery) its documents. Runs on every
    /// open; a file that cannot be written never blocks opening, because the
    /// committed copy applies until it can.
    pub(crate) fn reconcile_profiles(&mut self) -> Result<(), InstallError> {
        for profile_id in self.unwritten_profiles()? {
            self.finish_profile_files(&profile_id);
        }
        let Some(active) = self.active_theme()? else {
            return Ok(());
        };
        if self.committed(&active.profile_id)?.is_some() {
            return Ok(());
        }
        let Some(base) = self
            .package(&active.package_digest)?
            .and_then(|package| package.release())
        else {
            return Ok(());
        };
        let Some(documents) = self.recovered_documents(&active.profile_id, &base) else {
            return Ok(());
        };
        let tx = self
            .storage
            .connection_mut()
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(InstallError::db("begin profile recovery"))?;
        store_documents(&tx, &documents)?;
        tx.commit()
            .map_err(InstallError::db("commit profile recovery"))?;
        self.finish_profile_files(&active.profile_id);
        Ok(())
    }

    fn finish_profile_files(&mut self, profile_id: &str) {
        if let Ok(Some(kept)) = self.write_profile_files(profile_id) {
            self.startup
                .kept_profile_files
                .push(format!("{profile_id}/{kept}"));
        }
    }

    /// The documents of an active profile the database knows nothing about.
    /// A valid `profile.json` is kept. Its lock file is trusted only when it
    /// pins the active base release; otherwise only that release is pinned,
    /// and the rest is reported as unlocked instead of silently pinned.
    fn recovered_documents(&self, profile_id: &str, base: &PackageRelease) -> Option<Documents> {
        let fresh = || {
            let mut profile = Profile::new(profile_id, profile_id).ok()?;
            profile.base_theme = Some(ThemeRef::new(base.key.clone(), base.version.clone()));
            Some(profile)
        };
        if is_reserved_device_name(profile_id) {
            return None;
        }
        let on_disk = self.profile_file(profile_id);
        let file_lock = on_disk.as_ref().and_then(|_| self.lock_file(profile_id));
        let profile = match on_disk {
            Some(profile) => profile,
            None => fresh()?,
        };
        let pins_base = |lock: &ProfileLock| match &profile.base_theme {
            Some(_) => lock.find(&base.key) == Some(base),
            None => base.key.id() == DEFAULT_THEME_ID,
        };
        let lock = match file_lock.filter(pins_base) {
            Some(lock) => lock,
            None => ProfileLock::new(profile_id, vec![base.clone()]).ok()?,
        };
        Some(Documents {
            profile,
            lock,
            base_digest: store_digest(&base.digest).to_owned(),
        })
    }

    fn unwritten_profiles(&self) -> Result<Vec<String>, InstallError> {
        let conn = self.storage.connection();
        let mut stmt = conn
            .prepare(
                "SELECT profile_id FROM profile_documents WHERE files_written = 0
                 ORDER BY profile_id",
            )
            .map_err(InstallError::db("list profile documents"))?;
        let rows = stmt
            .query_map([], |row| row.get(0))
            .map_err(InstallError::db("list profile documents"))?;
        rows.collect::<Result<Vec<String>, _>>()
            .map_err(InstallError::db("list profile documents"))
    }

    fn committed(&self, profile_id: &str) -> Result<Option<Committed>, InstallError> {
        self.storage
            .connection()
            .query_row(
                "SELECT profile_json, lock_json, files_written, written_json
                   FROM profile_documents WHERE profile_id = ?1",
                [profile_id],
                |row| {
                    Ok(Committed {
                        profile_json: row.get(0)?,
                        lock_json: row.get(1)?,
                        files_written: row.get(2)?,
                        written_json: row.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(InstallError::db("read profile documents"))
    }

    /// Write both documents, flushed, beside their targets; returns
    /// `(temporary, target)` pairs, the lock first, so a `profile.json` is
    /// never newer than the lock beside it.
    fn write_temporaries(
        &self,
        profile_id: &str,
        profile_json: &str,
        lock_json: &str,
    ) -> Result<[(PathBuf, PathBuf); 2], InstallError> {
        let dir = self.paths.profile_dir(profile_id);
        self.paths.check_within(&dir)?;
        fs::create_dir_all(&dir).map_err(InstallError::io("create profile directory", &dir))?;
        if !glint_storage::is_real_dir(&dir) {
            return Err(glint_storage::StorageError::PathNotDirectory(dir).into());
        }
        let write = |name: &str, text: &str| {
            let temporary = dir.join(format!("{name}.tmp"));
            File::create(&temporary)
                .and_then(|mut file| {
                    file.write_all(text.as_bytes())?;
                    file.sync_all()
                })
                .map_err(InstallError::io("write profile file", &temporary))?;
            Ok::<_, InstallError>((temporary, dir.join(name)))
        };
        Ok([
            write(PROFILE_LOCK_FILE, lock_json)?,
            write(PROFILE_FILE, profile_json)?,
        ])
    }
}

/// Store a profile that does not become active, inside the caller's
/// transaction.
pub(crate) fn store_profile(conn: &Connection, documents: &Documents) -> Result<(), InstallError> {
    conn.execute(
        "INSERT INTO profiles (profile_id, display_name, base_digest, revision, updated_at)
              VALUES (?1, ?1, ?2, 1, ?3)
         ON CONFLICT (profile_id) DO UPDATE
                 SET base_digest = excluded.base_digest,
                     revision = profiles.revision + 1,
                     updated_at = excluded.updated_at",
        params![documents.profile_id(), documents.base_digest, unix_now()],
    )
    .map_err(InstallError::db("store profile"))?;
    store_documents(conn, documents)
}

/// Store the documents and mirror the lock's pins into the profile's
/// install locks, inside the caller's transaction. The profile row exists.
pub(crate) fn store_documents(
    conn: &Connection,
    documents: &Documents,
) -> Result<(), InstallError> {
    let profile_id = documents.profile_id();
    conn.execute(
        "INSERT INTO profile_documents (profile_id, profile_json, lock_json, files_written)
              VALUES (?1, ?2, ?3, 0)
         ON CONFLICT (profile_id) DO UPDATE
                 SET profile_json = excluded.profile_json,
                     lock_json = excluded.lock_json,
                     files_written = 0",
        params![
            profile_id,
            documents.profile.to_json_string(),
            documents.lock.to_json_string()
        ],
    )
    .map_err(InstallError::db("store profile documents"))?;
    conn.execute(
        "DELETE FROM install_locks WHERE profile_id = ?1",
        [profile_id],
    )
    .map_err(InstallError::db("replace install locks"))?;
    for pin in &documents.lock.packages {
        conn.execute(
            "INSERT INTO install_locks (profile_id, digest) VALUES (?1, ?2)",
            params![profile_id, store_digest(&pin.digest)],
        )
        .map_err(InstallError::db("replace install locks"))?;
    }
    Ok(())
}

/// Collect every regular file under `dir` as a `/`-separated path. `false`
/// when the tree holds a link or another special file.
fn list_files(dir: &Path, prefix: &str, found: &mut BTreeSet<String>) -> io::Result<bool> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = format!("{prefix}{name}");
        let kind = entry.file_type()?;
        if kind.is_file() {
            found.insert(path);
        } else if !kind.is_dir()
            || !glint_storage::is_real_dir(&entry.path())
            || !list_files(&entry.path(), &format!("{path}/"), found)?
        {
            return Ok(false);
        }
    }
    Ok(true)
}
