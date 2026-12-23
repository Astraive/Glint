//! The long-path policy (PKG-007): a file's full path in the store may have
//! `MAX_PACKAGE_PATH_LEN` bytes and no more, on every system. On Windows that is
//! well beyond `MAX_PATH`.
//!
//! Run with `cargo test -p glint-installer --test long_paths`.

mod support;

use std::fs;

use glint_installer::{ErrorCode, InstallError, InstallOptions, InstallerFailure};
use glint_package::{ErrorCode as PackageCode, MAX_PACKAGE_PATH_LEN, pack_directory};
use support::{Home, write_theme};

const ID: &str = "dev.example.midnight";
/// The length of `<data>/store/<sha256>/root` in this test.
const STORE_ROOT_LEN: usize = 285;

fn store_root_len(home: &Home) -> usize {
    home.paths
        .store_dir()
        .join("0".repeat(64))
        .join("root")
        .as_os_str()
        .len()
}

/// A home whose store is [`STORE_ROOT_LEN`] deep.
fn deep_home() -> Home {
    let missing = STORE_ROOT_LEN - store_root_len(&Home::with_root_name("g"));
    // One name may have 255 bytes; the missing part is shorter.
    let home = Home::with_root_name(&"g".repeat(1 + missing));
    assert_eq!(store_root_len(&home), STORE_ROOT_LEN);
    home
}

/// Install a theme with one file whose path from the package root has `len`
/// bytes. Returns the file's name with the result.
fn install(home: &Home, version: &str, len: usize) -> (String, Result<(), InstallError>) {
    let name = format!("{}/{}", "d".repeat(110), "f".repeat(len - 111));
    let dir = home.sources.join(version);
    write_theme(&dir, ID, version);
    fs::create_dir(dir.join("d".repeat(110))).unwrap();
    fs::write(dir.join(&name), "long").unwrap();
    let archive = home.sources.join(format!("{version}.glint"));
    pack_directory(&dir, &archive).unwrap();

    let mut installer = home.open();
    let staged = home.stage_path(&installer, archive);
    let result = installer
        .install_with(staged.candidate, staged.origin, &InstallOptions::default())
        .map(|_| ());
    (name, result)
}

#[test]
fn a_file_fits_in_the_store_up_to_the_limit_and_not_beyond() {
    let home = deep_home();
    let fits = MAX_PACKAGE_PATH_LEN - STORE_ROOT_LEN - 1;

    let (name, installed) = install(&home, "1.0.0", fits);
    installed.unwrap();
    let installer = home.open();
    let release = installer.installed().unwrap().remove(0);
    let path = release.path.join(&name);
    assert_eq!(path.as_os_str().len(), MAX_PACKAGE_PATH_LEN);
    assert_eq!(fs::read(&path).unwrap(), b"long");
    installer.verify(&release.digest).unwrap();
    let out = home.sources.join("exported.glint");
    installer.export(&release.digest, &out).unwrap();
    assert!(out.is_file());
    drop(installer);

    let before = home.store_entries();
    let (_, refused) = install(&home, "1.0.1", fits + 1);
    let error = refused.unwrap_err();
    assert_eq!(error.code(), ErrorCode::PathTooLong, "{error}");
    assert_eq!(
        error.package_error().unwrap().code(),
        PackageCode::PathTooLong
    );
    assert_eq!(error.failure(), Some(InstallerFailure::UnsupportedPlatform));
    assert_eq!(home.store_entries(), before);
    assert!(home.staging_entries().is_empty(), "no partial state");

    home.open().remove(&release.digest).unwrap();
    assert!(home.store_entries().is_empty());
}
