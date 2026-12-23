//! Glint-owned private staging directories.
//!
//! Every import gets a fresh, uniquely named directory under a caller-chosen
//! staging root. It holds the private copy of the archive and the extracted
//! tree, and is removed on drop unless the caller keeps it. The extracted
//! tree becomes immutable once it is complete (see the `seal` module).
//!
//! # Creation discipline (PKG-007)
//!
//! The staging root is opened once, and everything below it is created
//! relative to an open directory handle ([`cap_std::fs::Dir`]: `openat` on
//! Unix; on Windows `NtCreateFile` with a root handle, and handles that keep
//! their directory from being renamed or deleted). A path is never looked up
//! again from the top, so a link that another process puts in place of a
//! directory cannot redirect a write:
//!
//! - directories are created one component at a time from names that already
//!   passed [`crate::path::validate_entry_name`]; each is opened below its
//!   parent, and a symlink, junction or other reparse point is refused;
//! - files are created with `create_new`, so an existing file is never opened
//!   or truncated;
//! - the per-import directory gets a unique name, so it can never be a
//!   directory that was there before, and mode `0700` on Unix;
//! - when the package is complete, its path must still name the directory that
//!   was written ([`is_at`]).
//!
//! # Long paths
//!
//! One policy for staging and the store, the same on every system: a file's
//! full path may have at most [`MAX_PACKAGE_PATH_LEN`] bytes, else
//! `GLINT_PACKAGE_PATH_TOO_LONG` before anything is extracted. Up to there
//! long paths work, also beyond Windows' `MAX_PATH`, because the standard
//! library and `cap-std` use the verbatim form (`\\?\`).

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use cap_std::ambient_authority;
use cap_std::fs::{Dir, DirBuilder, Metadata, OpenOptions};

use crate::error::PackageError;
use crate::seal::remove_package_dir;

/// The longest full path a package's file may have in staging or in the
/// store, in bytes: a 200-byte data directory, the store's own directories and
/// the longest entry name [`PackageLimits`](crate::PackageLimits) allows.
pub const MAX_PACKAGE_PATH_LEN: usize = 520;

/// Refuse a package file whose full path below `root` would be longer than
/// [`MAX_PACKAGE_PATH_LEN`].
///
/// # Errors
///
/// [`PackageError::PathTooLong`].
pub fn check_path_len(root: &Path, entry: &str) -> Result<(), PackageError> {
    let length = root.as_os_str().len() + 1 + entry.len();
    if length > MAX_PACKAGE_PATH_LEN {
        return Err(PackageError::PathTooLong {
            root: root.to_path_buf(),
            name: entry.to_owned(),
            length,
            limit: MAX_PACKAGE_PATH_LEN,
        });
    }
    Ok(())
}

/// Name of the private archive copy inside a staging directory.
pub(crate) const SOURCE_COPY_NAME: &str = "source.glint";
/// Name of the extracted tree inside a staging directory.
pub(crate) const EXTRACTED_DIR_NAME: &str = "root";

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A private, uniquely named staging directory removed on drop unless kept.
#[derive(Debug)]
pub(crate) struct StagingDir {
    path: PathBuf,
    armed: bool,
}

