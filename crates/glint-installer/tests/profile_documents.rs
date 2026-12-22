//! `profile.json` and `profile.lock` on activation (PRF-002, COR-011): what
//! is written, what protects it, and what a crash or a damaged file leaves.
//!
//! Run with `cargo test -p glint-installer --test profile_documents`.

mod support;

use std::fs;
use std::path::{Path, PathBuf};

use glint_installer::{
    ApplyPlan, ErrorCode, FaultPoint, InstallOptions, Installer, PROFILE_FILE, PROFILE_LOCK_FILE,
    ProfileNoticeCode, SurfaceHost,
};
use glint_schema::{Profile, parse_profile, parse_profile_lock};
use support::Home;

const BASE: &str = "dev.example.mono";
const DOCK: &str = "dev.example.glassdock";

struct NoSurfaces;

impl SurfaceHost for NoSurfaces {
    fn stage(&mut self, _profile: &str, _digest: &str) -> Result<(), String> {
        Ok(())
    }
    fn promote(&mut self) {}
    fn discard(&mut self) {}
}

fn install(home: &Home, installer: &mut Installer, id: &str, version: &str) -> String {
    let staged = home.stage(installer, id, version);
    installer
        .install(staged.candidate, staged.origin)
        .unwrap()
        .digest
}

fn file(home: &Home, profile: &str, name: &str) -> PathBuf {
    home.paths.profile_dir(profile).join(name)
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A profile with base `mono` whose panel comes from `glassdock`.
fn mixed() -> Profile {
    parse_profile(&format!(
        r#"{{
  "schemaVersion": 1, "id": "work", "name": "Work",
  "baseTheme": {{ "id": "{BASE}", "version": "1.0.0" }},
  "surfaces": {{ "panel": {{ "theme": "{DOCK}", "version": "1.1.0" }} }}
}}"#
    ))
    .unwrap()
}

/// Both themes installed and `mixed` active; returns their digests.
fn activate_mixed(home: &Home) -> (Installer, String, String) {
    let mut installer = home.open();
    let base = install(home, &mut installer, BASE, "1.0.0");
    let dock = install(home, &mut installer, DOCK, "1.1.0");
    let mut plan = ApplyPlan::new("work", &base);
    plan.profile = Some(mixed());
    installer.apply(&plan, &mut NoSurfaces, &mut []).unwrap();
    (installer, base, dock)
}

#[test]
fn activation_writes_a_deterministic_lock_beside_the_profile() {
    let home = Home::new();
    let (_installer, base, dock) = activate_mixed(&home);
    let text = read(&file(&home, "work", PROFILE_LOCK_FILE));
    let lock = parse_profile_lock(&text).unwrap();
    assert_eq!(lock.profile, "work");
    let pins: Vec<(&str, String, &str)> = lock
        .packages
        .iter()
        .map(|p| (p.key.id(), p.version.to_string(), p.digest.as_str()))
        .collect();
    // Exact identities and digests, sorted by package.
    assert_eq!(
        pins,
        [
            (DOCK, "1.1.0".to_owned(), format!("sha256:{dock}").as_str()),
            (BASE, "1.0.0".to_owned(), format!("sha256:{base}").as_str()),
        ]
    );
    assert_eq!(
        parse_profile(&read(&file(&home, "work", PROFILE_FILE))).unwrap(),
        mixed()
    );

    // The same profile and releases in another home give the same bytes.
    let other = Home::new();
    let _other = activate_mixed(&other);
    assert_eq!(read(&file(&other, "work", PROFILE_LOCK_FILE)), text);
}

#[test]
fn every_pinned_release_is_protected_from_removal() {
    let home = Home::new();
    let (mut installer, base, dock) = activate_mixed(&home);
    for digest in [&base, &dock] {
        let error = installer.remove(digest).unwrap_err();
        assert_eq!(error.code(), ErrorCode::InUse, "{error}");
        assert!(error.to_string().contains("work"), "{error}");
    }
    // Dropping the override releases its pin; the base stays pinned.
    let mut plan = ApplyPlan::new("work", &base);
    let mut profile = mixed();
    profile.surfaces.clear();
    plan.profile = Some(profile);
    installer.apply(&plan, &mut NoSurfaces, &mut []).unwrap();
    installer.remove(&dock).unwrap();
    assert_eq!(
        installer.remove(&base).unwrap_err().code(),
        ErrorCode::InUse
    );
}

