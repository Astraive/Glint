//! `Installer::recover_pending` (INS-003): finish or roll back interrupted
//! installs and removals, clean staging and trash, and rebuild the package
//! index from the store after database recovery.

use std::fs;
use std::path::{Path, PathBuf};

use glint_package::{remove_package_dir, seal_entry, unseal_entry};
use glint_storage::rusqlite::OptionalExtension;
use glint_storage::validate_digest;

use crate::error::InstallError;
use crate::fsutil;
use crate::install::{ARCHIVE_NAME, Installer, ROOT_DIR, insert_package};
use crate::record::StoreRecord;
use crate::rollback::PendingApply;

/// What [`Installer::recover_pending`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct RecoveryReport {
    /// Interrupted installs rolled back (digests): the entry was removed
    /// from the store and the previous state kept.
    pub rolled_back_installs: Vec<String>,
    /// Installs whose commit had landed; only the journal row was stale.
    pub completed_installs: Vec<String>,
    /// Interrupted removals undone (the package is installed again).
    pub restored_removals: Vec<String>,
    /// Removals whose commit had landed; the trash entry was deleted.
    pub completed_removals: Vec<String>,
    /// Store entries re-added to the index after verifying their digest
    /// (after the database was recreated).
    pub reindexed: Vec<String>,
    /// Store entries that failed verification and were deleted.
    pub discarded: Vec<PathBuf>,
    /// After the database was set aside for another build
    /// ([`Installer::open_for_safe_mode`](crate::Installer::open_for_safe_mode)):
    /// store and trash entries that only the old database can explain, moved
    /// next to it instead of being deleted.
    pub set_aside: Vec<PathBuf>,
    /// Indexed packages whose store entry is missing (left in the index and
    /// reported; reinstall to repair).
    pub missing_entries: Vec<String>,
    /// Leftover staging directories removed.
    pub cleaned_staging: usize,
    /// Leftover trash entries removed.
    pub cleaned_trash: usize,
    /// Whether the database itself was recovered from corruption on open.
    pub database_recovered: bool,
    /// Copies kept of a `profile.json` the user had changed, when the files
    /// of an earlier activation were written now (`<profile>/<file>`).
    pub kept_profile_files: Vec<String>,
    /// An interrupted apply found in the journal (INS-005). The previous
    /// theme is still active; call
    /// [`Installer::recover_apply`](crate::Installer::recover_apply) with the
    /// native adapters to restore the settings it may have changed.
    pub pending_apply: Option<PendingApply>,
}

impl RecoveryReport {
    /// True when nothing needed recovering.
    pub fn is_clean(&self) -> bool {
        *self == RecoveryReport::default()
    }
}

struct JournalRow {
    txn: i64,
    operation: String,
    digest: String,
    staging_name: Option<String>,
    trash_name: Option<String>,
}

