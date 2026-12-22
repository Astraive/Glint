//! `Installer::export` (PKG-005): write an installed release back out as a
//! `.glint` archive without private data.
//!
//! # What goes in
//!
//! The archive the release was installed from, byte for byte. A release is
//! identified by the digest of its archive (ADR 0006), so an export with any
//! other bytes would be another release: importing it again would be a digest
//! conflict instead of a no-op. This holds for every archive the reader
//! accepts, whichever ZIP tool wrote it.
//!
//! # What stays out
//!
//! Everything Glint added locally is kept beside that archive and is never
//! read: the provenance record (`install.record`: source path, retrieval and
//! install times, origin), the state database (profiles, capability grants,
//! install locks, journals), the active-theme record, staging and cache. The
//! exported bytes therefore contain no user path, user name, credential or
//! token that the package did not already contain when it was imported.
//!
//! The archive itself has no place for free text: the reader refuses archive
//! and entry comments and unknown extra fields, and `glint-package`'s own
//! packer writes no timestamps, owners or paths. An archive from another ZIP
//! tool keeps the entry timestamps and numeric owner IDs it was published
//! with.
//!
//! The copy is verified before it is moved into place: it must hash to the
//! release's content address and pass the strict reader with the recorded
//! package ID and version.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use glint_package::{PackageLimits, inspect_archive_in};
use sha2::{Digest, Sha256};

use crate::error::InstallError;
use crate::fsutil;
use crate::install::Installer;

static EXPORT_COUNTER: AtomicU64 = AtomicU64::new(0);

/// The result of [`Installer::export`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExportedPackage {
    /// Manifest `id`.
    pub id: String,
    /// Manifest `version`.
    pub version: String,
    /// Lowercase hex SHA-256 of the exported archive, which is the installed
    /// release's content address.
    pub digest: String,
    /// Exported archive size in bytes.
    pub size: u64,
    /// Number of files in the exported archive.
    pub files: usize,
    /// Where the archive was written.
    pub path: PathBuf,
}

impl Installer {
    /// Export the installed release `digest` to the archive `dest`,
    /// replacing an existing file. See the [module docs](self) for what is
    /// and is not included.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::NotInstalled`](crate::ErrorCode::NotInstalled),
    /// [`ErrorCode::StoreCorrupt`](crate::ErrorCode::StoreCorrupt) when the
    /// stored archive is missing or no longer matches its digest or record,
    /// [`ErrorCode::ExportFailed`](crate::ErrorCode::ExportFailed) when it
    /// does not read back (see [`InstallError::package_error`]), and I/O
    /// errors. On every error `dest` is left untouched and no temporary file
    /// remains.
    pub fn export(&self, digest: &str, dest: &Path) -> Result<ExportedPackage, InstallError> {
        let package = self
            .package(digest)?
            .ok_or_else(|| InstallError::NotInstalled(digest.to_owned()))?;
        let file_name = dest
            .file_name()
            .ok_or_else(|| InstallError::ExportDestinationInvalid(dest.to_path_buf()))?;
        let parent = match dest.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        if fs::metadata(dest).is_ok_and(|meta| meta.is_dir()) {
            return Err(InstallError::ExportDestinationInvalid(dest.to_path_buf()));
        }
        let temp = parent.join(format!(
            ".{}.export-{}-{}",
            file_name.to_string_lossy(),
            std::process::id(),
            EXPORT_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let result = self.copy_verified(&package, &temp).and_then(|copied| {
            fs::rename(&temp, dest).map_err(InstallError::io("move export into place", dest))?;
            Ok(copied)
        });
        match result {
            Ok((size, files)) => Ok(ExportedPackage {
                id: package.id,
                version: package.version,
                digest: package.digest,
                size,
                files,
                path: dest.to_path_buf(),
            }),
            Err(error) => {
                let _ = fs::remove_file(&temp);
                Err(error)
            }
        }
    }

    /// Copy the stored archive to `temp` while hashing it, then read it back
    /// through the strict reader. Returns its size and file count.
    fn copy_verified(
        &self,
        package: &crate::InstalledPackage,
        temp: &Path,
    ) -> Result<(u64, usize), InstallError> {
        let corrupt = |reason| InstallError::StoreCorrupt {
            digest: package.digest.clone(),
            reason,
        };
        let mut stored = match File::open(&package.archive_path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(corrupt("the stored archive is missing"));
            }
            Err(error) => {
                return Err(InstallError::io(
                    "open stored archive",
                    &package.archive_path,
                )(error));
            }
        };
        let (digest, size) =
            copy_hashed(&mut stored, temp).map_err(InstallError::io("write export", temp))?;
        if digest != package.digest {
            return Err(corrupt("the stored archive no longer matches its digest"));
        }
        // `candidate` removes its staging copy when dropped.
        let candidate = inspect_archive_in(temp, &PackageLimits::default(), &self.staging_root())
            .map_err(InstallError::Export)?;
        if candidate.manifest.id != package.id
            || candidate.manifest.version.to_string() != package.version
        {
            return Err(corrupt(
                "the stored manifest does not match the installed record",
            ));
        }
        Ok((size, candidate.files.len()))
    }
}

/// Copy `from` into the new file `to`, flushed; returns digest and size.
fn copy_hashed(from: &mut File, to: &Path) -> io::Result<(String, u64)> {
    let mut out = File::create_new(to)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut size = 0;
    loop {
        let n = from.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        out.write_all(&buffer[..n])?;
        size += n as u64;
    }
    out.sync_all()?;
    Ok((fsutil::to_hex(&hasher.finalize()), size))
}
