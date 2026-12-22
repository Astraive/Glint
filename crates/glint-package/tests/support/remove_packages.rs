//! Lets a test's temporary Glint home be deleted. Installed packages are
//! sealed, and a `TempDir` silently leaves behind what it cannot delete. Also
//! included by the suites of the crates that install packages.

#![allow(dead_code)]

use std::path::Path;

/// Remove every package under `data`, Glint's data directory. Best effort:
/// it runs while a test ends, maybe because it failed.
pub fn remove_packages(data: &Path) {
    for dir in ["store", "staging", "trash"] {
        for entry in std::fs::read_dir(data.join(dir)).into_iter().flatten() {
            let _ = entry.and_then(|entry| glint_package::remove_package_dir(&entry.path()));
        }
    }
}
