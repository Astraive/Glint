//! `Installer::install` and `Installer::remove` (INS-003).
//!
//! # Store layout
//!
//! ```text
//! <data>/store/<sha256>/          one immutable entry per release
//!     source.glint                the validated archive
//!     root/                       the extracted tree
//!     install.record              metadata for rebuilding the index
//! <data>/staging/<pkg-...>/       private staging (same volume as store)
//! <data>/trash/<sha256>-<n>/      removed entries awaiting deletion
//! ```
//!
//! # Install transaction
//!
//! 1. Refuse candidates not staged under [`Installer::staging_root`] and
//!    provenance that does not describe the candidate.
//! 2. If the digest is installed, check its store entry. An intact one is
//!    returned as it is (idempotent re-install) and the new staging copy is
//!    discarded; a damaged or missing one is replaced by the staging copy.
//! 3. Write `install.record` into the staging directory.
//! 4. Commit a journal row (`install`, digest, staging name).
//! 5. Rename the staging directory to `store/<sha256>` (one atomic rename on
//!    one volume; the entry appears complete or not at all) and seal the
//!    entry, so nothing in it can be added, changed or removed.
//! 6. In one transaction: insert the package row, delete the journal row
//!    and, only if requested, activate it. Commit.
//!
//! A crash before step 6 commits leaves the previous state: the journal row
//! survives and [`Installer::recover_pending`] removes the moved entry and
//! the staging directory. Removal mirrors this: the entry is unsealed and
//! renamed into the trash.

use std::collections::BTreeMap;
use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};

use glint_package::{
    PackageCandidate, check_path_len, remove_package_dir, seal_entry, unseal_entry,
};
use glint_schema::{DependencyNode, resolve_dependencies};
use glint_sources::SourceOrigin;
use glint_storage::rusqlite::{OptionalExtension, Row, TransactionBehavior, params};
use glint_storage::{ActiveTheme, GlintPaths, Storage, StorageError, activate_in, unix_now};

use crate::error::InstallError;
use crate::fault::{FaultInjector, FaultPoint};
use crate::profile::store_documents;
use crate::record::StoreRecord;
use crate::recover::RecoveryReport;

/// Name of the extracted tree inside a store entry (as in staging).
pub(crate) const ROOT_DIR: &str = "root";
/// Name of the archive copy inside a store entry (as in staging).
pub(crate) const ARCHIVE_NAME: &str = "source.glint";

/// An installed, immutable release.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct InstalledPackage {
    /// Content address: lowercase hex SHA-256 of the archive.
    pub digest: String,
    /// Manifest `kind` (`theme`).
    pub kind: String,
    /// Manifest `id`.
    pub id: String,
    /// Manifest `version`.
    pub version: String,
    /// Source kind recorded at install (`local-archive`, ...).
    pub source_kind: String,
    /// Canonical source location recorded at install.
    pub source_locator: String,
    /// Archive size in bytes.
    pub archive_size: u64,
    /// The extracted, read-only package tree.
    pub path: PathBuf,
    /// The validated archive copy.
    pub archive_path: PathBuf,
    /// Unix time of installation.
    pub installed_at: i64,
    /// Identity origin (ADR 0006): `local`, `registry:<url>`,
    /// `git:<url>[#subpath]` or `artifact:<url>`.
    pub origin: String,
    /// Registry name for registry sources.
    pub registry: Option<String>,
    /// Pinned Git commit for Git sources.
    pub git_commit: Option<String>,
    /// Canonical local path for local sources.
    pub local_path: Option<String>,
    /// Signing status (`unsigned` until SEC-005).
    pub signing: String,
    /// Unix time the source was read.
    pub retrieved_at: i64,
    /// The user asked to keep this release (INS-009); it cannot be removed.
    pub pinned: bool,
    /// The version that the last update to this release replaced, while going
    /// back to it is possible (INS-008).
    pub updated_from: Option<String>,
}

/// Options for [`Installer::install_with`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct InstallOptions {
    /// Make the package the base theme of this profile and activate it, in
    /// the same transaction as the install. `None` (the default, and what
    /// CLI import uses) installs without activating.
    pub activate_profile: Option<String>,
}

