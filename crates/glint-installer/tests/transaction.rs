//! Transaction tests (INS-003): double install is idempotent; an injected
//! crash before commit leaves the previous state; `recover_pending` cleans
//! staging; removal is refused while a profile references the package.
//!
//! A "crash" is a fault injector stopping the operation at a named point
//! with no cleanup; the test then drops the installer (releasing its lock),
//! reopens it (which runs `recover_pending`) and inspects the result.
//!
//! Run with `cargo test -p glint-installer --test transaction`.

mod support;

use std::fs;

use glint_installer::{ErrorCode, FaultPoint, InstallOptions, InstalledPackage, Installer};
use glint_storage::rusqlite::Connection;
use support::Home;

const ID: &str = "dev.example.midnight";

fn crash_at(target: FaultPoint) -> impl FnMut(FaultPoint) -> bool + Send {
    move |point| point == target
}

#[test]
fn install_moves_the_package_into_an_immutable_content_addressed_entry() {
    let home = Home::new();
    let mut installer = home.open();
    let staged = home.stage(&installer, ID, "1.0.0");
    let digest = staged.candidate.sha256_hex();
    let installed = installer.install(staged.candidate, staged.origin).unwrap();

    assert_eq!(installed.digest, digest);
    assert_eq!(installed.id, ID);
    assert_eq!(installed.version, "1.0.0");
    assert_eq!(installed.kind, "theme");
    assert_eq!(installed.source_kind, "local-archive");
    assert_eq!(
        installed.path,
        home.paths.store_dir().join(&digest).join("root")
    );
    assert!(installed.path.join("glint.json").is_file());
    assert!(installed.archive_path.is_file());
    assert_sealed(&installed);
    assert_eq!(home.store_entries(), vec![digest.clone()]);
    assert!(
        home.staging_entries().is_empty(),
        "staging was moved, not copied"
    );
    assert_eq!(installer.installed().unwrap(), vec![installed]);
}

/// Nothing in a store entry can be added, changed, renamed or deleted, in the
/// entry itself or in its package tree.
fn assert_sealed(package: &InstalledPackage) {
    let entry = package.path.parent().unwrap();
    let record = entry.join("install.record");
    let manifest = package.path.join("glint.json");
    for (what, result) in [
        ("adding to the entry", fs::write(entry.join("new"), "x")),
        ("adding a directory", fs::create_dir(entry.join("new"))),
        (
            "changing the archive",
            fs::write(&package.archive_path, "x"),
        ),
        (
            "deleting the archive",
            fs::remove_file(&package.archive_path),
        ),
        ("changing the record", fs::write(&record, "x")),
        ("deleting the record", fs::remove_file(&record)),
        (
            "renaming the tree",
            fs::rename(&package.path, entry.join("x")),
        ),
        (
            "adding to the tree",
            fs::write(package.path.join("new"), "x"),
        ),
        ("changing a file", fs::write(&manifest, "{}")),
        ("deleting a file", fs::remove_file(&manifest)),
        (
            "emptying a directory",
            fs::remove_dir_all(package.path.join("dist")),
        ),
    ] {
        let error = result.expect_err(what);
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::PermissionDenied,
            "{what}: {error}"
        );
    }
}

#[test]
fn double_install_is_idempotent() {
    let home = Home::new();
    let mut installer = home.open();
    let first = home.stage(&installer, ID, "1.0.0");
    let first = installer.install(first.candidate, first.origin).unwrap();
    let second = home.stage(&installer, ID, "1.0.0");
    let second = installer.install(second.candidate, second.origin).unwrap();

    assert_eq!(first, second);
    assert_eq!(installer.installed().unwrap().len(), 1);
    assert_eq!(home.store_entries(), vec![first.digest.clone()]);
    assert!(
        home.staging_entries().is_empty(),
        "duplicate staging discarded"
    );
}

#[test]
fn install_does_not_activate_unless_requested() {
    let home = Home::new();
    let mut installer = home.open();
    let staged = home.stage(&installer, ID, "1.0.0");
    installer.install(staged.candidate, staged.origin).unwrap();
    assert_eq!(installer.active_theme().unwrap(), None);

    let staged = home.stage(&installer, ID, "1.1.0");
    let installed = installer
        .install_with(
            staged.candidate,
            staged.origin,
            &InstallOptions::activate("default"),
        )
        .unwrap();
    let active = installer.active_theme().unwrap().unwrap();
    assert_eq!(active.profile_id, "default");
    assert_eq!(active.package_digest, installed.digest);
}

