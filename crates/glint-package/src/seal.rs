//! Making an extracted package tree immutable, and removing it again.
//!
//! [`seal_tree`] runs once extraction is complete. After it, creating,
//! changing, renaming or deleting anything inside the tree fails with
//! "permission denied" for every process that does not first change the
//! tree's permissions:
//!
//! - **Unix:** directories get mode `0555` and files `0444`.
//! - **Windows:** files get the read-only attribute, and the root of the tree
//!   gets one inheritable *deny* entry for `Everyone` that covers adding,
//!   changing and deleting. The attribute alone protects neither directories
//!   nor files (a read-only file can still be deleted or replaced), so the
//!   access control entry is what makes the directories immutable. It is set
//!   with `icacls`, which ships with every supported Windows version: the
//!   crate forbids `unsafe` and may not bind to an OS API
//!   (`scripts/check-crate-boundaries.py`, R3). Not every volume enforces
//!   access control lists, so the result is checked by attempting the
//!   denied operations, and staging fails if any of them is allowed.
//!
//! The directory around the tree (the store entry with the archive copy and the
//! install record) gets the same treatment from [`seal_entry`] once the
//! installer has put it in its final place; a sealed directory cannot be moved
//! to another parent, so that is a step of its own.
//!
//! This guards against accidental and third-party changes. The owner of the
//! files can always lift the seal, which is what [`unseal_package_dir`] does.

use std::fs;
use std::io;
use std::path::Path;

use crate::staging::is_reparse_point;
#[cfg(windows)]
use crate::staging::{EXTRACTED_DIR_NAME, is_real_dir};

/// Make the whole tree at `root` immutable (see the module docs). Links are
/// never followed; one inside the tree is an error.
pub(crate) fn seal_tree(root: &Path) -> io::Result<()> {
    make_read_only(root)?;
    #[cfg(windows)]
    {
        windows::deny_changes(root)?;
        windows::check_sealed(root)?;
    }
    Ok(())
}

/// Mark one regular file read-only.
pub(crate) fn seal_file(path: &Path) -> io::Result<()> {
    set_read_only(path, &fs::symlink_metadata(path)?, true)
}

/// Make a store entry itself immutable: nothing can be added to, renamed in or
/// deleted from `dir`. Its package tree must still have the seal the reader
/// gave it, and its other files are read-only already; this does not seal a
/// tree that [`unseal_package_dir`] opened.
///
/// # Errors
///
/// An I/O error, also when the volume does not enforce the seal (Windows).
pub fn seal_entry(dir: &Path) -> io::Result<()> {
    let meta = real_dir_metadata(dir)?;
    set_read_only(dir, &meta, true)?;
    #[cfg(windows)]
    {
        windows::deny_changes(dir)?;
        windows::check_sealed(dir)?;
    }
    Ok(())
}

/// Lift what [`seal_entry`] did, so the entry can be moved. The package tree
/// inside stays sealed.
///
/// # Errors
///
/// An I/O error, `NotFound` for a missing directory included.
pub fn unseal_entry(dir: &Path) -> io::Result<()> {
    let meta = real_dir_metadata(dir)?;
    #[cfg(windows)]
    windows::allow_changes(dir)?;
    set_read_only(dir, &meta, false)
}

/// Make a staging directory or store entry writable again, its package tree
/// included. Links are never followed.
///
/// # Errors
///
/// An I/O error, `NotFound` for a missing directory included.
pub fn unseal_package_dir(dir: &Path) -> io::Result<()> {
    unseal_entry(dir)?;
    #[cfg(windows)]
    if is_real_dir(&dir.join(EXTRACTED_DIR_NAME)) {
        windows::allow_changes(&dir.join(EXTRACTED_DIR_NAME))?;
    }
    make_writable(dir);
    Ok(())
}

/// Remove a staging directory, or a store entry that was moved out of
/// staging, together with its sealed package tree.
///
/// The seal is lifted first. Links are removed, never followed. A missing
/// directory is not an error.
///
/// # Errors
///
/// The first I/O error; part of the directory may remain.
pub fn remove_package_dir(dir: &Path) -> io::Result<()> {
    let meta = match fs::symlink_metadata(dir) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if !meta.is_dir() || is_reparse_point(&meta) {
        make_writable(dir);
        return fs::remove_file(dir);
    }
    unseal_package_dir(dir)?;
    fs::remove_dir_all(dir)
}

