//! A disk that fills up while a package is staged (PKG-007), on a real, tiny
//! file system. CI mounts a 256 KiB tmpfs on Linux and runs this test with
//! `GLINT_TEST_TINY_DISK=<its mount point>` and `-- --ignored`.

mod support;

use std::fs;
use std::path::PathBuf;

use glint_installer::InstallerFailure;
use glint_package::{ErrorCode, PackageLimits, inspect_archive_in, pack_directory};
use support::write_theme;

/// Bytes that do not compress.
fn noise(len: usize) -> Vec<u8> {
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.to_le_bytes()[0]
        })
        .collect()
}

#[test]
#[ignore = "needs a small file system of its own, see above"]
fn a_full_disk_has_its_own_class_and_leaves_nothing_behind() {
    let root = PathBuf::from(std::env::var_os("GLINT_TEST_TINY_DISK").expect("the tiny disk"));
    let sources = tempfile::tempdir().unwrap();
    // The archive copy alone is too large; the copy fits, its content does not.
    for (name, content) in [
        ("copy", noise(400 * 1024)),
        ("content", b"glint ".repeat(100 * 1024)),
    ] {
        let theme = sources.path().join(name);
        write_theme(&theme, "dev.example.midnight", "1.0.0");
        fs::write(theme.join("large.dat"), content).unwrap();
        let archive = sources.path().join(format!("{name}.glint"));
        let size = pack_directory(&theme, &archive).unwrap().size;
        assert_eq!(size > 256 * 1024, name == "copy", "{name}: {size} bytes");

        let error = inspect_archive_in(&archive, &PackageLimits::default(), &root).unwrap_err();
        println!("{name}: {error}");
        assert_eq!(error.code(), ErrorCode::Io, "{name}: {error}");
        assert_eq!(
            InstallerFailure::of_package(&error),
            Some(InstallerFailure::FilesystemFull),
            "{name}: {error}"
        );
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0, "{name}");
    }
}