#[test]
fn installed_packages_survive_without_their_sources() {
    let home = Home::new();
    let mut installer = home.open();
    let staged = home.stage(&installer, ID, "1.0.0");
    let installed = installer.install(staged.candidate, staged.origin).unwrap();
    drop(installer);
    fs::remove_dir_all(&home.sources).unwrap();

    let installer = home.open();
    assert!(installer.startup_recovery().is_clean());
    let package = installer.package(&installed.digest).unwrap().unwrap();
    assert!(
        fs::read_to_string(package.path.join("glint.json"))
            .unwrap()
            .contains(ID)
    );
}

/// Install A (active), then crash while installing B at `point`.
fn interrupted_install(point: FaultPoint) -> (Home, String, String) {
    let home = Home::new();
    let mut installer = home.open();
    let a = home.stage(&installer, ID, "1.0.0");
    let a = installer
        .install_with(a.candidate, a.origin, &InstallOptions::activate("default"))
        .unwrap();
    let b = home.stage(&installer, ID, "2.0.0");
    let b_digest = b.candidate.sha256_hex();
    installer.set_fault_injector(crash_at(point));
    let error = installer
        .install_with(b.candidate, b.origin, &InstallOptions::activate("default"))
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::Interrupted);
    drop(installer);
    (home, a.digest, b_digest)
}

#[test]
fn a_crash_before_commit_leaves_the_previous_state_at_every_point() {
    for point in [
        FaultPoint::InstallAfterJournal,
        FaultPoint::InstallAfterMove,
        FaultPoint::InstallBeforeCommit,
    ] {
        let (home, a, b) = interrupted_install(point);
        let installer = home.open();
        let report = installer.startup_recovery();
        assert_eq!(report.rolled_back_installs, vec![b.clone()], "{point:?}");

        let active = installer.active_theme().unwrap().unwrap();
        assert_eq!(active.package_digest, a, "{point:?}: active theme kept");
        assert_eq!(active.revision, 1, "{point:?}");
        assert!(installer.package(&b).unwrap().is_none(), "{point:?}");
        assert_eq!(home.store_entries(), vec![a.clone()], "{point:?}");
        assert!(home.staging_entries().is_empty(), "{point:?}");
        assert!(installer.package(&a).unwrap().unwrap().path.is_dir());
    }
}

#[test]
fn a_crash_after_commit_keeps_the_new_state() {
    let (home, _a, b) = interrupted_install(FaultPoint::InstallAfterCommit);
    let installer = home.open();
    assert!(installer.startup_recovery().rolled_back_installs.is_empty());
    assert_eq!(installer.active_theme().unwrap().unwrap().package_digest, b);
    assert!(installer.package(&b).unwrap().is_some());
}

#[test]
fn reinstalling_after_a_rolled_back_crash_succeeds() {
    let (home, _a, b) = interrupted_install(FaultPoint::InstallAfterMove);
    let mut installer = home.open();
    let staged = home.stage(&installer, ID, "2.0.0");
    let installed = installer.install(staged.candidate, staged.origin).unwrap();
    assert_eq!(installed.digest, b);
}

#[test]
fn recover_pending_cleans_leftover_staging_and_trash() {
    let home = Home::new();
    let installer = home.open();
    // A staged candidate abandoned by a crashed process.
    let staged = home.stage(&installer, ID, "1.0.0");
    let mut candidate = staged.candidate;
    candidate.keep_staging();
    drop(candidate);
    fs::create_dir(home.paths.trash_dir().join("leftover")).unwrap();
    assert_eq!(home.staging_entries().len(), 1);
    drop(installer);

    let installer = home.open();
    let report = installer.startup_recovery();
    assert_eq!(report.cleaned_staging, 1);
    assert_eq!(report.cleaned_trash, 1);
    assert!(home.staging_entries().is_empty());
    assert!(home.trash_entries().is_empty());
}

#[test]
fn removal_is_refused_while_a_profile_references_the_package() {
    let home = Home::new();
    let mut installer = home.open();
    let a = home.stage(&installer, ID, "1.0.0");
    let a = installer
        .install_with(a.candidate, a.origin, &InstallOptions::activate("default"))
        .unwrap();
    let b = home.stage(&installer, ID, "2.0.0");
    let b = installer.install(b.candidate, b.origin).unwrap();
    installer.pin("work", &b.digest).unwrap();

    for digest in [&a.digest, &b.digest] {
        let error = installer.remove(digest).unwrap_err();
        assert_eq!(error.code(), ErrorCode::InUse, "{error}");
        assert!(installer.package(digest).unwrap().is_some());
    }
    assert_eq!(home.store_entries().len(), 2);
}

