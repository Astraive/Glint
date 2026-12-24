//! The daemon resolves profiles at boot through their lock (COR-011) and
//! never presents a release it could not verify (COR-005).
//!
//! Run with `cargo test -p glint-daemon --test profile_lock`.

mod support;

use std::fs;

use glint_daemon::{
    ApplyRequest, ApplyTarget, Daemon, DaemonService, FallbackReason, ThemeOperation, ThemeOrigin,
    ThemeSelection,
};
use glint_installer::{Installer, SurfaceHost};
use glint_profiles::{ResolveCode, SurfaceReport};
use glint_schema::parse_profile_lock;
use support::*;

const SHOWN: &[&str] = &["surface.panel", "surface.dock"];

struct NoSurfaces;

impl SurfaceHost for NoSurfaces {
    fn stage(&mut self, _profile: &str, _digest: &str) -> Result<(), String> {
        Ok(())
    }
    fn promote(&mut self) {}
    fn discard(&mut self) {}
}

/// Boot, activate the mixed profile and shut down again.
fn activate_mix(home: &Home) {
    let mut daemon = Daemon::new(host(SHOWN));
    boot(&mut daemon, &home.paths);
    let plan = daemon
        .plan_apply(ApplyRequest::new(ApplyTarget::Profile(Box::new(mix()))))
        .unwrap();
    assert!(plan.native.is_empty());
    daemon.apply(plan, false, &mut NoSurfaces).unwrap();
    daemon.shutdown().unwrap();
}

fn codes(selection: &ThemeSelection) -> Vec<&'static str> {
    selection
        .resolution
        .warnings
        .iter()
        .map(|warning| warning.code)
        .collect()
}

/// What was decided for one surface.
fn report<'a>(selection: &'a ThemeSelection, surface: &str) -> &'a SurfaceReport {
    selection
        .resolution
        .surfaces
        .iter()
        .find(|report| report.surface == surface)
        .unwrap()
}

#[test]
fn boot_resolves_a_mixed_profile_through_its_lock() {
    let home = Home::new();
    let (mono, glass) = home.install_mix();
    activate_mix(&home);

    let mut daemon = Daemon::new(host(SHOWN));
    let selection = boot(&mut daemon, &home.paths);
    match &selection.origin {
        ThemeOrigin::Installed {
            profile_id, digest, ..
        } => {
            assert_eq!(profile_id, "work");
            assert_eq!(digest, &mono);
        }
        other => panic!("expected the profile, got {other:?}"),
    }
    assert_eq!(
        presented(&selection),
        [
            ("dock", "dev.example.glassdock/dock.html"),
            ("panel", "dev.example.mono/panel.html"),
        ]
    );
    let resolution = &selection.resolution;
    assert!(resolution.warnings.is_empty(), "{:?}", resolution.warnings);
    assert!(resolution.diagnostics.is_empty());
    assert_eq!(resolution.migration, None);
    let dock = resolution
        .surfaces
        .iter()
        .find(|report| report.surface == "dock")
        .unwrap();
    assert_eq!(dock.source.as_deref(), Some("dev.example.mono@1.0.0"));
    assert_eq!(
        dock.override_theme.as_deref(),
        Some("dev.example.glassdock@1.1.0")
    );
    assert_eq!(dock.host, "test");
    assert_eq!(dock.capability, "supported");
    assert_eq!(dock.fallback, None);

    // Both releases are pinned, so neither can be removed.
    for digest in [&mono, &glass] {
        let error = daemon
            .theme_operation(ThemeOperation::Remove {
                theme: digest.clone(),
                fallback: false,
            })
            .unwrap_err();
        assert_eq!(
            error.install_error().unwrap().code().as_str(),
            "GLINT_INSTALL_IN_USE"
        );
    }
}

