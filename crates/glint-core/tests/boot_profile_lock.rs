//! Boot through the resolver and the lock (COR-011): a mixed-surface
//! profile is presented, its lock is deterministic, its releases are
//! protected, and drift falls back with diagnostics and an offer.
//!
//! Run with `cargo test -p glint-core --test boot_profile_lock`.

mod support;

use glint_core::{Daemon, HeadlessBackend, OperationError, ThemeOperation, warnings};
use glint_installer::Installer;
use support::*;

#[test]
fn a_mixed_profile_boots_its_lock_is_deterministic_and_protects_its_releases() {
    let home = Home::new();
    let (mono, glass) = home.activate_mix();
    let other = Home::new();
    other.activate_mix();
    assert_eq!(home.lock_text("work"), other.lock_text("work"));

    let backend = HeadlessBackend::new();
    let mut runtime = home.runtime(Daemon::new(host(SHOWN)), &backend);
    let ready = runtime.start().unwrap();
    assert_eq!(
        entries(&ready.theme),
        [
            ("dock", "dev.example.glassdock/dock.html"),
            ("panel", "dev.example.mono/panel.html"),
        ]
    );
    assert_eq!(backend.open_surfaces(), ["dock", "panel"]);
    for digest in [mono, glass] {
        let error = runtime
            .perform(ThemeOperation::Remove {
                theme: digest,
                fallback: false,
            })
            .unwrap_err();
        let OperationError::Daemon(error) = error else {
            panic!("expected the daemon's refusal");
        };
        assert_eq!(
            error.install_error().unwrap().code().as_str(),
            "GLINT_INSTALL_IN_USE"
        );
    }
}

#[test]
fn lock_drift_boots_the_fallback_with_diagnostics_and_offers_a_migration() {
    let home = Home::new();
    let (mono, _) = home.activate_mix();
    let locked = home.lock_text("work");
    // The base release is replaced by another build of the same version.
    {
        let installer = Installer::open(&home.paths).unwrap();
        installer
            .storage()
            .connection()
            .execute("DELETE FROM packages WHERE digest = ?1", [&mono])
            .unwrap();
    }
    let entry = home.paths.store_dir().join(&mono);
    glint_package::unseal_package_dir(&entry).unwrap();
    std::fs::rename(&entry, home.tmp.path().join("moved-away")).unwrap();
    let backend = HeadlessBackend::new();
    let mut runtime = home.runtime(Daemon::new(host(SHOWN)), &backend);
    let ready = runtime.start().unwrap();
    assert_eq!(ready.theme.theme_id, "official.default");
    let found = support::warnings(runtime.events());
    assert!(
        found
            .iter()
            .any(|(code, message)| *code == warnings::PROFILE_FINDING
                && message.starts_with("GLINT_LOCK_NOT_INSTALLED"))
    );
    // Nothing installed can replace it yet, so there is nothing to offer.
    assert!(
        !found
            .iter()
            .any(|(code, _)| *code == warnings::LOCK_MIGRATION_OFFERED)
    );

    // Another build of that version arrives. It is not used by itself.
    home.import(&mut runtime, MONO, "1.0.0", &["panel"], &[]);
    let theme = &runtime.ready_report().unwrap().theme;
    assert!(theme.is_fallback());
    assert_eq!(home.lock_text("work"), locked, "never re-pinned silently");
    let found = support::warnings(runtime.events());
    assert!(
        found
            .iter()
            .any(|(code, message)| *code == warnings::THEME_FALLBACK
                && message.starts_with("lock-drift: "))
    );
    assert!(
        found
            .iter()
            .any(|(code, message)| *code == warnings::LOCK_MIGRATION_OFFERED
                && message.contains(MONO))
    );

    // Using it is the user's decision.
    let report = runtime
        .perform(ThemeOperation::Use { theme: MONO.into() })
        .unwrap();
    let theme = report.theme.unwrap();
    assert!(!theme.is_fallback());
    assert_eq!(theme.resolution.migration, None);
    assert_ne!(home.lock_text("work"), locked);
    assert!(
        support::warnings(runtime.events())
            .iter()
            .any(|(code, _)| *code == warnings::LOCK_REPINNED)
    );
}
