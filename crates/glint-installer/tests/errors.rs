//! The error mapping table (INS-006): every class of the plan's error
//! taxonomy has its own name, exit code, message and hint, and every failure
//! the installer reports has the right class.
//!
//! The manager's copy of the table (`packages/types/src/installer-failures.ts`)
//! is generated here. Regenerate it with
//! `GLINT_UPDATE_TYPES=1 cargo test -p glint-installer --test errors`.
//!
//! The errors come from the real installer on synthetic packages where a test
//! can cause them, and are built by hand where it cannot (a full disk, a
//! refused access). `auth-required` and `download-failed` have no source in
//! this build: remote sources come with M4.

mod support;

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use glint_installer::{
    ApplyError, ErrorCode, InstallError, InstallOptions, InstallerFailure, NativeError,
    NativeErrorKind, RollbackReport, SettingRef, Unrestored, UnrestoredReason,
};
use glint_package::{ErrorCode as PackageCode, PackageError};
use glint_sources::{LocalSource, PackageSource, SourceError, SourceKind, ThemeSource};
use glint_storage::StorageError;
use glint_storage::rusqlite;
use support::{Home, write_theme};

const ID: &str = "dev.example.midnight";
const TYPESCRIPT_PATH: &str = "packages/types/src/installer-failures.ts";

fn unique<T: Ord>(values: impl IntoIterator<Item = T>) -> usize {
    values.into_iter().collect::<BTreeSet<T>>().len()
}

#[test]
fn every_class_has_its_own_name_exit_code_message_and_hint() {
    let all = InstallerFailure::ALL;
    let names: Vec<&str> = all.iter().map(|failure| failure.as_str()).collect();
    // docs/plan: "Error taxonomy", in its order.
    assert_eq!(
        names,
        [
            "source-not-found",
            "auth-required",
            "download-failed",
            "hash-mismatch",
            "invalid-archive",
            "invalid-manifest",
            "unsupported-platform",
            "missing-capability",
            "permission-denied",
            "dependency-conflict",
            "filesystem-full",
            "renderer-start-failed",
            "native-apply-failed",
            "rollback-incomplete",
        ]
    );
    let codes: Vec<u8> = all.iter().map(|failure| failure.exit_code()).collect();
    assert_eq!(codes, [7, 9, 10, 11, 4, 12, 3, 13, 5, 14, 15, 16, 17, 18]);
    assert_eq!(unique(codes), all.len());
    assert_eq!(unique(all.iter().map(|f| f.message())), all.len());
    assert_eq!(unique(all.iter().map(|f| f.hint())), all.len());
    for failure in all {
        assert!(failure.message().ends_with('.'), "{failure}");
        assert!(failure.hint().ends_with('.'), "{failure}");
        assert_eq!(
            InstallerFailure::from_name(failure.as_str()),
            Some(*failure)
        );
    }
    assert_eq!(InstallerFailure::from_name("failure"), None);
}

fn stage_error(home: &Home, source: &ThemeSource) -> SourceError {
    let installer = home.open();
    LocalSource::new()
        .stage(source, &installer.staging_root())
        .unwrap_err()
}