impl Installer {
    /// Bring the store, staging and trash back to a state consistent with
    /// the database. Runs automatically in [`Installer::open`]; safe to run
    /// again at any time the installer is idle.
    ///
    /// - An `install` journal row whose package row is missing is rolled
    ///   back: the store entry it created and its staging directory are
    ///   deleted. If the package row exists, the commit landed (or the
    ///   install was repairing the entry) and only the row and the staging
    ///   directory are cleared.
    /// - A `remove` journal row whose package row still exists is undone by
    ///   moving the entry back from the trash; otherwise the trash entry is
    ///   deleted.
    /// - Every remaining staging and trash entry is deleted.
    /// - Store entries without a package row (only possible after the
    ///   database was recreated) are re-indexed if their archive hashes to
    ///   their name and their record agrees; otherwise deleted.
    ///
    /// When the database was set aside because this build cannot use it,
    /// nothing in the store or trash is deleted: a newer Glint may have
    /// written what this one cannot read. Those entries move next to the old
    /// database ([`RecoveryReport::set_aside`]).
    ///
    /// # Errors
    ///
    /// Storage or I/O errors; recovery stops at the first and can be re-run.
    pub fn recover_pending(&mut self) -> Result<RecoveryReport, InstallError> {
        let mut report = RecoveryReport {
            database_recovered: self.storage.recovery().is_some(),
            ..RecoveryReport::default()
        };
        for row in self.journal_rows()? {
            let installed = self.is_indexed(&row.digest)?;
            match row.operation.as_str() {
                "install" => {
                    if let Some(name) = &row.staging_name {
                        self.remove_owned(self.paths.staging_dir().join(name))?;
                    }
                    if installed {
                        self.seal_again(&row.digest);
                        report.completed_installs.push(row.digest.clone());
                    } else {
                        self.remove_owned(self.paths.store_dir().join(&row.digest))?;
                        report.rolled_back_installs.push(row.digest.clone());
                    }
                }
                _ => {
                    let trash = row
                        .trash_name
                        .as_ref()
                        .map(|name| self.paths.trash_dir().join(name));
                    let entry = self.paths.store_dir().join(&row.digest);
                    if installed {
                        if let Some(trash) = &trash
                            && trash.exists()
                            && !entry.exists()
                        {
                            fs::rename(trash, &entry)
                                .map_err(InstallError::io("restore removed package", &entry))?;
                        }
                        self.seal_again(&row.digest);
                        report.restored_removals.push(row.digest.clone());
                    } else {
                        if let Some(trash) = trash {
                            self.remove_owned(trash)?;
                        }
                        report.completed_removals.push(row.digest.clone());
                    }
                }
            }
            self.journal_delete(row.txn)?;
        }

        report.cleaned_staging = self.empty_dir(self.paths.staging_dir())?;
        if let Some(database) = self.database_set_aside() {
            for path in self.entries(self.paths.trash_dir())? {
                let kept = self.set_aside_entry(&database, "trash", &path)?;
                report.set_aside.push(kept);
            }
        } else {
            report.cleaned_trash = self.empty_dir(self.paths.trash_dir())?;
        }
        self.reconcile_store(&mut report)?;
        report.pending_apply = self.pending_apply()?;
        Ok(report)
    }

    fn journal_rows(&self) -> Result<Vec<JournalRow>, InstallError> {
        let conn = self.storage.connection();
        let mut stmt = conn
            .prepare(
                "SELECT txn_id, operation, digest, staging_name, trash_name
                   FROM install_journal ORDER BY txn_id",
            )
            .map_err(InstallError::db("read journal"))?;
        let rows = stmt
            .query_map([], |row| {
                Ok(JournalRow {
                    txn: row.get(0)?,
                    operation: row.get(1)?,
                    digest: row.get(2)?,
                    staging_name: row.get(3)?,
                    trash_name: row.get(4)?,
                })
            })
            .map_err(InstallError::db("read journal"))?;
        let rows = rows
            .collect::<Result<Vec<_>, _>>()
            .map_err(InstallError::db("read journal"))?;
        // Names come from our own database, but are still only ever joined
        // as single components under Glint-owned directories.
        Ok(rows
            .into_iter()
            .map(|mut row| {
                row.staging_name = row.staging_name.filter(|n| is_plain_name(n));
                row.trash_name = row.trash_name.filter(|n| is_plain_name(n));
                row
            })
            .collect())
    }

    fn is_indexed(&self, digest: &str) -> Result<bool, InstallError> {
        Ok(self
            .storage
            .connection()
            .query_row("SELECT 1 FROM packages WHERE digest = ?1", [digest], |_| {
                Ok(())
            })
            .optional()
            .map_err(InstallError::db("check package"))?
            .is_some())
    }

    /// Seal an entry that an interrupted repair or removal may have left
    /// open. Best effort: an entry that is missing or cannot be sealed is
    /// found by [`Installer::verify`] when it is used, and must not keep the
    /// installer, and with it safe mode, from opening.
    fn seal_again(&self, digest: &str) {
        let _ = seal_entry(&self.paths.store_dir().join(digest));
    }