#[test]
fn a_surface_the_host_cannot_show_is_skipped_with_its_reason() {
    let home = Home::new();
    home.install_mix();
    activate_mix(&home);
    let mut daemon = Daemon::new(host(&["surface.panel"]));
    let selection = boot(&mut daemon, &home.paths);
    assert_eq!(
        presented(&selection),
        [("panel", "dev.example.mono/panel.html")]
    );
    assert_eq!(selection.skipped.len(), 1);
    assert_eq!(selection.skipped[0].id, "dock");
    assert_eq!(selection.skipped[0].capability.as_str(), "surface.dock");
    let dock = report(&selection, "dock");
    assert_eq!(dock.surface, "dock");
    assert_eq!(dock.capability, "unknown-capability");
}

#[test]
fn a_tampered_base_theme_falls_back_to_the_default_and_says_why() {
    let home = Home::new();
    let (mono, _) = home.install_mix();
    activate_mix(&home);
    tamper(
        &home
            .paths
            .store_dir()
            .join(&mono)
            .join("root")
            .join(MONO)
            .join("panel.html"),
    );
    let mut daemon = Daemon::new(host(SHOWN));
    let selection = boot(&mut daemon, &home.paths);
    assert_eq!(selection.theme_id, "official.default");
    match &selection.origin {
        ThemeOrigin::BundledDefault {
            reason: reason @ FallbackReason::IntegrityFailed { digest, detail },
        } => {
            assert_eq!(digest, &mono);
            assert!(detail.contains("changed"), "{detail}");
            assert_eq!(reason.as_str(), "integrity-failed");
        }
        other => panic!("expected an integrity fallback, got {other:?}"),
    }
    // Nothing of the tampered release is presented; the intact override is.
    assert_eq!(
        presented(&selection),
        [
            ("dock", "dev.example.glassdock/dock.html"),
            ("panel", "dist/panel/index.html"),
        ]
    );
}

#[test]
fn a_tampered_override_falls_back_to_the_base_theme_only_for_its_surface() {
    let home = Home::new();
    let (_, glass) = home.install_mix();
    activate_mix(&home);
    // The archive itself, not the extracted tree.
    tamper(&home.paths.store_dir().join(&glass).join("source.glint"));
    let mut daemon = Daemon::new(host(SHOWN));
    let selection = boot(&mut daemon, &home.paths);
    assert!(!selection.is_fallback());
    assert_eq!(
        presented(&selection),
        [
            ("dock", "dev.example.mono/dock.html"),
            ("panel", "dev.example.mono/panel.html"),
        ]
    );
    let fallback = report(&selection, "dock").fallback.as_ref().unwrap();
    assert_eq!(fallback.from, "dev.example.glassdock@1.1.0");
    assert_eq!(fallback.reason, "corrupt");
    assert_eq!(fallback.to.as_deref(), Some("dev.example.mono@1.0.0"));
    assert!(
        selection
            .resolution
            .diagnostics
            .iter()
            .any(|d| d.code == ResolveCode::FallbackToBase)
    );
}