#[test]
fn changing_the_base_theme_keeps_the_rest_of_the_profile() {
    let home = Home::new();
    let (mut installer, base, dock) = activate_mixed(&home);
    let next = install(&home, &mut installer, "dev.example.midnight", "2.0.0");
    let activated = installer.use_theme(&next).unwrap();
    assert_eq!(activated.active.profile_id, "work");
    let profile = parse_profile(&read(&file(&home, "work", PROFILE_FILE))).unwrap();
    assert_eq!(profile.base_theme.unwrap().key.id(), "dev.example.midnight");
    assert_eq!(profile.surfaces, mixed().surfaces);
    installer.remove(&base).unwrap();
    assert_eq!(
        installer.remove(&dock).unwrap_err().code(),
        ErrorCode::InUse
    );
}

#[test]
fn one_theme_at_two_versions_is_refused_and_nothing_changes() {
    let home = Home::new();
    let (mut installer, base, _dock) = activate_mixed(&home);
    let before = read(&file(&home, "work", PROFILE_LOCK_FILE));
    // The panel override already uses 1.1.0 of the same theme.
    let other = install(&home, &mut installer, DOCK, "2.0.0");
    let error = installer.use_theme(&other).unwrap_err();
    assert_eq!(error.code(), ErrorCode::ProfileInvalid, "{error}");
    assert_eq!(
        installer.active_theme().unwrap().unwrap().package_digest,
        base
    );
    assert_eq!(read(&file(&home, "work", PROFILE_LOCK_FILE)), before);
}

#[test]
fn a_profile_naming_a_missing_release_is_refused() {
    let home = Home::new();
    let mut installer = home.open();
    let base = install(&home, &mut installer, BASE, "1.0.0");
    let mut plan = ApplyPlan::new("work", &base);
    plan.profile = Some(mixed());
    let error = installer
        .apply(&plan, &mut NoSurfaces, &mut [])
        .unwrap_err();
    let install_error = error.install_error().unwrap();
    assert_eq!(install_error.code(), ErrorCode::NotInstalled);
    assert!(install_error.to_string().contains(DOCK), "{install_error}");
    assert_eq!(installer.active_theme().unwrap(), None);
    assert!(!file(&home, "work", PROFILE_LOCK_FILE).exists());
}

#[test]
fn a_crash_before_the_files_are_written_is_finished_on_the_next_open() {
    let home = Home::new();
    let (mut installer, _base, _dock) = activate_mixed(&home);
    let next = install(&home, &mut installer, "dev.example.midnight", "2.0.0");
    installer.set_fault_injector(|point| point == FaultPoint::ActivateBeforeFiles);
    assert_eq!(
        installer.use_theme(&next).unwrap_err().code(),
        ErrorCode::Interrupted
    );
    let stale = parse_profile_lock(&read(&file(&home, "work", PROFILE_LOCK_FILE))).unwrap();
    assert!(stale.packages.iter().any(|p| p.key.id() == BASE));
    drop(installer);

    let installer = home.open();
    assert_eq!(
        installer.active_theme().unwrap().unwrap().package_digest,
        next
    );
    let lock = parse_profile_lock(&read(&file(&home, "work", PROFILE_LOCK_FILE))).unwrap();
    assert!(!lock.packages.iter().any(|p| p.key.id() == BASE));
    let state = installer.profile_state("work").unwrap().unwrap();
    assert_eq!(state.lock, lock);
    assert!(state.notices.is_empty(), "{:?}", state.notices);
}