    /// Delete a Glint-owned path after checking it lies inside the roots.
    fn remove_owned(&self, path: PathBuf) -> Result<(), InstallError> {
        self.paths.check_within(&path)?;
        remove_package_dir(&path).map_err(InstallError::io("remove leftover", &path))
    }

    /// Delete every entry in a Glint-owned directory; returns how many.
    fn empty_dir(&self, dir: PathBuf) -> Result<usize, InstallError> {
        let entries = self.entries(dir)?;
        for path in &entries {
            self.remove_owned(path.clone())?;
        }
        Ok(entries.len())
    }

    /// The paths in a Glint-owned directory, sorted; none if it is missing.
    fn entries(&self, dir: PathBuf) -> Result<Vec<PathBuf>, InstallError> {
        let failed = || InstallError::io("list leftovers", &dir);
        let listed = match fs::read_dir(&dir) {
            Ok(listed) => listed,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => return Err(failed()(source)),
        };
        let mut paths = Vec::new();
        for entry in listed {
            paths.push(entry.map_err(failed())?.path());
        }
        paths.sort();
        Ok(paths)
    }

    /// Where the old database is, when this build could not use it.
    fn database_set_aside(&self) -> Option<PathBuf> {
        let recovery = self.storage.recovery()?;
        recovery.set_aside.then(|| recovery.quarantined.clone())
    }

    /// Move a store or trash entry into `<old database>-files/<kind>/`.
    fn set_aside_entry(
        &self,
        database: &Path,
        kind: &str,
        path: &Path,
    ) -> Result<PathBuf, InstallError> {
        let mut dir = database.as_os_str().to_owned();
        dir.push("-files");
        let dir = PathBuf::from(dir).join(kind);
        fs::create_dir_all(&dir).map_err(InstallError::io("set entry aside", &dir))?;
        let kept = dir.join(path.file_name().unwrap_or_default());
        self.paths.check_within(&kept)?;
        // A sealed directory cannot be moved.
        let _ = unseal_entry(path);
        fs::rename(path, &kept).map_err(InstallError::io("set entry aside", path))?;
        Ok(kept)
    }

    fn reconcile_store(&mut self, report: &mut RecoveryReport) -> Result<(), InstallError> {
        let database = self.database_set_aside();
        for path in self.entries(self.paths.store_dir())? {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if validate_digest(name).is_ok() && self.is_indexed(name)? {
                continue;
            }
            match (verify_entry(&path, name), &database) {
                (Some(record), _) => {
                    insert_package(self.storage.connection(), &record)?;
                    report.reindexed.push(record.digest);
                }
                (None, Some(database)) => {
                    let kept = self.set_aside_entry(database, "store", &path)?;
                    report.set_aside.push(kept);
                }
                (None, None) => {
                    self.remove_owned(path.clone())?;
                    report.discarded.push(path);
                }
            }
        }
        for package in self.installed()? {
            if !glint_storage::is_real_dir(&self.paths.store_dir().join(&package.digest)) {
                report.missing_entries.push(package.digest);
            }
        }
        Ok(())
    }
}

/// A store entry is trusted for re-indexing only if its name is a digest,
/// its archive hashes to that digest, its record names the same digest and
/// its extracted tree is a real directory.
fn verify_entry(path: &Path, name: &str) -> Option<StoreRecord> {
    validate_digest(name).ok()?;
    if !glint_storage::is_real_dir(path) || !glint_storage::is_real_dir(&path.join(ROOT_DIR)) {
        return None;
    }
    let record = StoreRecord::read(path)?;
    if record.digest != name {
        return None;
    }
    let actual = fsutil::sha256_file(&path.join(ARCHIVE_NAME)).ok()?;
    (actual == name).then_some(record)
}

fn is_plain_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':'])
}