/// The store loses a pinned release and another build of the same version
/// takes its place. Boot must neither load it nor lock it silently.
#[test]
fn lock_drift_falls_back_and_offers_a_migration_the_user_can_accept() {
    let home = Home::new();
    let (_, glass) = home.install_mix();
    activate_mix(&home);
    let lock_file = home.paths.profile_dir("work").join("profile.lock");
    let locked = fs::read_to_string(&lock_file).unwrap();

    // Forget the pinned release behind Glint's back, then install other
    // bytes under the same ID and version.
    {
        let installer = Installer::open(&home.paths).unwrap();
        installer
            .storage()
            .connection()
            .execute("DELETE FROM packages WHERE digest = ?1", [&glass])
            .unwrap();
    }
    let entry = home.paths.store_dir().join(&glass);
    glint_package::remove_package_dir(&entry).unwrap();
    let rebuilt = home.install(GLASS, "1.1.0", &["dock"], &[]);
    assert_ne!(rebuilt, glass);

    let mut daemon = Daemon::new(host(SHOWN));
    let selection = boot(&mut daemon, &home.paths);
    assert_eq!(
        presented(&selection)[0],
        ("dock", "dev.example.mono/dock.html")
    );
    assert_eq!(
        report(&selection, "dock").fallback.as_ref().unwrap().reason,
        "digest-mismatch"
    );
    assert_eq!(codes(&selection), ["GLINT_LOCK_DIGEST_MISMATCH"]);
    let migration = selection.resolution.migration.as_ref().unwrap();
    assert_eq!(migration.profile_id, "work");
    assert_eq!(migration.changes.len(), 1);
    let change = &migration.changes[0];
    assert_eq!(change.key.id(), GLASS);
    assert!(
        change
            .pinned
            .as_ref()
            .unwrap()
            .digest
            .as_str()
            .ends_with(&glass)
    );
    assert!(
        change
            .installed
            .as_ref()
            .unwrap()
            .digest
            .as_str()
            .ends_with(&rebuilt)
    );
    assert_eq!(
        fs::read_to_string(&lock_file).unwrap(),
        locked,
        "never re-pinned silently"
    );

    // Activating a theme in the profile accepts it.
    daemon
        .theme_operation(ThemeOperation::Use { theme: MONO.into() })
        .unwrap();
    let lock = parse_profile_lock(&fs::read_to_string(&lock_file).unwrap()).unwrap();
    assert!(
        lock.packages
            .iter()
            .any(|release| release.digest.as_str().ends_with(&rebuilt))
    );
    let selection = daemon.select_theme().unwrap();
    assert_eq!(
        presented(&selection)[0].1,
        "dev.example.glassdock/dock.html"
    );
    assert_eq!(selection.resolution.migration, None);
}

#[test]
fn a_hand_edited_profile_is_honoured_only_as_far_as_the_lock_allows() {
    let home = Home::new();
    home.install_mix();
    home.install("dev.example.extra", "0.1.0", &["panel"], &[]);
    activate_mix(&home);
    let file = home.paths.profile_dir("work").join("profile.json");
    let mut edited = mix();
    edited.surfaces.insert(
        "panel".into(),
        glint_schema::ThemeRef::new(
            glint_schema::PackageKey::new(glint_schema::PackageKind::Theme, "dev.example.extra")
                .unwrap(),
            "0.1.0".parse().unwrap(),
        ),
    );
    fs::write(&file, edited.to_json_string()).unwrap();

    let mut daemon = Daemon::new(host(SHOWN));
    let selection = boot(&mut daemon, &home.paths);
    // Installed, but never locked: not loaded, reported, and offered.
    assert_eq!(presented(&selection)[1].1, "dev.example.mono/panel.html");
    assert_eq!(codes(&selection), ["GLINT_PROFILE_LOCK_UNLOCKED"]);
    let migration = selection.resolution.migration.as_ref().unwrap();
    assert_eq!(migration.changes[0].key.id(), "dev.example.extra");
    assert_eq!(migration.changes[0].pinned, None);
}

/// The user's layout is what the shell is given to show (PRF-001).
#[test]
fn the_users_layout_reaches_the_presented_surfaces() {
    let home = Home::new();
    home.install_mix();
    activate_mix(&home);
    let file = home.paths.profile_dir("work").join("profile.json");
    let edited = mix().to_json_string().replacen(
        "{\n",
        "{\n  \"layout\": { \"panel\": { \"anchor\": \"bottom\" } },\n",
        1,
    );
    fs::write(&file, edited).unwrap();

    let mut daemon = Daemon::new(host(SHOWN));
    let selection = boot(&mut daemon, &home.paths);
    assert!(codes(&selection).is_empty(), "{:?}", codes(&selection));
    let panel = &selection.surfaces[1];
    assert_eq!(panel.id, "panel");
    assert_eq!(panel.placement.anchor, Some(glint_surfaces::Anchor::Bottom));
}