#[test]
fn staging_failures_have_a_class() {
    let home = Home::new();
    let archive = |path: PathBuf| ThemeSource::LocalArchive { path };

    let missing = stage_error(&home, &archive(home.sources.join("missing.glint")));
    assert_eq!(
        InstallerFailure::of_source(&missing),
        Some(InstallerFailure::SourceNotFound)
    );

    let garbage = home.sources.join("garbage.glint");
    fs::write(&garbage, b"not a zip archive").unwrap();
    let garbage = stage_error(&home, &archive(garbage));
    assert_eq!(
        InstallerFailure::of_source(&garbage),
        Some(InstallerFailure::InvalidArchive)
    );

    let broken = home.sources.join("broken");
    write_theme(&broken, ID, "1.0.0");
    fs::write(broken.join("glint.json"), "{}").unwrap();
    let broken = stage_error(&home, &ThemeSource::LocalDirectory { path: broken });
    assert_eq!(
        InstallerFailure::of_source(&broken),
        Some(InstallerFailure::InvalidManifest)
    );

    for (error, class) in [
        (
            SourceError::Unsupported {
                kind: SourceKind::Git,
                note: "local only",
            },
            Some(InstallerFailure::UnsupportedPlatform),
        ),
        (
            SourceError::HashMismatch {
                expected: "a".into(),
                found: "b".into(),
            },
            Some(InstallerFailure::HashMismatch),
        ),
        (
            SourceError::PermissionDenied("x".into()),
            Some(InstallerFailure::PermissionDenied),
        ),
        (
            SourceError::PackageRejected(PackageError::Io {
                context: "copy",
                source: io::ErrorKind::StorageFull.into(),
            }),
            Some(InstallerFailure::FilesystemFull),
        ),
        (
            SourceError::Io {
                context: "read",
                source: io::ErrorKind::PermissionDenied.into(),
            },
            Some(InstallerFailure::PermissionDenied),
        ),
        // Nothing the taxonomy has a name for.
        (
            SourceError::Io {
                context: "read",
                source: io::Error::other("cable"),
            },
            None,
        ),
    ] {
        assert_eq!(InstallerFailure::of_source(&error), class, "{error}");
    }
}

#[test]
fn every_package_verdict_has_a_class() {
    // A failed write or a bad pack destination says nothing about the package.
    let not_verdicts = [PackageCode::Io, PackageCode::PackDestinationInvalid];
    let error = PackageError::PackDestinationInvalid("x".into());
    assert_eq!(InstallerFailure::of_package(&error), None);
    for (error, class) in [
        (
            PackageError::MissingManifest,
            InstallerFailure::InvalidManifest,
        ),
        (
            PackageError::ManifestNotUtf8,
            InstallerFailure::InvalidManifest,
        ),
        (
            PackageError::UnknownCapability("x".into()),
            InstallerFailure::InvalidManifest,
        ),
        (PackageError::NotZip, InstallerFailure::InvalidArchive),
        (
            PackageError::PackSourceInvalid("x".into()),
            InstallerFailure::InvalidArchive,
        ),
        (
            PackageError::MissingReferencedFile("x".into()),
            InstallerFailure::InvalidArchive,
        ),
        // Staging (PKG-007): a planted link or file, and a path that is too
        // long for this data directory.
        (
            PackageError::StagingRootInvalid("x".into()),
            InstallerFailure::PermissionDenied,
        ),
        (
            PackageError::StagingConflict("x".into()),
            InstallerFailure::PermissionDenied,
        ),
        (
            PackageError::PathTooLong {
                root: "x".into(),
                name: "y".into(),
                length: 600,
                limit: 520,
            },
            InstallerFailure::UnsupportedPlatform,
        ),
        (
            PackageError::HashMismatch { name: "x".into() },
            InstallerFailure::HashMismatch,
        ),
        (
            PackageError::FileSetMismatch { detail: "x".into() },
            InstallerFailure::HashMismatch,
        ),
    ] {
        assert!(!not_verdicts.contains(&error.code()));
        assert_eq!(InstallerFailure::of_package(&error), Some(class), "{error}");
    }
}

#[test]
fn installer_failures_have_a_class() {
    let home = Home::new();
    let mut installer = home.open();
    let staged = home.stage(&installer, ID, "1.0.0");
    let digest = installer
        .install_with(
            staged.candidate,
            staged.origin,
            &InstallOptions::activate("default"),
        )
        .unwrap()
        .digest;

    let missing = installer.find("dev.example.missing").unwrap_err();
    assert_eq!(missing.failure(), Some(InstallerFailure::SourceNotFound));

    let in_use = installer.remove(&digest).unwrap_err();
    assert_eq!(in_use.failure(), Some(InstallerFailure::DependencyConflict));

    let other = home.archive_variant(ID, "1.0.0", "other");
    let other = home.stage_path(&installer, other);
    let conflict = installer
        .install(other.candidate, other.origin)
        .unwrap_err();
    assert_eq!(conflict.code(), ErrorCode::IdentityConflict);
    assert_eq!(
        conflict.failure(),
        Some(InstallerFailure::DependencyConflict)
    );

    home.damage_archive(&digest);
    let damaged = installer.verify(&digest).unwrap_err();
    assert_eq!(damaged.failure(), Some(InstallerFailure::HashMismatch));

    let disk = |kind: io::ErrorKind| InstallError::Io {
        context: "write",
        path: "x".into(),
        source: kind.into(),
    };
    assert_eq!(
        disk(io::ErrorKind::StorageFull).failure(),
        Some(InstallerFailure::FilesystemFull)
    );
    assert_eq!(
        disk(io::ErrorKind::PermissionDenied).failure(),
        Some(InstallerFailure::PermissionDenied)
    );
    let database = InstallError::Storage(StorageError::Database {
        context: "commit",
        source: rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(13), None),
    });
    assert_eq!(database.failure(), Some(InstallerFailure::FilesystemFull));
}