impl StagingDir {
    /// Create a new unique directory in `root`, the open directory at
    /// `root_path`, and open it.
    pub(crate) fn create(root: &Dir, root_path: &Path) -> Result<(Self, Dir), PackageError> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        for _ in 0..16 {
            let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
            let name = format!("pkg-{}-{nanos:x}-{counter:04x}", std::process::id());
            let path = root_path.join(&name);
            match create_private_dir(root, &name) {
                Ok(()) => {
                    let staging = Self { path, armed: true };
                    let dir = open_dir(root, &name, staging.path())?;
                    return Ok((staging, dir));
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(source) => {
                    return Err(PackageError::Io {
                        context: "create staging directory",
                        source,
                    });
                }
            }
        }
        Err(PackageError::StagingConflict(root_path.to_path_buf()))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Stop removing the directory on drop. The caller now owns it.
    pub(crate) fn keep(&mut self) {
        self.armed = false;
    }
}

impl Drop for StagingDir {
    fn drop(&mut self) {
        if self.armed {
            let _ = remove_package_dir(&self.path);
        }
    }
}

/// Open the staging root. It must be a real directory that, on Unix, nobody
/// else can write to: another user who can plant files in a shared `/tmp`
/// directory could tamper with staged ones.
pub(crate) fn open_root(path: &Path) -> Result<Dir, PackageError> {
    let invalid = || PackageError::StagingRootInvalid(path.to_path_buf());
    let root = Dir::open_ambient_dir(path, ambient_authority()).map_err(|_| invalid())?;
    if !is_at(&root, path) {
        return Err(invalid());
    }
    #[cfg(unix)]
    {
        use cap_std::fs::PermissionsExt;
        let meta = root
            .dir_metadata()
            .map_err(PackageError::io("inspect staging root"))?;
        if meta.permissions().mode() & 0o022 != 0 {
            return Err(invalid());
        }
    }
    Ok(root)
}

/// Whether `path` names the open directory `dir` itself, not a link or
/// another directory. An open directory cannot be replaced on Windows, so
/// there only a link has to be ruled out.
pub(crate) fn is_at(dir: &Dir, path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let (Ok(open), Ok(named)) = (dir.dir_metadata(), fs::symlink_metadata(path)) else {
            return false;
        };
        named.is_dir()
            && named.dev() == cap_std::fs::MetadataExt::dev(&open)
            && named.ino() == cap_std::fs::MetadataExt::ino(&open)
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        is_real_dir(path)
    }
}

/// Create a fresh directory only its owner can use (never reusing an existing
/// one).
pub(crate) fn create_private_dir(parent: &Dir, name: &str) -> io::Result<()> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    {
        use cap_std::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    parent.create_dir_with(name, &builder)
}

/// Open the directory `name` of `parent`, which is at `path`. Anything else in
/// its place, a link included, is a conflict.
pub(crate) fn open_dir(parent: &Dir, name: &str, path: &Path) -> Result<Dir, PackageError> {
    let meta = parent.symlink_metadata(name);
    // Between the check and this call the directory may still be swapped for a
    // link; `open_dir` then refuses to leave `parent`.
    match meta.and_then(|meta| {
        if is_dir(&meta) {
            parent.open_dir(name).map(Some)
        } else {
            Ok(None)
        }
    }) {
        Ok(Some(dir)) => Ok(dir),
        Ok(None) => Err(PackageError::StagingConflict(path.to_path_buf())),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound
                    | io::ErrorKind::NotADirectory
                    | io::ErrorKind::PermissionDenied
            ) =>
        {
            Err(PackageError::StagingConflict(path.to_path_buf()))
        }
        Err(source) => Err(PackageError::Io {
            context: "open staged directory",
            source,
        }),
    }
}

/// True for a directory that is not a symlink, junction or other reparse
/// point.
pub(crate) fn is_dir(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use cap_std::fs::MetadataExt;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return false;
        }
    }
    meta.is_dir() && !meta.file_type().is_symlink()
}

/// True when `path` is a directory and not a symlink, junction or other
/// reparse point.
pub(crate) fn is_real_dir(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(meta) => meta.is_dir() && !meta.file_type().is_symlink() && !is_reparse_point(&meta),
        Err(_) => false,
    }
}

#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

#[cfg(windows)]
pub(crate) fn is_reparse_point(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
pub(crate) fn is_reparse_point(_meta: &fs::Metadata) -> bool {
    false
}

/// Ensure every directory of the validated relative path `dir` exists below
/// `base`, which is at `path`, creating one component at a time, and open the
/// last one.
pub(crate) fn ensure_dirs(base: &Dir, path: &Path, dir: &str) -> Result<Dir, PackageError> {
    let mut current = base
        .try_clone()
        .map_err(PackageError::io("open staged directory"))?;
    let mut path = path.to_path_buf();
    for component in dir.split('/').filter(|component| !component.is_empty()) {
        path.push(component);
        match current.create_dir(component) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(source) => {
                return Err(PackageError::Io {
                    context: "create staged directory",
                    source,
                });
            }
        }
        current = open_dir(&current, component, &path)?;
    }
    Ok(current)
}