impl InstallOptions {
    /// Install and activate in `profile_id`.
    pub fn activate(profile_id: impl Into<String>) -> Self {
        Self {
            activate_profile: Some(profile_id.into()),
        }
    }
}

/// The transactional package installer. Holds the exclusive installer lock
/// for its lifetime.
pub struct Installer {
    pub(crate) storage: Storage,
    pub(crate) paths: GlintPaths,
    _lock: File,
    pub(crate) faults: Option<Box<dyn FaultInjector>>,
    pub(crate) startup: RecoveryReport,
}

impl std::fmt::Debug for Installer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Installer")
            .field("paths", &self.paths)
            .field("fault_injector", &self.faults.is_some())
            .finish_non_exhaustive()
    }
}

impl Installer {
    /// Take the installer lock, open the state database (migrating and
    /// recovering it) and run [`recover_pending`](Self::recover_pending).
    /// The startup report is kept in
    /// [`startup_recovery`](Self::startup_recovery).
    ///
    /// # Errors
    ///
    /// [`ErrorCode::Busy`](crate::ErrorCode::Busy) when another installer
    /// holds the lock, storage errors, or recovery I/O errors.
    pub fn open(paths: &GlintPaths) -> Result<Self, InstallError> {
        Self::open_with(paths, Storage::open)
    }

    /// [`open`](Self::open) for safe mode, which works whatever state the
    /// database is in: one that a newer Glint wrote or that cannot be migrated
    /// is kept beside a fresh one instead of being an error
    /// ([`Storage::open_or_set_aside`]). `storage().recovery()` says where.
    /// The installed packages are indexed again from the store.
    ///
    /// # Errors
    ///
    /// As [`open`](Self::open), for causes a fresh database does not solve.
    pub fn open_for_safe_mode(paths: &GlintPaths) -> Result<Self, InstallError> {
        Self::open_with(paths, Storage::open_or_set_aside)
    }

