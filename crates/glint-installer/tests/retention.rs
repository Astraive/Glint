//! Retention and guarded removal (INS-009): a release stays installed while a
//! profile needs it or the user pinned it, removal checks that first and names
//! the profiles, and removing one that is used is an explicit act that gives
//! those profiles the default theme.
//!
//! Run with `cargo test -p glint-installer --test retention`.

mod support;

use std::fs;

use glint_installer::{
    ApplyPlan, BundledTheme, ErrorCode, FaultPoint, InstallError, InstallOptions, InstalledPackage,
    Installer, SurfaceHost,
};
use glint_schema::parse_profile;
use support::Home;

const ID: &str = "dev.example.midnight";
const OTHER: &str = "dev.example.dock";

/// The bundled default theme, from a synthetic archive.
fn bundled(home: &Home) -> BundledTheme {
    let archive = fs::read(home.archive("official.default", "0.1.0")).unwrap();
    BundledTheme::new(Box::leak(archive.into_boxed_slice()))
}

fn install(home: &Home, installer: &mut Installer, id: &str, version: &str) -> InstalledPackage {
    let staged = home.stage(installer, id, version);
    installer.install(staged.candidate, staged.origin).unwrap()
}

fn users(error: &InstallError) -> &[String] {
    match error {
        InstallError::InUse { profiles, .. } => profiles,
        other => panic!("expected a refusal because of profiles, got {other}"),
    }
}

struct NoSurfaces;

impl SurfaceHost for NoSurfaces {
    fn stage(&mut self, _profile: &str, _digest: &str) -> Result<(), String> {
        Ok(())
    }
    fn promote(&mut self) {}
    fn discard(&mut self) {}
}

#[test]
fn an_old_version_stays_until_no_profile_needs_it() {
    let home = Home::new();
    let mut installer = home.open();
    let old = home.stage(&installer, ID, "1.0.0");
    let old = installer
        .install_with(old.candidate, old.origin, &InstallOptions::activate("work"))
        .unwrap();
    // A newer version is installed and used elsewhere.
    let new = install(&home, &mut installer, ID, "2.0.0");
    installer.activate("home", &new.digest).unwrap();

    let refused = installer.remove(&old.digest).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::InUse);
    assert_eq!(users(&refused), ["work"]);
    assert!(refused.to_string().contains("work"), "{refused}");
    // It is still the release the profile was locked to, also after a restart.
    drop(installer);
    let mut installer = home.open();
    installer.verify(&old.digest).unwrap();
    assert_eq!(installer.profiles_using(&old.digest).unwrap(), ["work"]);

    installer.activate("work", &new.digest).unwrap();
    assert!(installer.profiles_using(&old.digest).unwrap().is_empty());
    assert!(
        installer.package(&old.digest).unwrap().is_some(),
        "nothing is removed by itself"
    );
    installer.remove(&old.digest).unwrap();
    assert_eq!(home.store_entries(), [new.digest]);
}

#[test]
fn a_pinned_release_stays_even_when_nothing_uses_it() {
    let home = Home::new();
    let mut installer = home.open();
    let kept = install(&home, &mut installer, ID, "1.0.0");
    assert!(!kept.pinned);
    assert!(installer.set_pinned(&kept.digest, true).unwrap().pinned);
    drop(installer);

    let mut installer = home.open();
    let bundled = bundled(&home);
    assert!(installer.package(&kept.digest).unwrap().unwrap().pinned);
    for refused in [
        installer.remove(&kept.digest),
        installer
            .remove_with_fallback(&kept.digest, &bundled)
            .map(drop),
    ] {
        assert_eq!(refused.unwrap_err().code(), ErrorCode::Pinned);
    }
    // Installing it again changes neither the pin nor the release.
    let again = install(&home, &mut installer, ID, "1.0.0");
    assert_eq!(again.digest, kept.digest);
    assert!(installer.package(&kept.digest).unwrap().unwrap().pinned);

    installer.set_pinned(&kept.digest, false).unwrap();
    installer.remove(&kept.digest).unwrap();
    assert_eq!(
        installer.set_pinned(&kept.digest, true).unwrap_err().code(),
        ErrorCode::NotInstalled
    );
}