#[test]
fn a_profile_that_cannot_be_read_uses_the_last_known_good_one() {
    let home = Home::new();
    home.install_mix();
    activate_mix(&home);
    fs::write(
        home.paths.profile_dir("work").join("profile.json"),
        "{ truncated",
    )
    .unwrap();
    let mut daemon = Daemon::new(host(SHOWN));
    let selection = boot(&mut daemon, &home.paths);
    assert_eq!(
        presented(&selection)[0].1,
        "dev.example.glassdock/dock.html"
    );
    assert_eq!(codes(&selection), ["GLINT_PROFILE_FILE_REJECTED"]);
}

/// Safe-mode guarantee: even a damaged committed profile ends in the
/// default theme with a reason, not in a failed boot.
#[test]
fn any_failure_to_load_the_profile_selects_the_default_theme() {
    let home = Home::new();
    home.install_mix();
    activate_mix(&home);
    {
        let installer = Installer::open(&home.paths).unwrap();
        installer
            .storage()
            .connection()
            .execute("UPDATE profile_documents SET lock_json = 'x'", [])
            .unwrap();
    }
    let mut daemon = Daemon::new(host(SHOWN));
    let selection = boot(&mut daemon, &home.paths);
    assert_eq!(
        presented(&selection),
        [
            ("dock", "dist/dock/index.html"),
            ("panel", "dist/panel/index.html"),
        ]
    );
    match &selection.origin {
        ThemeOrigin::BundledDefault { reason } => {
            assert_eq!(reason.as_str(), "profile-unusable", "{reason}");
        }
        other => panic!("expected the default theme, got {other:?}"),
    }
    // Safe mode still works from there.
    daemon.theme_operation(ThemeOperation::SafeMode).unwrap();
    assert!(!daemon.select_theme().unwrap().is_fallback());
}

/// The apply replaces a damaged committed copy instead of failing on it, and
/// starts from the user's file, which is still good.
#[test]
fn a_damaged_committed_copy_does_not_block_theme_use() {
    for damage in ["lock_json = 'x'", "profile_json = 'x', lock_json = 'x'"] {
        let home = Home::new();
        home.install_mix();
        activate_mix(&home);
        {
            let installer = Installer::open(&home.paths).unwrap();
            installer
                .storage()
                .connection()
                .execute(&format!("UPDATE profile_documents SET {damage}"), [])
                .unwrap();
        }
        let mut daemon = Daemon::new(host(SHOWN));
        assert!(boot(&mut daemon, &home.paths).is_fallback(), "{damage}");
        let plan = daemon
            .plan_apply(ApplyRequest::new(ApplyTarget::Theme(MONO.into())))
            .unwrap();
        daemon.apply(plan, false, &mut NoSurfaces).unwrap();
        let selection = daemon.select_theme().unwrap();
        assert!(!selection.is_fallback(), "{damage}");
        assert_eq!(
            presented(&selection)[0].1,
            "dev.example.glassdock/dock.html"
        );
        assert!(codes(&selection).is_empty(), "{:?}", codes(&selection));
    }
}

/// A release that cannot be read is not presented either, but it is not
/// called tampered with.
#[test]
fn an_unreadable_base_theme_falls_back_with_its_own_reason() {
    let home = Home::new();
    let (mono, _) = home.install_mix();
    activate_mix(&home);
    make_unreadable(&home.paths.store_dir().join(&mono).join("source.glint"));
    let mut daemon = Daemon::new(host(SHOWN));
    let selection = boot(&mut daemon, &home.paths);
    assert_eq!(selection.theme_id, "official.default");
    let ThemeOrigin::BundledDefault { reason } = &selection.origin else {
        panic!("expected the default theme, got {:?}", selection.origin);
    };
    assert_eq!(reason.as_str(), "package-unreadable", "{reason}");
}