#[test]
fn an_unreferenced_package_is_removed() {
    let home = Home::new();
    let mut installer = home.open();
    let a = home.stage(&installer, ID, "1.0.0");
    let a = installer.install(a.candidate, a.origin).unwrap();
    installer.pin("work", &a.digest).unwrap();
    installer.unpin("work", &a.digest).unwrap();
    // The profile still names it as base theme.
    assert_eq!(
        installer.remove(&a.digest).unwrap_err().code(),
        ErrorCode::InUse
    );

    let b = home.stage(&installer, ID, "2.0.0");
    let b = installer.install(b.candidate, b.origin).unwrap();
    installer.remove(&b.digest).unwrap();
    assert!(installer.package(&b.digest).unwrap().is_none());
    assert_eq!(home.store_entries(), vec![a.digest]);
    assert!(home.trash_entries().is_empty());
    assert_eq!(
        installer.remove(&b.digest).unwrap_err().code(),
        ErrorCode::NotInstalled
    );
}

#[test]
fn a_crash_during_removal_is_undone_before_commit_and_finished_after() {
    for (point, survives) in [
        (FaultPoint::RemoveAfterJournal, true),
        (FaultPoint::RemoveAfterMove, true),
        (FaultPoint::RemoveBeforeCommit, true),
        (FaultPoint::RemoveAfterCommit, false),
    ] {
        let home = Home::new();
        let mut installer = home.open();
        let staged = home.stage(&installer, ID, "1.0.0");
        let package = installer.install(staged.candidate, staged.origin).unwrap();
        installer.set_fault_injector(crash_at(point));
        assert_eq!(
            installer.remove(&package.digest).unwrap_err().code(),
            ErrorCode::Interrupted
        );
        drop(installer);

        let installer = home.open();
        let report = installer.startup_recovery();
        let present = installer.package(&package.digest).unwrap();
        assert_eq!(present.is_some(), survives, "{point:?}");
        if survives {
            assert_eq!(report.restored_removals, vec![package.digest.clone()]);
            assert!(package.path.join("glint.json").is_file(), "{point:?}");
            installer.verify(&package.digest).unwrap();
            assert_sealed(&package);
            assert_eq!(home.store_entries(), vec![package.digest.clone()]);
        } else {
            assert!(home.store_entries().is_empty(), "{point:?}");
        }
        assert!(home.trash_entries().is_empty(), "{point:?}");
    }
}

#[test]
fn candidates_staged_elsewhere_are_refused() {
    let home = Home::new();
    let mut installer = home.open();
    let elsewhere = home.tmp.path().join("other-staging");
    fs::create_dir(&elsewhere).unwrap();
    let source = glint_sources::ThemeSource::LocalArchive {
        path: home.archive(ID, "1.0.0"),
    };
    let staged = glint_sources::PackageSource::stage(
        &glint_sources::LocalSource::new(),
        &source,
        &elsewhere,
    )
    .unwrap();
    let error = installer
        .install(staged.candidate, staged.origin)
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::CandidateOutsideStaging);
    assert!(home.store_entries().is_empty());
}

#[test]
fn provenance_for_another_package_is_refused() {
    let home = Home::new();
    let mut installer = home.open();
    let a = home.stage(&installer, ID, "1.0.0");
    let b = home.stage(&installer, "dev.example.other", "1.0.0");
    let error = installer.install(a.candidate, b.origin).unwrap_err();
    assert_eq!(error.code(), ErrorCode::OriginMismatch);
    assert!(home.store_entries().is_empty());
}

#[test]
fn a_second_installer_is_refused_while_the_first_holds_the_lock() {
    let home = Home::new();
    let _first = home.open();
    let error = Installer::open(&home.paths).unwrap_err();
    assert_eq!(error.code(), ErrorCode::Busy);
}