/// A theme that needs another package is refused before anything of it is stored
/// (SCH-005). Installed themes do not count: only packages of assets do.
#[test]
fn a_theme_with_an_unmet_dependency_is_not_installed() {
    let home = Home::new();
    let mut installer = home.open();
    let other = "dev.example.other";
    let installed = home.stage(&installer, other, "1.0.0");
    installer
        .install(installed.candidate, installed.origin)
        .unwrap();
    for (needs, code) in [
        ("dev.example.icons", "GLINT_DEPENDENCY_MISSING"),
        (other, "GLINT_DEPENDENCY_NOT_ASSETS"),
    ] {
        let dir = home.sources.join(format!("needs-{needs}"));
        write_theme(&dir, ID, "1.0.0");
        let path = dir.join("glint.json");
        let manifest = fs::read_to_string(&path).unwrap();
        let dependencies = format!(r#"{{ "dependencies": {{ "{needs}": "^1" }},"#);
        fs::write(&path, manifest.replacen('{', &dependencies, 1)).unwrap();
        let archive = home.sources.join(format!("needs-{needs}.glint"));
        glint_package::pack_directory(&dir, &archive).unwrap();

        let staged = home.stage_path(&installer, archive);
        let error = installer
            .install(staged.candidate, staged.origin)
            .unwrap_err();
        assert_eq!(error.code(), ErrorCode::DependenciesUnmet);
        assert_eq!(error.dependency_error().unwrap().code.as_str(), code);
        assert_eq!(error.failure(), Some(InstallerFailure::DependencyConflict));
        assert!(error.to_string().contains(needs), "{error}");
        assert_eq!(installer.installed().unwrap().len(), 1);
        assert_eq!(home.store_entries().len(), 1);
        assert!(home.staging_entries().is_empty());
    }
}

/// The installer codes without a class, each because its own code and message
/// say all there is. A new code must be added here or get a class.
#[test]
fn installer_codes_without_a_class_are_listed() {
    let classified = [
        ErrorCode::NotInstalled,
        ErrorCode::StoreCorrupt,
        ErrorCode::InUse,
        ErrorCode::Pinned,
        ErrorCode::NotAsReviewed,
        ErrorCode::IdentityConflict,
        ErrorCode::ReservedId,
        ErrorCode::DependenciesUnmet,
        ErrorCode::FilesystemFull,
        ErrorCode::PathTooLong,
    ];
    let without_class = [
        // Classified by their cause: a full disk, a refused access.
        ErrorCode::Storage,
        ErrorCode::Io,
        ErrorCode::ExportFailed,
        ErrorCode::BundledInvalid,
        // Try again later, or name the release or file differently.
        ErrorCode::Busy,
        ErrorCode::Ambiguous,
        ErrorCode::ExportDestinationInvalid,
        // Refused input from a caller of the library.
        ErrorCode::CandidateOutsideStaging,
        ErrorCode::OriginMismatch,
        ErrorCode::InvalidOrigin,
        ErrorCode::EmbedRefused,
        ErrorCode::ProfileInvalid,
        // Name the profile differently.
        ErrorCode::ProfileNotFound,
        ErrorCode::ProfileExists,
        // Nothing to go back to.
        ErrorCode::NoPreviousTheme,
        // Something else put a file into the store.
        ErrorCode::StoreConflict,
        // Tests only.
        ErrorCode::Interrupted,
    ];
    for code in ErrorCode::ALL {
        assert!(
            classified.contains(code) != without_class.contains(code),
            "{code} needs a class or a reason to have none"
        );
    }
}

#[test]
fn apply_failures_have_a_class() {
    let setting = SettingRef {
        adapter: "windows.wallpaper".into(),
        setting: "image".into(),
    };
    let refused = || NativeError::new(NativeErrorKind::PermissionDenied, "policy");
    let incomplete = || {
        let mut report = RollbackReport::default();
        report.not_restored.push(Unrestored {
            setting: setting.clone(),
            reason: UnrestoredReason::RestoreFailed(refused()),
        });
        Box::new(report)
    };
    for (error, class) in [
        (
            ApplyError::RecoveryRequired,
            Some(InstallerFailure::RollbackIncomplete),
        ),
        (
            ApplyError::UnknownAdapter("x".into()),
            Some(InstallerFailure::UnsupportedPlatform),
        ),
        (
            ApplyError::SnapshotFailed {
                setting: setting.clone(),
                error: refused(),
            },
            Some(InstallerFailure::NativeApplyFailed),
        ),
        (
            ApplyError::RendererStartFailed {
                message: "x".into(),
                rollback: Box::default(),
            },
            Some(InstallerFailure::RendererStartFailed),
        ),
        (
            ApplyError::RendererStartFailed {
                message: "x".into(),
                rollback: incomplete(),
            },
            Some(InstallerFailure::RollbackIncomplete),
        ),
        (
            ApplyError::NativeApplyFailed {
                setting: setting.clone(),
                error: refused(),
                rollback: Box::default(),
            },
            Some(InstallerFailure::NativeApplyFailed),
        ),
        (
            ApplyError::RecoveryIncomplete {
                rollback: incomplete(),
            },
            Some(InstallerFailure::RollbackIncomplete),
        ),
        (
            ApplyError::Install(InstallError::NotInstalled("x".into())),
            Some(InstallerFailure::SourceNotFound),
        ),
        // A question for the user, not a failure.
        (ApplyError::IrreversibleNotApproved(Vec::new()), None),
    ] {
        assert_eq!(error.failure(), class, "{error}");
    }
    // The message names what was left changed.
    let message = ApplyError::RecoveryIncomplete {
        rollback: incomplete(),
    }
    .to_string();
    assert!(
        message.contains("windows.wallpaper/image (restore-failed)"),
        "{message}"
    );
}

fn typescript_module() -> String {
    let mut out = String::from(
        "// GENERATED FILE - DO NOT EDIT.\n\
         // Source: crates/glint-installer/src/failure.rs (installer error taxonomy, INS-006).\n\
         // Regenerate: GLINT_UPDATE_TYPES=1 cargo test -p glint-installer --test errors\n\
         // `cargo test` fails when this file differs from the generator output.\n\n\
         /** What each failed installation, activation or rollback means and what to do about it. */\n\
         export const INSTALLER_FAILURES = {\n",
    );
    for failure in InstallerFailure::ALL {
        writeln!(
            out,
            "  \"{}\": {{\n    exitCode: {},\n    message: {:?},\n    hint: {:?},\n  }},",
            failure.as_str(),
            failure.exit_code(),
            failure.message(),
            failure.hint(),
        )
        .unwrap();
    }
    out.push_str(
        "} as const;\n\n/** Stable names of the error taxonomy. */\n\
         export type InstallerFailureCode = keyof typeof INSTALLER_FAILURES;\n",
    );
    out
}

#[test]
fn the_manager_has_the_same_table() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(TYPESCRIPT_PATH);
    let generated = typescript_module();
    if std::env::var_os("GLINT_UPDATE_TYPES").is_some() {
        fs::write(&path, &generated).expect("write generated types");
        return;
    }
    let committed = fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        committed == generated,
        "DRIFT: {TYPESCRIPT_PATH} differs from crates/glint-installer/src/failure.rs. \
         Run: GLINT_UPDATE_TYPES=1 cargo test -p glint-installer --test errors"
    );
}