/// A real version 5 database, made by the migrations of that version, with
/// an active profile.
#[test]
fn a_version_5_database_is_upgraded_with_its_active_profile() {
    let home = Home::new();
    let (mono, _) = home.install_mix();
    // The store stays, its index is rebuilt from it.
    fs::remove_file(home.paths.database_file()).unwrap();
    {
        let storage = glint_storage::Storage::open_with_migrations(
            &home.paths,
            &glint_storage::MIGRATIONS[..5],
        )
        .unwrap();
        assert_eq!(storage.schema_version(), 5);
        // Written by hand: this build's own writer needs later tables.
        storage
            .connection()
            .execute_batch(&format!(
                "INSERT INTO profiles (profile_id, display_name, base_digest, revision, updated_at)
                      VALUES ('work', 'work', '{mono}', 2, 0);
                 INSERT INTO active_profile (singleton, profile_id, activated_at)
                      VALUES (1, 'work', 0);"
            ))
            .unwrap();
        storage.write_active_record().unwrap();
    }
    let mut daemon = Daemon::new(host(SHOWN));
    let selection = boot(&mut daemon, &home.paths);
    match &selection.origin {
        ThemeOrigin::Installed {
            profile_id,
            digest,
            revision,
            ..
        } => {
            assert_eq!((profile_id.as_str(), digest, *revision), ("work", &mono, 2));
        }
        other => panic!("expected the profile, got {other:?}"),
    }
    assert!(codes(&selection).is_empty(), "{:?}", codes(&selection));
    let installer = daemon.installer().unwrap();
    assert_eq!(
        installer.storage().schema_version(),
        glint_storage::latest_schema_version()
    );
    let state = installer.profile_state("work").unwrap().unwrap();
    assert_eq!(state.profile.base_theme.unwrap().key.id(), MONO);
    assert_eq!(state.lock.packages.len(), 1);
}

#[test]
fn a_theme_activated_by_an_older_version_gets_its_lock_on_the_next_open() {
    let home = Home::new();
    let (mono, _) = home.install_mix();
    {
        let mut storage = glint_storage::Storage::open(&home.paths).unwrap();
        storage.set_active_theme("default", &mono).unwrap();
    }
    let mut daemon = Daemon::new(host(SHOWN));
    let selection = boot(&mut daemon, &home.paths);
    assert!(!selection.is_fallback());
    assert_eq!(selection.theme_id, MONO);
    let text = fs::read_to_string(home.paths.profile_dir("default").join("profile.lock")).unwrap();
    let lock = parse_profile_lock(&text).unwrap();
    assert_eq!(lock.packages.len(), 1);
    assert!(lock.packages[0].digest.as_str().ends_with(&mono));
}

#[test]
fn an_override_that_needs_what_the_host_lacks_is_refused_but_not_the_profile() {
    let home = Home::new();
    home.install(MONO, "1.0.0", &["panel", "dock"], &[]);
    home.install(GLASS, "1.1.0", &["dock"], &["system.audio.read"]);
    // Activated where audio was available ...
    let mut daemon = Daemon::new(host(&[
        "surface.panel",
        "surface.dock",
        "system.audio.read",
    ]));
    boot(&mut daemon, &home.paths);
    let plan = daemon
        .plan_apply(ApplyRequest::new(ApplyTarget::Profile(Box::new(mix()))))
        .unwrap();
    daemon.apply(plan, false, &mut NoSurfaces).unwrap();
    daemon.shutdown().unwrap();
    // ... and booted where it is not.
    let mut daemon = Daemon::new(host(SHOWN));
    let selection = boot(&mut daemon, &home.paths);
    assert!(!selection.is_fallback());
    let dock = report(&selection, "dock");
    assert_eq!(dock.fallback.as_ref().unwrap().reason, "capability-refused");
    assert_eq!(presented(&selection)[0].1, "dev.example.mono/dock.html");
}