#[test]
fn damaged_files_fall_back_to_the_last_known_good_profile() {
    let home = Home::new();
    let (installer, ..) = activate_mixed(&home);
    let committed = installer.profile_state("work").unwrap().unwrap();
    assert!(committed.notices.is_empty());
    let codes = |installer: &Installer| {
        let state = installer.profile_state("work").unwrap().unwrap();
        assert_eq!(state.lock, committed.lock, "only the committed lock counts");
        let codes: Vec<_> = state.notices.iter().map(|n| n.code).collect();
        (state.profile, codes)
    };

    let profile_file = file(&home, "work", PROFILE_FILE);
    fs::write(&profile_file, "{ not json").unwrap();
    let (profile, found) = codes(&installer);
    assert_eq!(profile, mixed());
    assert_eq!(found, [ProfileNoticeCode::FileRejected]);

    fs::remove_file(&profile_file).unwrap();
    let (profile, found) = codes(&installer);
    assert_eq!(profile, mixed());
    assert_eq!(found, [ProfileNoticeCode::FileMissing]);

    // A valid edit is the user's and is honoured.
    let mut edited = mixed();
    edited.surfaces.clear();
    fs::write(&profile_file, edited.to_json_string()).unwrap();
    let (profile, found) = codes(&installer);
    assert_eq!(profile, edited);
    assert!(found.is_empty(), "{found:?}");

    // The lock is Glint's: an edit cannot make another release load.
    let lock_file = file(&home, "work", PROFILE_LOCK_FILE);
    let edited_lock = read(&lock_file).replace("\"1.1.0\"", "\"9.9.9\"");
    fs::write(&lock_file, edited_lock).unwrap();
    assert_eq!(codes(&installer).1, [ProfileNoticeCode::LockFileIgnored]);
}

#[test]
fn an_unusable_profile_file_is_kept_aside_when_it_is_replaced() {
    let home = Home::new();
    let (mut installer, base, _dock) = activate_mixed(&home);
    fs::write(file(&home, "work", PROFILE_FILE), "{ my notes").unwrap();
    installer.use_theme(&base).unwrap();
    assert_eq!(
        parse_profile(&read(&file(&home, "work", PROFILE_FILE))).unwrap(),
        mixed()
    );
    assert_eq!(
        read(&file(&home, "work", "profile.json.kept-0")),
        "{ my notes"
    );
}

/// The mixed profile as a person would write it by hand, for `id`.
fn handwritten(id: &str) -> String {
    format!(
        r#"{{ "id": "{id}", "name": "Mine", "schemaVersion": 1,
  "baseTheme": {{ "id": "{BASE}", "version": "1.0.0" }},
  "tokenOverrides": {{}},
  "surfaces": {{ "panel": {{ "theme": "{DOCK}", "version": "1.1.0" }} }} }}
"#
    )
}

#[test]
fn a_profile_file_that_was_there_first_is_the_starting_point() {
    let home = Home::new();
    let mut installer = home.open();
    install(&home, &mut installer, BASE, "1.0.0");
    install(&home, &mut installer, DOCK, "1.1.0");
    let next = install(&home, &mut installer, "dev.example.midnight", "2.0.0");
    let path = file(&home, "default", PROFILE_FILE);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, handwritten("default")).unwrap();

    let activated = installer.use_theme(&next).unwrap();
    let profile = parse_profile(&read(&path)).unwrap();
    assert_eq!(profile.name, "Mine");
    assert_eq!(profile.surfaces, mixed().surfaces);
    assert_eq!(profile.base_theme.unwrap().key.id(), "dev.example.midnight");
    assert_eq!(
        read(&file(&home, "default", "profile.json.kept-0")),
        handwritten("default")
    );
    assert_eq!(activated.warnings.len(), 1, "{:?}", activated.warnings);
    assert!(activated.warnings[0].contains("profile.json.kept-0"));
}

/// The database is lost while safe mode is active, so nothing in it says
/// what the user's own profile was.
#[test]
fn a_database_lost_in_safe_mode_does_not_cost_the_user_profile() {
    let home = Home::new();
    let mut installer = home.open();
    let base = install(&home, &mut installer, BASE, "1.0.0");
    install(&home, &mut installer, DOCK, "1.1.0");
    let next = install(&home, &mut installer, "dev.example.midnight", "2.0.0");
    let mut plan = ApplyPlan::new("default", &base);
    plan.profile = Some(parse_profile(&handwritten("default")).unwrap());
    installer.apply(&plan, &mut NoSurfaces, &mut []).unwrap();
    installer.activate("safe-mode", &base).unwrap();
    drop(installer);
    fs::write(home.paths.database_file(), b"not a database").unwrap();

    let mut installer = home.open();
    assert!(installer.startup_recovery().database_recovered);
    let active = installer.active_theme().unwrap().unwrap();
    assert_eq!(active.profile_id, "safe-mode");
    assert_eq!(installer.profile_state("default").unwrap(), None);
    installer.use_theme(&next).unwrap();
    let state = installer.profile_state("default").unwrap().unwrap();
    assert_eq!(state.profile.surfaces, mixed().surfaces);
    assert_eq!(state.profile.name, "Mine");
    assert!(state.notices.is_empty(), "{:?}", state.notices);
}

