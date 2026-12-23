//! The object cache (SRC-006): one directory and one lock file per repository.

use std::fs::{self, File, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use sha1_checked::{CollisionResult, Digest as _, Sha1};
use sha2::{Digest as _, Sha256};

use super::pack::MAX_OBJECT_BYTES;
use super::{Kind, Oid, protocol};
use crate::{SourceError, to_hex};

/// All repositories together are kept below this size.
const MAX_CACHE_BYTES: u64 = 512 * 1024 * 1024;
/// A repository that nobody asked for in this time is removed.
const MAX_UNUSED: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// The directory with every repository's objects.
#[derive(Debug, Clone)]
pub(super) struct Cache {
    root: PathBuf,
}

/// The objects of one repository, for as long as its lock is held.
#[derive(Debug)]
pub(super) struct Store {
    dir: PathBuf,
    _lock: File,
}

impl Cache {
    pub(super) fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// The objects of the repository `url`. Waits while another process uses
    /// them; the system frees the lock of one that was killed.
    pub(super) fn open(&self, url: &str) -> Result<Store, SourceError> {
        let io = |source| SourceError::Io {
            context: "open the Git cache",
            source,
        };
        let key = to_hex(&Sha256::digest(url.as_bytes()));
        let dir = self.root.join(&key);
        fs::create_dir_all(&dir).map_err(io)?;
        let lock = lock_file(&dir).map_err(io)?;
        lock.lock().map_err(io)?;
        // `evict` may have removed it while this waited, and goes by the time
        // of the last use.
        fs::create_dir_all(&dir).map_err(io)?;
        lock.set_modified(SystemTime::now()).map_err(io)?;
        Ok(Store { dir, _lock: lock })
    }

    /// Remove what was not used for long, and the longest unused repositories
    /// while there is too much. One that is in use stays. Failures do not
    /// matter: the next call tries again.
    pub(super) fn evict(&self) {
        self.evict_beyond(MAX_CACHE_BYTES, MAX_UNUSED);
    }

    fn evict_beyond(&self, max_bytes: u64, max_unused: Duration) {
        let mut known: Vec<(SystemTime, PathBuf, u64)> = fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .map(|dir| {
                let used = fs::metadata(lock_path(&dir))
                    .and_then(|metadata| metadata.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                let size = size_of(&dir);
                (used, dir, size)
            })
            .collect();
        known.sort();
        let mut total: u64 = known.iter().map(|(_, _, size)| size).sum();
        for (used, dir, size) in known {
            let old = used.elapsed().is_ok_and(|unused| unused > max_unused);
            if !old && total <= max_bytes {
                break;
            }
            let Ok(lock) = lock_file(&dir) else { continue };
            match lock.try_lock() {
                Ok(()) => {
                    if fs::remove_dir_all(&dir).is_ok() {
                        total -= size;
                    }
                }
                Err(TryLockError::WouldBlock | TryLockError::Error(_)) => {}
            }
        }
    }
}

/// Beside the directory, so that it outlives it: a lock file that is removed
/// and made again would be two locks.
fn lock_path(dir: &Path) -> PathBuf {
    dir.with_extension("lock")
}

fn lock_file(dir: &Path) -> io::Result<File> {
    File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_path(dir))
}

fn size_of(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.metadata().ok())
        .map(|metadata| metadata.len())
        .sum()
}

impl Store {
    fn path(&self, id: Oid) -> PathBuf {
        self.dir.join(id.to_string())
    }

    /// The object, if it is cached and what its ID says. A damaged one is
    /// removed, so that it is downloaded again.
    pub(super) fn read(&self, id: Oid) -> Option<(Kind, Vec<u8>)> {
        let path = self.path(id);
        let mut bytes = Vec::new();
        File::open(&path)
            .ok()?
            .take(MAX_OBJECT_BYTES + 64)
            .read_to_end(&mut bytes)
            .ok()?;
        let parsed = (|| {
            if hash(&[&bytes]).ok()? != id {
                return None;
            }
            let end = bytes.iter().position(|byte| *byte == 0)?;
            let header = std::str::from_utf8(&bytes[..end]).ok()?;
            let (name, _) = header.split_once(' ')?;
            let kind = Kind::ALL.into_iter().find(|kind| kind.as_str() == name)?;
            Some((kind, end + 1))
        })();
        let Some((kind, start)) = parsed else {
            let _ = fs::remove_file(path);
            return None;
        };
        bytes.drain(..start);
        Some((kind, bytes))
    }

    /// Keep an object, and say what its ID is.
    pub(super) fn write(&self, kind: Kind, content: &[u8]) -> Result<Oid, SourceError> {
        let io = |source| SourceError::Io {
            context: "write to the Git cache",
            source,
        };
        let header = format!("{} {}\0", kind.as_str(), content.len());
        let id = hash(&[header.as_bytes(), content])?;
        let path = self.path(id);
        // Written beside its place and moved there: whoever is killed in
        // between leaves no half object.
        let mut file = tempfile::Builder::new()
            .prefix("new-")
            .tempfile_in(&self.dir)
            .map_err(io)?;
        file.write_all(header.as_bytes()).map_err(io)?;
        file.write_all(content).map_err(io)?;
        file.persist(path).map_err(|error| io(error.error))?;
        Ok(id)
    }
}

/// The object ID of `parts` together. SHA-1 can be forged, so content that
/// shows the marks of a known attack is refused, as Git does.
fn hash(parts: &[&[u8]]) -> Result<Oid, SourceError> {
    let mut hash = Sha1::new();
    for part in parts {
        hash.update(part);
    }
    match hash.try_finalize() {
        CollisionResult::Ok(id) => Ok(Oid(id.into())),
        _ => Err(protocol("an object is made to collide with another one")),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use super::{Cache, Kind};

    const HOUR: Duration = Duration::from_secs(3600);

    #[test]
    fn an_object_has_the_id_that_git_gives_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = Cache::new(dir.path().into()).open("https://a.example/r.git");
        let store = store.unwrap();
        let id = store.write(Kind::Blob, b"hello\n").unwrap();
        // `printf 'hello\n' | git hash-object --stdin`
        assert_eq!(id.to_string(), "ce013625030ba8dba906f756967f9e9ca394464a");
        assert_eq!(store.read(id), Some((Kind::Blob, b"hello\n".to_vec())));

        // Damaged: gone, not wrong.
        fs::write(store.path(id), "blob 6\0jello\n").unwrap();
        assert_eq!(store.read(id), None);
        assert!(!store.path(id).exists());
    }

    #[test]
    fn unused_and_surplus_repositories_are_removed_but_none_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path().into());
        let fill = |url: &str| {
            let store = cache.open(url).unwrap();
            store.write(Kind::Blob, &[7; 1000]).unwrap();
            // File times are coarse on some systems.
            std::thread::sleep(Duration::from_millis(20));
            store
        };
        let first = fill("https://a.example/1.git");
        let (first, in_use) = (first.dir.clone(), first);
        let second = fill("https://a.example/2.git").dir.clone();
        let third = fill("https://a.example/3.git").dir.clone();

        cache.evict_beyond(10_000, HOUR);
        assert!(first.is_dir() && second.is_dir() && third.is_dir());

        // Room for two: the oldest is in use, so the next one goes.
        cache.evict_beyond(2_500, HOUR);
        assert!(first.is_dir() && !second.is_dir() && third.is_dir());

        drop(in_use);
        cache.evict_beyond(10_000, Duration::ZERO);
        assert!(!first.is_dir() && !third.is_dir());
        // What was removed can be filled again.
        assert!(fill("https://a.example/1.git").dir.is_dir());
    }
}