#[test]
fn a_corrupt_database_is_rebuilt_from_the_store_keeping_the_active_theme() {
    let home = Home::new();
    let mut installer = home.open();
    let a = home.stage(&installer, ID, "1.0.0");
    let a = installer
        .install_with(a.candidate, a.origin, &InstallOptions::activate("default"))
        .unwrap();
    let b = home.stage(&installer, ID, "2.0.0");
    let b = installer.install(b.candidate, b.origin).unwrap();
    drop(installer);
    fs::write(home.paths.database_file(), b"not a database at all, sorry").unwrap();

    let installer = home.open();
    let report = installer.startup_recovery();
    assert!(report.database_recovered);
    let mut reindexed = report.reindexed.clone();
    reindexed.sort();
    let mut expected = vec![a.digest.clone(), b.digest.clone()];
    expected.sort();
    assert_eq!(reindexed, expected);
    assert_eq!(
        installer.package(&a.digest).unwrap().unwrap().version,
        "1.0.0"
    );
    assert_eq!(
        installer.active_theme().unwrap().unwrap().package_digest,
        a.digest
    );
}

#[test]
fn a_tampered_store_entry_is_not_reindexed() {
    let home = Home::new();
    let mut installer = home.open();
    let a = home.stage(&installer, ID, "1.0.0");
    let a = installer.install(a.candidate, a.origin).unwrap();
    drop(installer);
    // Replace the archive bytes; the entry no longer matches its address.
    home.damage_archive(&a.digest);
    fs::write(home.paths.database_file(), b"garbage garbage garbage").unwrap();

    let installer = home.open();
    let report = installer.startup_recovery();
    assert!(report.reindexed.is_empty());
    assert_eq!(report.discarded.len(), 1);
    assert!(installer.installed().unwrap().is_empty());
    assert!(home.store_entries().is_empty());
}

/// Safe mode deletes nothing that only a newer Glint can read: entries whose
/// record this build does not know and a removal it had not finished.
#[test]
fn safe_mode_keeps_entries_that_only_the_old_database_explains() {
    let home = Home::new();
    let mut installer = home.open();
    let packages: Vec<InstalledPackage> = ["1.0.0", "2.0.0", "3.0.0"]
        .into_iter()
        .map(|version| {
            let staged = home.stage(&installer, ID, version);
            installer.install(staged.candidate, staged.origin).unwrap()
        })
        .collect();
    drop(installer);
    let store = home.paths.store_dir();
    let entry = |index: usize| store.join(&packages[index].digest);
    // As a newer version would leave them.
    glint_package::unseal_package_dir(&entry(1)).unwrap();
    fs::write(entry(1).join("install.record"), "a newer record").unwrap();
    glint_package::unseal_entry(&entry(2)).unwrap();
    fs::rename(entry(2), home.paths.trash_dir().join("removal")).unwrap();
    Connection::open(home.paths.database_file())
        .unwrap()
        .execute_batch("PRAGMA user_version = 9999;")
        .unwrap();

    let installer = Installer::open_for_safe_mode(&home.paths).unwrap();
    let report = installer.startup_recovery();
    assert_eq!(report.reindexed, [packages[0].digest.clone()]);
    assert!(report.discarded.is_empty(), "{report:?}");
    assert_eq!(report.cleaned_trash, 0);
    let database = &installer.storage().recovery().unwrap().quarantined;
    let mut files = database.clone().into_os_string();
    files.push("-files");
    let files = std::path::PathBuf::from(files);
    assert_eq!(
        report.set_aside,
        [
            files.join("trash").join("removal"),
            files.join("store").join(&packages[1].digest),
        ]
    );
    for kept in &report.set_aside {
        assert!(kept.join("source.glint").is_file(), "{}", kept.display());
    }
    drop(installer);

    // The next start has nothing left to move or delete.
    let installer = home.open();
    assert!(installer.startup_recovery().is_clean());
    drop(installer);
    glint_package::unseal_package_dir(&files.join("trash").join("removal")).unwrap();
}

/// How a store entry can be damaged, by the name of the case.
fn damage(home: &Home, package: &InstalledPackage, how: &str) {
    let entry = home.paths.store_dir().join(&package.digest);
    if how == "changed archive" {
        return home.damage_archive(&package.digest);
    }
    glint_package::unseal_package_dir(&entry).unwrap();
    match how {
        "changed file" => fs::write(package.path.join("dist/panel/main.js"), "x").unwrap(),
        "added file" => fs::write(package.path.join("extra.js"), "x").unwrap(),
        "missing tree" => fs::remove_dir_all(&package.path).unwrap(),
        "missing entry" => fs::remove_dir_all(&entry).unwrap(),
        other => panic!("unknown case {other}"),
    }
}