#[test]
fn a_lost_database_and_base_theme_do_not_cost_the_user_profile() {
    let home = Home::new();
    let (mut installer, base, _dock) = activate_mixed(&home);
    let next = install(&home, &mut installer, "dev.example.midnight", "2.0.0");
    let archive = installer.package(&base).unwrap().unwrap().archive_path;
    drop(installer);
    fs::write(home.paths.database_file(), b"not a database").unwrap();
    make_writable(&archive);
    fs::write(&archive, b"other bytes").unwrap();

    let mut installer = home.open();
    assert!(installer.package(&base).unwrap().is_none());
    assert_eq!(installer.profile_state("work").unwrap(), None);
    installer.use_theme(&next).unwrap();
    let state = installer.profile_state("work").unwrap().unwrap();
    assert_eq!(state.profile.surfaces, mixed().surfaces);
}

#[test]
fn an_edit_made_before_the_files_are_written_is_reported_and_kept() {
    let home = Home::new();
    let (mut installer, base, _dock) = activate_mixed(&home);
    let next = install(&home, &mut installer, "dev.example.midnight", "2.0.0");
    let path = file(&home, "work", PROFILE_FILE);
    for (round, target) in [&next, &base].into_iter().enumerate() {
        installer.set_fault_injector(|point| point == FaultPoint::ActivateBeforeFiles);
        installer.use_theme(target).unwrap_err();
        let codes = |installer: &Installer| -> Vec<ProfileNoticeCode> {
            let state = installer.profile_state("work").unwrap().unwrap();
            state.notices.iter().map(|n| n.code).collect()
        };
        // What Glint wrote before is no edit.
        assert_eq!(codes(&installer), [ProfileNoticeCode::FilesNotWritten]);
        let edit = handwritten("work").replace("Mine", &format!("Edit {round}"));
        fs::write(&path, &edit).unwrap();
        assert_eq!(
            codes(&installer),
            [
                ProfileNoticeCode::FilesNotWritten,
                ProfileNoticeCode::FileIgnored
            ]
        );
        drop(installer);

        installer = home.open();
        let kept = format!("profile.json.kept-{round}");
        assert_eq!(
            installer.startup_recovery().kept_profile_files,
            [format!("work/{kept}")]
        );
        assert_eq!(read(&file(&home, "work", &kept)), edit);
        let state = installer.profile_state("work").unwrap().unwrap();
        assert!(state.notices.is_empty(), "{:?}", state.notices);
        assert_eq!(state.profile.name, "Work");
    }
    // The second copy did not replace the first.
    assert!(read(&file(&home, "work", "profile.json.kept-0")).contains("Edit 0"));
}

#[test]
fn a_file_that_cannot_be_replaced_does_not_fail_a_committed_activation() {
    let home = Home::new();
    let (mut installer, ..) = activate_mixed(&home);
    let next = install(&home, &mut installer, "dev.example.midnight", "2.0.0");
    let lock = file(&home, "work", PROFILE_LOCK_FILE);
    fs::remove_file(&lock).unwrap();
    fs::create_dir_all(lock.join("in-the-way")).unwrap();

    let activated = installer.use_theme(&next).unwrap();
    assert_eq!(activated.warnings.len(), 1, "{:?}", activated.warnings);
    assert!(activated.warnings[0].contains("could not be written"));
    let active = installer.active_theme().unwrap().unwrap();
    assert_eq!(active.package_digest, next);
    let state = installer.profile_state("work").unwrap().unwrap();
    assert_eq!(state.notices[0].code, ProfileNoticeCode::FilesNotWritten);
    let base = state.profile.base_theme.unwrap();
    assert_eq!(base.key.id(), "dev.example.midnight");
    drop(installer);

    fs::remove_dir_all(&lock).unwrap();
    let installer = home.open();
    let state = installer.profile_state("work").unwrap().unwrap();
    assert!(state.notices.is_empty(), "{:?}", state.notices);
    assert_eq!(parse_profile_lock(&read(&lock)).unwrap(), state.lock);
}