#[test]
fn removing_a_used_release_gives_its_profiles_the_default_theme() {
    let home = Home::new();
    let mut installer = home.open();
    let bundled = bundled(&home);
    let removed = install(&home, &mut installer, ID, "1.0.0");
    let other = install(&home, &mut installer, OTHER, "1.0.0");
    // `away` has it as base theme; `work`, the active one, only as its dock.
    installer.activate("away", &removed.digest).unwrap();
    let mut work = ApplyPlan::new("work", &other.digest);
    work.profile = Some(
        parse_profile(&format!(
            r#"{{
  "schemaVersion": 1, "id": "work", "name": "Work",
  "baseTheme": {{ "id": "{OTHER}", "version": "1.0.0" }},
  "surfaces": {{ "dock": {{ "theme": "{ID}", "version": "1.0.0" }} }}
}}"#
        ))
        .unwrap(),
    );
    installer.apply(&work, &mut NoSurfaces, &mut []).unwrap();
    let refused = installer.remove(&removed.digest).unwrap_err();
    assert_eq!(users(&refused), ["away", "work"]);

    let outcome = installer
        .remove_with_fallback(&removed.digest, &bundled)
        .unwrap();
    assert_eq!(outcome.moved_profiles, ["away", "work"]);
    assert!(outcome.warnings.is_empty(), "{:?}", outcome.warnings);
    assert!(installer.package(&removed.digest).unwrap().is_none());

    // The active profile is still active and keeps its own base theme.
    let active = installer.active_theme().unwrap().unwrap();
    assert_eq!(active.profile_id, "work");
    assert_eq!(active.package_digest, other.digest);
    let work = installer.profile_state("work").unwrap().unwrap();
    assert!(work.profile.surfaces.is_empty());
    assert!(work.notices.is_empty(), "{:?}", work.notices);
    // The other one got the default theme, without becoming active.
    let away = installer.profile_state("away").unwrap().unwrap();
    let base = away.profile.base_theme.unwrap();
    assert_eq!(base.key.id(), "official.default");
    assert_eq!(
        installer.profiles_using(&bundled.digest()).unwrap(),
        ["away"]
    );
    drop(installer);
    let installer = home.open();
    assert!(installer.startup_recovery().is_clean());
    assert!(installer.startup_recovery().missing_entries.is_empty());
}

#[test]
fn a_removal_that_fails_after_the_profiles_moved_names_them() {
    let home = Home::new();
    let mut installer = home.open();
    let bundled = bundled(&home);
    let kept = install(&home, &mut installer, ID, "1.0.0");
    installer.activate("away", &kept.digest).unwrap();
    installer.set_fault_injector(|point| point == FaultPoint::RemoveAfterJournal);
    let failed = installer
        .remove_with_fallback(&kept.digest, &bundled)
        .unwrap_err();
    let InstallError::NotRemoved { moved_profiles, .. } = &failed else {
        panic!("expected the moved profiles, got {failed}");
    };
    assert_eq!(moved_profiles, &["away"]);
    assert_eq!(failed.code(), ErrorCode::Interrupted);
    let text = failed.to_string();
    assert!(text.ends_with("no longer use it: away"), "{text}");
    assert!(text.starts_with("GLINT_INSTALL_INTERRUPTED: "), "{text}");
    assert!(installer.package(&kept.digest).unwrap().is_some());
    assert_eq!(
        installer.active_theme().unwrap().unwrap().package_digest,
        bundled.digest()
    );
}

#[test]
fn the_default_theme_has_no_fallback() {
    let home = Home::new();
    let mut installer = home.open();
    let bundled = bundled(&home);
    installer.safe_mode(&bundled).unwrap();
    let refused = installer
        .remove_with_fallback(&bundled.digest(), &bundled)
        .unwrap_err();
    assert_eq!(users(&refused), ["safe-mode"]);
}