/// Reinstalling a damaged release is what every error message about one tells
/// the user to do, so it must really repair it.
#[test]
fn reinstalling_repairs_a_damaged_entry_and_keeps_its_references() {
    for how in [
        "changed archive",
        "changed file",
        "added file",
        "missing tree",
        "missing entry",
    ] {
        let home = Home::new();
        let mut installer = home.open();
        let staged = home.stage(&installer, ID, "1.0.0");
        let package = installer
            .install_with(
                staged.candidate,
                staged.origin,
                &InstallOptions::activate("default"),
            )
            .unwrap();
        installer
            .storage()
            .connection()
            .execute(
                "INSERT INTO grants (digest, capability, granted_at) VALUES (?1, 'surface.panel', 1)",
                [&package.digest],
            )
            .unwrap();
        damage(&home, &package, how);
        assert_eq!(
            installer.verify(&package.digest).unwrap_err().code(),
            ErrorCode::StoreCorrupt,
            "{how}"
        );

        let staged = home.stage(&installer, ID, "1.0.0");
        let repaired = installer.install(staged.candidate, staged.origin).unwrap();
        assert_eq!(repaired, package, "{how}: the record is kept");
        installer.verify(&package.digest).unwrap();
        assert_sealed(&package);
        assert_eq!(home.store_entries(), vec![package.digest.clone()]);
        assert!(home.staging_entries().is_empty(), "{how}");
        let active = installer.active_theme().unwrap().unwrap();
        assert_eq!(active.package_digest, package.digest, "{how}");
        assert_eq!(active.revision, 1, "{how}: nothing was activated again");
        let grants: i64 = installer
            .storage()
            .connection()
            .query_row("SELECT count(*) FROM grants", [], |row| row.get(0))
            .unwrap();
        assert_eq!(grants, 1, "{how}: grants survive the repair");

        // The repaired entry carries its record, so it can be re-indexed.
        drop(installer);
        fs::write(home.paths.database_file(), b"not a database at all").unwrap();
        let installer = home.open();
        assert_eq!(
            installer.startup_recovery().reindexed,
            vec![package.digest.clone()],
            "{how}"
        );
    }
}

#[test]
fn an_interrupted_repair_can_be_repeated() {
    for point in [
        FaultPoint::InstallAfterJournal,
        FaultPoint::InstallAfterMove,
    ] {
        let home = Home::new();
        let mut installer = home.open();
        let staged = home.stage(&installer, ID, "1.0.0");
        let package = installer.install(staged.candidate, staged.origin).unwrap();
        damage(&home, &package, "changed file");
        installer.set_fault_injector(crash_at(point));
        let staged = home.stage(&installer, ID, "1.0.0");
        let error = installer
            .install(staged.candidate, staged.origin)
            .unwrap_err();
        assert_eq!(error.code(), ErrorCode::Interrupted, "{point:?}");
        drop(installer);

        let mut installer = home.open();
        assert!(home.staging_entries().is_empty(), "{point:?}");
        assert_eq!(installer.installed().unwrap(), vec![package.clone()]);
        let staged = home.stage(&installer, ID, "1.0.0");
        installer.install(staged.candidate, staged.origin).unwrap();
        installer.verify(&package.digest).unwrap();
        assert_sealed(&package);
    }
}

/// Threat model B2.6: store entries whose paths exceed Windows `MAX_PATH`
/// (260) install and remove. The root is chosen so the database path stays
/// below 260: bundled SQLite's Windows VFS cannot open a longer database
/// path (`SQLITE_CANTOPEN`), a limit recorded in the threat model.
#[test]
fn installs_store_entries_longer_than_max_path() {
    let segment = "long-directory-name-for-max-path-coverage-xxxxxx";
    let name = [segment; 3].join(std::path::MAIN_SEPARATOR_STR);
    let home = Home::with_root_name(&name);
    assert!(home.paths.database_file().as_os_str().len() < 260);
    let mut installer = home.open();
    let staged = home.stage(&installer, ID, "1.0.0");
    let package = installer.install(staged.candidate, staged.origin).unwrap();
    let deepest = package.path.join("dist").join("panel").join("main.js");
    assert!(deepest.as_os_str().len() > 260, "{}", deepest.display());
    assert!(deepest.is_file());
    installer.remove(&package.digest).unwrap();
    assert!(home.store_entries().is_empty());
}