    fn open_with(
        paths: &GlintPaths,
        open_storage: fn(&GlintPaths) -> Result<Storage, StorageError>,
    ) -> Result<Self, InstallError> {
        // The lock first: nobody else may be using the database while it is
        // migrated, recovered or replaced.
        paths.ensure_dirs()?;
        let lock_path = paths.installer_lock_file();
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(InstallError::io("open installer lock", &lock_path))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(InstallError::Busy(lock_path)),
            Err(TryLockError::Error(source)) => {
                return Err(InstallError::Io {
                    context: "take installer lock",
                    path: lock_path,
                    source,
                });
            }
        }
        let mut installer = Self {
            storage: open_storage(paths)?,
            paths: paths.clone(),
            _lock: lock,
            faults: None,
            startup: RecoveryReport::default(),
        };
        installer.startup = installer.recover_pending()?;
        installer.reconcile_profiles()?;
        Ok(installer)
    }

    /// What [`open`](Self::open) recovered at startup.
    pub fn startup_recovery(&self) -> &RecoveryReport {
        &self.startup
    }

    /// The resolved paths.
    pub fn paths(&self) -> &GlintPaths {
        &self.paths
    }

    /// The state database.
    pub fn storage(&self) -> &Storage {
        &self.storage
    }

    /// The state database, for the permission engine: consent is recorded
    /// there and nowhere else (CAP-004).
    pub fn storage_mut(&mut self) -> &mut Storage {
        &mut self.storage
    }

    /// Where sources must stage candidates for this installer
    /// (`PackageSource::stage(source, installer.staging_root())`).
    pub fn staging_root(&self) -> PathBuf {
        self.paths.staging_dir()
    }

    /// Install a fault injector that simulates crashes (tests only).
    pub fn set_fault_injector(&mut self, injector: impl FaultInjector + 'static) {
        self.faults = Some(Box::new(injector));
    }

    /// Remove the fault injector.
    pub fn clear_fault_injector(&mut self) {
        self.faults = None;
    }

    pub(crate) fn fault(&mut self, point: FaultPoint) -> Result<(), InstallError> {
        if let Some(injector) = &mut self.faults
            && injector.crash_at(point)
        {
            return Err(InstallError::Interrupted(point));
        }
        Ok(())
    }

    /// Install without activating. See [`install_with`](Self::install_with).
    ///
    /// # Errors
    ///
    /// As [`install_with`](Self::install_with).
    pub fn install(
        &mut self,
        candidate: PackageCandidate,
        origin: SourceOrigin,
    ) -> Result<InstalledPackage, InstallError> {
        self.install_with(candidate, origin, &InstallOptions::default())
    }

    /// Move a validated candidate into the content-addressed store and
    /// record it, transactionally. Installing an already installed digest
    /// returns the existing package (activating it if requested) after
    /// repairing its store entry if that was damaged or missing; its record
    /// and everything that refers to it are kept.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::CandidateOutsideStaging`](crate::ErrorCode::CandidateOutsideStaging),
    /// [`ErrorCode::OriginMismatch`](crate::ErrorCode::OriginMismatch),
    /// [`ErrorCode::DependenciesUnmet`](crate::ErrorCode::DependenciesUnmet),
    /// [`ErrorCode::StoreConflict`](crate::ErrorCode::StoreConflict), I/O and
    /// storage errors. On every error the previous state is kept.
    pub fn install_with(
        &mut self,
        candidate: PackageCandidate,
        origin: SourceOrigin,
        options: &InstallOptions,
    ) -> Result<InstalledPackage, InstallError> {
        self.install_or_repair(candidate, origin, options)
            .map(|(package, _)| package)
    }

    /// [`install_with`](Self::install_with), and whether the store was left
    /// as it was because the release was installed and intact.
    pub(crate) fn install_or_repair(
        &mut self,
        mut candidate: PackageCandidate,
        origin: SourceOrigin,
        options: &InstallOptions,
    ) -> Result<(InstalledPackage, bool), InstallError> {
        let digest = candidate.sha256_hex();
        let staging_dir = candidate.staging_dir().to_path_buf();
        self.check_candidate(&candidate, &origin, &staging_dir)?;
        // Identity policy (INS-004) first: an existing digest from another
        // origin is an OriginCollision, not an idempotent re-install.
        let identity = self.check_identity(&candidate, &origin)?;

        if let Some(existing) = self.package(&digest)? {
            let intact = match self.verify(&digest) {
                Ok(()) => true,
                Err(error @ InstallError::Storage(_)) => return Err(error),
                // Damaged, or not even readable: the candidate has the same
                // bytes and replaces it.
                Err(_) => false,
            };
            if intact {
                // Removes the staging copy.
                drop(candidate);
            } else {
                self.repair(candidate, &existing)?;
            }
            if let Some(profile) = &options.activate_profile {
                self.activate(profile, &digest)?;
            }
            return Ok((existing, intact));
        }
        self.check_dependencies(&candidate)?;
        let store_entry = self.paths.store_dir().join(&digest);
        if fs::symlink_metadata(&store_entry).is_ok() {
            return Err(InstallError::StoreConflict(store_entry));
        }
        let record = StoreRecord {
            digest: digest.clone(),
            kind: candidate.manifest.kind.as_str().to_owned(),
            package_id: candidate.manifest.id.clone(),
            version: candidate.manifest.version.to_string(),
            archive_size: candidate.archive_size,
            source_kind: origin.kind.as_str().to_owned(),
            source_locator: origin.locator.clone(),
            installed_at: unix_now(),
            origin: identity.as_str().to_owned(),
            registry: origin.registry.clone(),
            git_commit: origin.git_commit.clone(),
            local_path: origin
                .local_path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
            signing: crate::provenance::signing_name(origin.signing).to_owned(),
            retrieved_at: origin
                .retrieved_at
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX)),
        };
        let documents = match &options.activate_profile {
            Some(profile) => {
                let release = crate::provenance::candidate_release(&candidate, identity)?;
                let documents = self.documents_with_base(profile, &release)?;
                self.stage_profile_files(&documents)?;
                Some(documents)
            }
            None => None,
        };
        record.write_new(&staging_dir)?;

        // From here on the staging directory belongs to the journal.
        candidate.keep_staging();
        drop(candidate);
        let staging_name = dir_name(&staging_dir)?;
        let txn = self.journal_insert("install", &digest, Some(&staging_name), None)?;
        self.fault(FaultPoint::InstallAfterJournal)?;

        self.place_in_store(&staging_dir, &store_entry, txn)?;
        self.fault(FaultPoint::InstallAfterMove)?;

        {
            let tx = self
                .storage
                .connection_mut()
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(InstallError::db("begin install commit"))?;
            insert_package(&tx, &record)?;
            tx.execute("DELETE FROM install_journal WHERE txn_id = ?1", [txn])
                .map_err(InstallError::db("close install journal"))?;
            if let Some(documents) = &documents {
                activate_in(&tx, documents.profile_id(), &documents.base_digest)?;
                store_documents(&tx, documents)?;
            }
            // Dropping `tx` here (simulated crash) rolls it back.
            if let Some(injector) = &mut self.faults
                && injector.crash_at(FaultPoint::InstallBeforeCommit)
            {
                return Err(InstallError::Interrupted(FaultPoint::InstallBeforeCommit));
            }
            tx.commit().map_err(InstallError::db("commit install"))?;
        }
        if let Some(documents) = &documents {
            // Reported by `profile_state` until it is put right.
            let _ = self.mirror_activation(documents.profile_id());
        }
        self.fault(FaultPoint::InstallAfterCommit)?;
        Ok((self.installed_from(&record), false))
    }

    /// Replace the damaged or missing store entry of an installed release
    /// with a candidate of the same digest. The index row, and with it every
    /// profile, pin and grant, is untouched. A crash leaves the entry damaged
    /// or missing, and installing again repairs it.
    fn repair(
        &mut self,
        mut candidate: PackageCandidate,
        installed: &InstalledPackage,
    ) -> Result<(), InstallError> {
        let staging_dir = candidate.staging_dir().to_path_buf();
        StoreRecord::from(installed).write_new(&staging_dir)?;
        candidate.keep_staging();
        drop(candidate);
        let staging_name = dir_name(&staging_dir)?;
        let txn = self.journal_insert("install", &installed.digest, Some(&staging_name), None)?;
        self.fault(FaultPoint::InstallAfterJournal)?;

        let store_entry = self.paths.store_dir().join(&installed.digest);
        if let Err(source) = remove_package_dir(&store_entry) {
            let _ = remove_package_dir(&staging_dir);
            self.journal_delete(txn)?;
            return Err(InstallError::Io {
                context: "remove damaged store entry",
                path: store_entry,
                source,
            });
        }
        self.place_in_store(&staging_dir, &store_entry, txn)?;
        self.fault(FaultPoint::InstallAfterMove)?;
        self.journal_delete(txn)
    }

    /// Rename a staging directory to its store entry and seal it. On failure
    /// neither is left behind and the journal row `txn` is closed.
    fn place_in_store(
        &self,
        staging_dir: &Path,
        store_entry: &Path,
        txn: i64,
    ) -> Result<(), InstallError> {
        let (context, leftover, source) = match fs::rename(staging_dir, store_entry) {
            Ok(()) => match seal_entry(store_entry) {
                Ok(()) => return Ok(()),
                Err(source) => ("seal store entry", store_entry, source),
            },
            Err(source) => ("move package into store", staging_dir, source),
        };
        let _ = remove_package_dir(leftover);
        self.journal_delete(txn)?;
        Err(InstallError::Io {
            context,
            path: store_entry.to_path_buf(),
            source,
        })
    }

    /// Remove an installed release by digest.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::NotInstalled`](crate::ErrorCode::NotInstalled),
    /// [`ErrorCode::InUse`](crate::ErrorCode::InUse) while the active profile
    /// or any profile (base theme or install lock) references it,
    /// [`ErrorCode::Pinned`](crate::ErrorCode::Pinned) while the user keeps
    /// it, I/O and storage errors. On every error the package stays
    /// installed.
    pub fn remove(&mut self, digest: &str) -> Result<(), InstallError> {
        let package = self
            .package(digest)?
            .ok_or_else(|| InstallError::NotInstalled(digest.to_owned()))?;
        let mut profiles = self.profiles_using(digest)?;
        if let Some(profile) = self.pending_profile(digest)?
            && !profiles.contains(&profile)
        {
            profiles.push(profile);
        }
        if !profiles.is_empty() {
            return Err(InstallError::InUse {
                digest: digest.to_owned(),
                profiles,
            });
        }
        if package.pinned {
            return Err(InstallError::Pinned(digest.to_owned()));
        }
        let store_entry = self.paths.store_dir().join(digest);
        let trash_name = unique_name(&self.paths.trash_dir(), digest);
        let trash_entry = self.paths.trash_dir().join(&trash_name);
        let txn = self.journal_insert("remove", digest, None, Some(&trash_name))?;
        self.fault(FaultPoint::RemoveAfterJournal)?;

        // The rename reports an entry that is missing or still sealed.
        let _ = unseal_entry(&store_entry);
        match fs::rename(&store_entry, &trash_entry) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => {
                let _ = seal_entry(&store_entry);
                self.journal_delete(txn)?;
                return Err(InstallError::Io {
                    context: "move package to trash",
                    path: store_entry,
                    source,
                });
            }
        }
        self.fault(FaultPoint::RemoveAfterMove)?;

        {
            let tx = self
                .storage
                .connection_mut()
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(InstallError::db("begin remove commit"))?;
            tx.execute("DELETE FROM packages WHERE digest = ?1", [digest])
                .map_err(InstallError::db("delete package"))?;
            tx.execute("DELETE FROM install_journal WHERE txn_id = ?1", [txn])
                .map_err(InstallError::db("close remove journal"))?;
            if let Some(injector) = &mut self.faults
                && injector.crash_at(FaultPoint::RemoveBeforeCommit)
            {
                return Err(InstallError::Interrupted(FaultPoint::RemoveBeforeCommit));
            }
            tx.commit().map_err(InstallError::db("commit remove"))?;
        }
        self.fault(FaultPoint::RemoveAfterCommit)?;
        // Committed; a failure here only leaves trash for the next recovery.
        let _ = remove_package_dir(&trash_entry);
        Ok(())
    }

    /// The profile an unfinished apply was giving `digest` to.
    pub(crate) fn pending_profile(&self, digest: &str) -> Result<Option<String>, InstallError> {
        Ok(self
            .pending_apply()?
            .filter(|pending| pending.target_digest == digest)
            .map(|pending| pending.target_profile_id))
    }

    /// Keep an installed release (`true`) or stop keeping it (INS-009). A
    /// pinned release cannot be removed, whether or not a profile uses it.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::NotInstalled`](crate::ErrorCode::NotInstalled) or storage
    /// errors.
    pub fn set_pinned(
        &mut self,
        digest: &str,
        pinned: bool,
    ) -> Result<InstalledPackage, InstallError> {
        self.storage
            .connection()
            .execute(
                "UPDATE packages SET pinned = ?2 WHERE digest = ?1",
                params![digest, pinned],
            )
            .map_err(InstallError::db("pin package"))?;
        self.package(digest)?
            .ok_or_else(|| InstallError::NotInstalled(digest.to_owned()))
    }

    /// One installed package by digest.
    ///
    /// # Errors
    ///
    /// Storage errors.
    pub fn package(&self, digest: &str) -> Result<Option<InstalledPackage>, InstallError> {
        self.storage
            .connection()
            .query_row(
                &format!("SELECT {PACKAGE_COLUMNS} FROM packages WHERE digest = ?1"),
                [digest],
                |row| self.row_to_package(row),
            )
            .optional()
            .map_err(InstallError::db("read package"))
    }

    /// Every installed package, ordered by ID, version and digest.
    ///
    /// # Errors
    ///
    /// Storage errors.
    pub fn installed(&self) -> Result<Vec<InstalledPackage>, InstallError> {
        let conn = self.storage.connection();
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {PACKAGE_COLUMNS} FROM packages ORDER BY package_id, version, digest"
            ))
            .map_err(InstallError::db("list packages"))?;
        let rows = stmt
            .query_map([], |row| self.row_to_package(row))
            .map_err(InstallError::db("list packages"))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(InstallError::db("list packages"))
    }

    /// The active theme.
    ///
    /// # Errors
    ///
    /// Storage errors.
    pub fn active_theme(&self) -> Result<Option<ActiveTheme>, InstallError> {
        Ok(self.storage.active_theme()?)
    }

    /// Activate an installed release as `profile_id`'s base theme (Glint
    /// state only, no surfaces or native settings). The rest of the profile
    /// is kept. `profile.lock` is generated from the installed releases and
    /// written beside `profile.json`, and its pins become the profile's
    /// install locks.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::NotInstalled`](crate::ErrorCode::NotInstalled) for this
    /// release or another one the profile names,
    /// [`ErrorCode::ProfileInvalid`](crate::ErrorCode::ProfileInvalid),
    /// storage and I/O errors; the previous theme then stays active. Files
    /// that cannot be written once the activation is committed are no error;
    /// [`profile_state`](Self::profile_state) reports them.
    pub fn activate(
        &mut self,
        profile_id: &str,
        digest: &str,
    ) -> Result<ActiveTheme, InstallError> {
        self.activate_reporting(profile_id, digest)
            .map(|(active, _)| active)
    }

    /// [`activate`](Self::activate), with the warnings of
    /// [`mirror_activation`](Self::mirror_activation).
    pub(crate) fn activate_reporting(
        &mut self,
        profile_id: &str,
        digest: &str,
    ) -> Result<(ActiveTheme, Vec<String>), InstallError> {
        let base = self.installed_base(digest)?;
        let documents = self.documents_with_base(profile_id, &base)?;
        self.commit_documents(&documents)
    }

    /// Pin an installed release in a profile's install locks (creating the
    /// profile, inactive, if needed). A pinned release cannot be removed.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::NotInstalled`](crate::ErrorCode::NotInstalled) or storage
    /// errors.
    pub fn pin(&mut self, profile_id: &str, digest: &str) -> Result<(), InstallError> {
        glint_storage::validate_profile_id(profile_id)?;
        if self.package(digest)?.is_none() {
            return Err(InstallError::NotInstalled(digest.to_owned()));
        }
        let tx = self
            .storage
            .connection_mut()
            .transaction()
            .map_err(InstallError::db("begin pin"))?;
        tx.execute(
            "INSERT OR IGNORE INTO profiles (profile_id, display_name, base_digest, revision, updated_at)
                  VALUES (?1, ?1, ?2, 0, ?3)",
            params![profile_id, digest, unix_now()],
        )
        .map_err(InstallError::db("create profile"))?;
        tx.execute(
            "INSERT OR IGNORE INTO install_locks (profile_id, digest) VALUES (?1, ?2)",
            params![profile_id, digest],
        )
        .map_err(InstallError::db("pin package"))?;
        tx.commit().map_err(InstallError::db("commit pin"))
    }

    /// Remove a pin.
    ///
    /// # Errors
    ///
    /// Storage errors.
    pub fn unpin(&mut self, profile_id: &str, digest: &str) -> Result<(), InstallError> {
        self.storage
            .connection()
            .execute(
                "DELETE FROM install_locks WHERE profile_id = ?1 AND digest = ?2",
                params![profile_id, digest],
            )
            .map_err(InstallError::db("unpin package"))?;
        Ok(())
    }

    /// Profiles that reference `digest` as base theme or through an install
    /// lock, sorted. The release cannot be removed while there is one.
    ///
    /// # Errors
    ///
    /// Storage errors.
    pub fn profiles_using(&self, digest: &str) -> Result<Vec<String>, InstallError> {
        let conn = self.storage.connection();
        let mut stmt = conn
            .prepare(
                "SELECT profile_id FROM profiles WHERE base_digest = ?1
                 UNION SELECT profile_id FROM install_locks WHERE digest = ?1
                 ORDER BY 1",
            )
            .map_err(InstallError::db("find package references"))?;
        let rows = stmt
            .query_map([digest], |row| row.get(0))
            .map_err(InstallError::db("find package references"))?;
        rows.collect::<Result<Vec<String>, _>>()
            .map_err(InstallError::db("find package references"))
    }

    fn check_candidate(
        &self,
        candidate: &PackageCandidate,
        origin: &SourceOrigin,
        staging_dir: &Path,
    ) -> Result<(), InstallError> {
        let root = self.paths.staging_dir();
        let inside = staging_dir.parent() == Some(root.as_path())
            || match (
                staging_dir.parent().map(fs::canonicalize),
                fs::canonicalize(&root),
            ) {
                (Some(Ok(parent)), Ok(root)) => parent == root,
                _ => false,
            };
        if !inside {
            return Err(InstallError::CandidateOutsideStaging(
                staging_dir.to_path_buf(),
            ));
        }
        if origin.archive_sha256 != candidate.sha256 {
            return Err(InstallError::OriginMismatch("archive digest"));
        }
        if origin.package_id != candidate.manifest.id {
            return Err(InstallError::OriginMismatch("package id"));
        }
        if origin.package_version != candidate.manifest.version.to_string() {
            return Err(InstallError::OriginMismatch("package version"));
        }
        // The store's directory names are longer than those of staging.
        let entry = self.paths.store_dir().join(candidate.sha256_hex());
        for file in &candidate.files {
            check_path_len(&entry.join(ROOT_DIR), &file.path).map_err(InstallError::PathTooLong)?;
        }
        Ok(())
    }

    /// What the theme depends on must be installed (SCH-005). Only packages of
    /// assets can be depended on, and v1 has no package kind for them yet, so an
    /// installed theme never counts.
    fn check_dependencies(&self, candidate: &PackageCandidate) -> Result<(), InstallError> {
        let manifest = &candidate.manifest;
        if manifest.dependencies.is_empty() {
            return Ok(());
        }
        let available: Vec<DependencyNode> = self
            .installed()?
            .into_iter()
            .filter_map(|package| {
                Some(DependencyNode {
                    version: package.version.parse().ok()?,
                    id: package.id,
                    assets_only: false,
                    dependencies: BTreeMap::new(),
                })
            })
            .collect();
        let theme = DependencyNode {
            id: manifest.id.clone(),
            version: manifest.version.clone(),
            assets_only: false,
            dependencies: manifest.dependencies.clone(),
        };
        resolve_dependencies(&theme, &available)
            .map(drop)
            .map_err(InstallError::Dependencies)
    }

    /// Identity policy (INS-004, ADR 0006): classify the candidate against
    /// the installed releases of its package key and refuse a digest
    /// conflict or an origin collision. Returns the candidate's origin.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::IdentityConflict`](crate::ErrorCode::IdentityConflict),
    /// [`ErrorCode::InvalidOrigin`](crate::ErrorCode::InvalidOrigin) and
    /// storage errors.
    pub fn check_identity(
        &self,
        candidate: &PackageCandidate,
        origin: &SourceOrigin,
    ) -> Result<glint_schema::PackageOrigin, InstallError> {
        let package_origin = crate::provenance::package_origin(origin)?;
        let release = crate::provenance::candidate_release(candidate, package_origin.clone())?;
        crate::provenance::classify(&self.installed()?, &release)?;
        Ok(package_origin)
    }

    pub(crate) fn journal_insert(
        &self,
        operation: &str,
        digest: &str,
        staging_name: Option<&str>,
        trash_name: Option<&str>,
    ) -> Result<i64, InstallError> {
        let conn = self.storage.connection();
        conn.execute(
            "INSERT INTO install_journal (operation, digest, staging_name, trash_name, created_at)
                  VALUES (?1, ?2, ?3, ?4, ?5)",
            params![operation, digest, staging_name, trash_name, unix_now()],
        )
        .map_err(InstallError::db("open journal"))?;
        Ok(conn.last_insert_rowid())
    }

    pub(crate) fn journal_delete(&self, txn: i64) -> Result<(), InstallError> {
        self.storage
            .connection()
            .execute("DELETE FROM install_journal WHERE txn_id = ?1", [txn])
            .map_err(InstallError::db("close journal"))?;
        Ok(())
    }

    pub(crate) fn installed_from(&self, record: &StoreRecord) -> InstalledPackage {
        let entry = self.paths.store_dir().join(&record.digest);
        InstalledPackage {
            digest: record.digest.clone(),
            kind: record.kind.clone(),
            id: record.package_id.clone(),
            version: record.version.clone(),
            source_kind: record.source_kind.clone(),
            source_locator: record.source_locator.clone(),
            archive_size: record.archive_size,
            path: entry.join(ROOT_DIR),
            archive_path: entry.join(ARCHIVE_NAME),
            installed_at: record.installed_at,
            origin: record.origin.clone(),
            registry: record.registry.clone(),
            git_commit: record.git_commit.clone(),
            local_path: record.local_path.clone(),
            signing: record.signing.clone(),
            retrieved_at: record.retrieved_at,
            pinned: false,
            updated_from: None,
        }
    }

    fn row_to_package(&self, row: &Row<'_>) -> glint_storage::rusqlite::Result<InstalledPackage> {
        let record = StoreRecord {
            digest: row.get(0)?,
            kind: row.get(1)?,
            package_id: row.get(2)?,
            version: row.get(3)?,
            archive_size: row.get::<_, i64>(4)?.try_into().unwrap_or(0),
            source_kind: row.get(5)?,
            source_locator: row.get(6)?,
            installed_at: row.get(7)?,
            origin: row.get(8)?,
            registry: row.get(9)?,
            git_commit: row.get(10)?,
            local_path: row.get(11)?,
            signing: row.get(12)?,
            retrieved_at: row.get(13)?,
        };
        Ok(InstalledPackage {
            pinned: row.get(14)?,
            updated_from: row.get(15)?,
            ..self.installed_from(&record)
        })
    }
}