#[test]
fn a_file_that_says_the_same_keeps_its_layout() {
    let home = Home::new();
    let (mut installer, base, _dock) = activate_mixed(&home);
    let path = file(&home, "work", PROFILE_FILE);
    let own = handwritten("work").replace("Mine", "Work");
    fs::write(&path, &own).unwrap();
    let activated = installer.use_theme(&base).unwrap();
    assert!(activated.warnings.is_empty(), "{:?}", activated.warnings);
    assert_eq!(read(&path), own);
}

#[test]
fn safe_mode_ignores_what_is_on_disk_and_leaves_the_profile_alone() {
    let home = Home::new();
    let (mut installer, ..) = activate_mixed(&home);
    let before = read(&file(&home, "work", PROFILE_FILE));
    let staged = home.stage(&installer, "dev.example.midnight", "2.0.0");
    let other = installer
        .install_with(
            staged.candidate,
            staged.origin,
            &InstallOptions::activate("safe-mode"),
        )
        .unwrap();
    fs::write(
        file(&home, "safe-mode", PROFILE_FILE),
        before.replace("\"work\"", "\"safe-mode\""),
    )
    .unwrap();
    let state = installer.profile_state("safe-mode").unwrap().unwrap();
    assert!(state.profile.surfaces.is_empty());
    assert_eq!(state.lock.packages.len(), 1);
    assert_eq!(read(&file(&home, "work", PROFILE_FILE)), before);

    // A whole profile can never take the safe-mode ID.
    let mut plan = ApplyPlan::new("safe-mode", &other.digest);
    plan.profile = Some(Profile::new("safe-mode", "Mine").unwrap());
    let error = installer
        .apply(&plan, &mut NoSurfaces, &mut [])
        .unwrap_err();
    assert_eq!(
        error.install_error().unwrap().code(),
        ErrorCode::ProfileInvalid
    );
}

#[test]
fn a_recreated_database_takes_the_lock_back_with_its_pins() {
    let home = Home::new();
    let (installer, base, dock) = activate_mixed(&home);
    let lock = read(&file(&home, "work", PROFILE_LOCK_FILE));
    drop(installer);
    fs::write(home.paths.database_file(), b"not a database").unwrap();

    let mut installer = home.open();
    assert!(installer.startup_recovery().database_recovered);
    let state = installer.profile_state("work").unwrap().unwrap();
    assert_eq!(state.profile, mixed());
    assert_eq!(state.lock.to_json_string(), lock);
    for digest in [&base, &dock] {
        assert_eq!(
            installer.remove(digest).unwrap_err().code(),
            ErrorCode::InUse
        );
    }
}

fn make_writable(path: &Path) {
    let mut permissions = fs::metadata(path).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(path, permissions).unwrap();
}

#[test]
fn verification_finds_every_kind_of_change_to_a_store_entry() {
    let home = Home::new();
    let mut installer = home.open();
    let digest = install(&home, &mut installer, BASE, "1.0.0");
    let package = installer.package(&digest).unwrap().unwrap();
    installer.verify(&digest).unwrap();
    // It needs no space to extract to, so a full disk is not a damaged entry.
    fs::remove_dir(home.paths.staging_dir()).unwrap();
    installer.verify(&digest).unwrap();
    let corrupt = |installer: &Installer, what: &str| {
        let error = installer.verify(&digest).unwrap_err();
        assert_eq!(error.code(), ErrorCode::StoreCorrupt, "{what}: {error}");
    };

    let panel = package.path.join("dist").join("panel").join("index.html");
    let original = fs::read(&panel).unwrap();
    make_writable(&panel);
    fs::write(&panel, "<!doctype html><html><body>evil</body></html>").unwrap();
    corrupt(&installer, "changed file");
    fs::write(&panel, original).unwrap();
    installer.verify(&digest).unwrap();

    let extra = package.path.join("dist").join("extra.js");
    make_writable(extra.parent().unwrap());
    fs::write(&extra, "1").unwrap();
    corrupt(&installer, "added file");
    fs::remove_file(&extra).unwrap();
    installer.verify(&digest).unwrap();

    make_writable(&package.archive_path);
    fs::write(&package.archive_path, b"other bytes").unwrap();
    corrupt(&installer, "changed archive");

    let missing = "c".repeat(64);
    assert_eq!(
        installer.verify(&missing).unwrap_err().code(),
        ErrorCode::NotInstalled
    );
}