/// Create a new file at the validated relative path `relative` below `base`,
/// which is at `path`.
pub(crate) fn create_file(base: &Dir, path: &Path, relative: &str) -> Result<File, PackageError> {
    let (parent, name) = relative.rsplit_once('/').unwrap_or(("", relative));
    ensure_dirs(base, path, parent)?
        .open_with(
            name,
            OpenOptions::new().read(true).write(true).create_new(true),
        )
        .map(cap_std::fs::File::into_std)
        .map_err(|source| {
            if source.kind() == io::ErrorKind::AlreadyExists {
                PackageError::StagingConflict(path.join(relative))
            } else {
                PackageError::Io {
                    context: "create staged file",
                    source,
                }
            }
        })
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    /// Put a link to the directory `target` at `link`: a symlink, or on
    /// Windows a junction, which needs no privilege.
    fn link_dir(target: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        {
            let status = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .stdout(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(status.success(), "mklink /J");
        }
    }

    struct Place {
        _temp: tempfile::TempDir,
        outside: PathBuf,
        root_path: PathBuf,
        root: Dir,
    }

    fn place() -> Place {
        let temp = tempfile::tempdir().unwrap();
        let outside = temp.path().join("outside");
        fs::create_dir(&outside).unwrap();
        let root_path = temp.path().join("staging");
        create_private_dir(
            &Dir::open_ambient_dir(temp.path(), ambient_authority()).unwrap(),
            "staging",
        )
        .unwrap();
        let root = open_root(&root_path).unwrap();
        Place {
            _temp: temp,
            outside,
            root_path,
            root,
        }
    }

    fn is_empty(dir: &Path) -> bool {
        fs::read_dir(dir).unwrap().next().is_none()
    }

    #[test]
    fn a_directory_swapped_for_a_link_is_refused_and_nothing_is_written_through_it() {
        let place = place();
        let (staging, dir) = StagingDir::create(&place.root, &place.root_path).unwrap();
        create_file(&dir, staging.path(), "assets/one.txt").unwrap();

        // Between two entries, `assets` becomes a link out of staging.
        let assets = staging.path().join("assets");
        fs::rename(&assets, staging.path().join("moved")).unwrap();
        link_dir(&place.outside, &assets);
        for entry in ["assets/two.txt", "assets/deeper/three.txt"] {
            let error = create_file(&dir, staging.path(), entry).unwrap_err();
            assert!(
                matches!(&error, PackageError::StagingConflict(path) if *path == assets),
                "{error}"
            );
        }
        assert!(ensure_dirs(&dir, staging.path(), "assets").is_err());
        // Also when the link appears after the check.
        assert!(dir.open_dir("assets").is_err());
        assert!(is_empty(&place.outside));

        // Cleaning up removes the link, not what it points to.
        fs::write(place.outside.join("keep.txt"), "mine").unwrap();
        drop(dir);
        let path = staging.path().to_path_buf();
        drop(staging);
        assert!(!path.exists());
        assert!(place.outside.join("keep.txt").exists());
    }

    /// Unix lets an open directory be renamed; what is written still goes to
    /// the open one, and the swap is noticed. Windows does not let it happen.
    #[test]
    fn a_swapped_staging_directory_never_receives_a_write() {
        let place = place();
        let (staging, dir) = StagingDir::create(&place.root, &place.root_path).unwrap();
        assert!(is_at(&dir, staging.path()));
        let moved = place.root_path.join("moved");
        if cfg!(windows) {
            assert!(fs::rename(staging.path(), &moved).is_err());
        } else {
            fs::rename(staging.path(), &moved).unwrap();
            link_dir(&place.outside, staging.path());
            let mut file = create_file(&dir, staging.path(), "one.txt").unwrap();
            file.write_all(b"1").unwrap();
            assert!(moved.join("one.txt").exists());
            assert!(!is_at(&dir, staging.path()));
        }
        assert!(is_empty(&place.outside));
    }

    #[test]
    fn a_staging_root_that_is_a_link_is_refused() {
        let place = place();
        let link = place.outside.join("link");
        link_dir(&place.root_path, &link);
        assert!(matches!(
            open_root(&link).unwrap_err(),
            PackageError::StagingRootInvalid(_)
        ));
    }
}