fn real_dir_metadata(dir: &Path) -> io::Result<fs::Metadata> {
    let meta = fs::symlink_metadata(dir)?;
    if !meta.is_dir() || is_reparse_point(&meta) {
        return Err(io::Error::other("not a real directory"));
    }
    Ok(meta)
}

fn make_read_only(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || is_reparse_point(&meta) {
        return Err(io::Error::other("link inside staging"));
    }
    if meta.is_dir() {
        for entry in fs::read_dir(path)? {
            make_read_only(&entry?.path())?;
        }
    }
    set_read_only(path, &meta, true)
}

/// Best effort: what stays read-only makes the removal itself fail.
fn make_writable(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.file_type().is_symlink() || is_reparse_point(&meta) {
        return;
    }
    let _ = set_read_only(path, &meta, false);
    if meta.is_dir()
        && let Ok(entries) = fs::read_dir(path)
    {
        for entry in entries.flatten() {
            make_writable(&entry.path());
        }
    }
}

#[cfg_attr(windows, allow(clippy::permissions_set_readonly_false))]
fn set_read_only(path: &Path, meta: &fs::Metadata, read_only: bool) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = match (meta.is_dir(), read_only) {
            (true, true) => 0o555,
            (true, false) => 0o700,
            (false, true) => 0o444,
            (false, false) => 0o600,
        };
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
    }
    #[cfg(not(unix))]
    {
        // Windows: the attribute means nothing on a directory. Clearing it is
        // not "world writable" (ACLs are unchanged), so the lint is moot.
        if meta.is_dir() {
            return Ok(());
        }
        let mut permissions = meta.permissions();
        permissions.set_readonly(read_only);
        fs::set_permissions(path, permissions)
    }
}

#[cfg(windows)]
mod windows {
    use std::fs::{self, File, OpenOptions};
    use std::io;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::{Command, Stdio};

    /// The well-known SID of `Everyone`; the name is localized, the SID is not.
    const EVERYONE: &str = "*S-1-1-0";
    /// Inherited by files and directories: write data / add file, append data
    /// / add subdirectory, write extended and basic attributes, delete child,
    /// delete.
    const DENIED: &str = "*S-1-1-0:(OI)(CI)(WD,AD,WEA,WA,DC,DE)";

    /// Deny every change to `root` and, by inheritance, to all of its content.
    pub(super) fn deny_changes(root: &Path) -> io::Result<()> {
        icacls(root, &["/deny", DENIED])
    }

    /// Remove the entry added by [`deny_changes`]; a no-op without one.
    pub(super) fn allow_changes(root: &Path) -> io::Result<()> {
        icacls(root, &["/remove:d", EVERYONE])
    }

    fn icacls(root: &Path, args: &[&str]) -> io::Result<()> {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let system_root = std::env::var_os("SystemRoot")
            .ok_or_else(|| io::Error::other("SystemRoot is not set, cannot find icacls"))?;
        let output = Command::new(Path::new(&system_root).join(r"System32\icacls.exe"))
            // The verbatim form (`\\?\C:\...`): entries may exceed MAX_PATH.
            .arg(fs::canonicalize(root)?)
            .args(args)
            .arg("/Q")
            .stdin(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .output()?;
        if output.status.success() {
            return Ok(());
        }
        Err(io::Error::other(format!(
            "icacls {} failed ({}): {}",
            args[0],
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }

    /// Attempt what the seal must refuse: adding a file to each directory and
    /// opening each file for deletion (which deletes nothing).
    pub(super) fn check_sealed(path: &Path) -> io::Result<()> {
        const DELETE: u32 = 0x0001_0000;
        if fs::symlink_metadata(path)?.is_dir() {
            let probe = path.join(".glint-seal-check");
            let added = OpenOptions::new().write(true).create_new(true).open(&probe);
            if added.is_ok() {
                drop(added);
                let _ = fs::remove_file(&probe);
                return Err(not_sealed(path));
            }
            expect_denied(path, added)?;
            for entry in fs::read_dir(path)? {
                check_sealed(&entry?.path())?;
            }
            Ok(())
        } else {
            expect_denied(path, OpenOptions::new().access_mode(DELETE).open(path))
        }
    }

    fn expect_denied(path: &Path, result: io::Result<File>) -> io::Result<()> {
        match result {
            Ok(_) => Err(not_sealed(path)),
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn not_sealed(path: &Path) -> io::Error {
        io::Error::other(format!(
            "{} can still be changed; the volume does not enforce access control",
            path.display()
        ))
    }
}