const PACKAGE_COLUMNS: &str = "digest, kind, package_id, version, archive_size, source_kind, \
     source_locator, installed_at, origin, registry, git_commit, local_path, signing, retrieved_at, \
     pinned, (SELECT r.version FROM theme_updates u JOIN packages r ON r.digest = u.replaced_digest \
     JOIN install_locks l ON l.profile_id = u.profile_id AND l.digest = u.digest \
     WHERE u.digest = packages.digest ORDER BY u.updated_at DESC, u.rowid DESC LIMIT 1)";

pub(crate) fn insert_package(
    conn: &glint_storage::rusqlite::Connection,
    record: &StoreRecord,
) -> Result<(), InstallError> {
    conn.execute(
        "INSERT INTO packages (digest, kind, package_id, version, store_name, archive_size,
                               source_kind, source_locator, installed_at, origin, registry,
                               git_commit, local_path, signing, retrieved_at)
              VALUES (?1, ?2, ?3, ?4, ?1, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            record.digest,
            record.kind,
            record.package_id,
            record.version,
            i64::try_from(record.archive_size).unwrap_or(i64::MAX),
            record.source_kind,
            record.source_locator,
            record.installed_at,
            record.origin,
            record.registry,
            record.git_commit,
            record.local_path,
            record.signing,
            record.retrieved_at,
        ],
    )
    .map_err(InstallError::db("insert package"))?;
    Ok(())
}

fn dir_name(path: &Path) -> Result<String, InstallError> {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned)
        .ok_or_else(|| InstallError::CandidateOutsideStaging(path.to_path_buf()))
}

/// `<base>-<n>` that does not exist yet in `dir`.
pub(crate) fn unique_name(dir: &Path, base: &str) -> String {
    (0u32..)
        .map(|n| format!("{base}-{n}"))
        .find(|name| fs::symlink_metadata(dir.join(name)).is_err())
        .unwrap_or_else(|| base.to_owned())
}
