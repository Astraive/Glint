//! Session boot with the last known-good profile (COR-005): releases are
//! verified before any surface is shown, and a tampered or missing package
//! falls back to the default theme with a diagnostic.
//!
//! Run with `cargo test -p glint-core --test boot`.

mod support;

use std::fs;

use glint_core::{CoreIpc, Daemon, HeadlessBackend, ShutdownReason, warnings};
use support::*;

#[test]
fn an_intact_profile_boots_without_a_warning_about_it() {
    let home = Home::new();
    home.activate_mix();
    let backend = HeadlessBackend::new();
    let mut runtime = home.runtime(Daemon::new(host(SHOWN)), &backend);
    let ready = runtime.start().unwrap();
    assert!(!ready.theme.is_fallback());
    assert_eq!(ready.theme.theme_id, MONO);
    assert_eq!(ready.shell.opened, ["dock", "panel"]);
    assert_eq!(backend.open_surfaces(), ["dock", "panel"]);
    let found = support::warnings(runtime.events());
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn a_tampered_package_triggers_the_default_theme_with_a_diagnostic() {
    let home = Home::new();
    let (mono, _) = home.activate_mix();
    tamper(&home.store_file(&mono, &[MONO, "panel.html"]));

    let backend = HeadlessBackend::new();
    let mut runtime = home.runtime(Daemon::new(host(SHOWN)), &backend);
    let ready = runtime.start().unwrap();
    assert_eq!(ready.theme.theme_id, "official.default");
    assert!(ready.theme.is_fallback());
    // No document of the tampered release reached the shell.
    assert!(
        entries(&ready.theme)
            .iter()
            .all(|(_, entry)| !entry.starts_with(MONO)),
        "{:?}",
        entries(&ready.theme)
    );
    assert!(entries(&ready.theme).contains(&("panel", "surfaces/panel/index.html")));
    // Clients are told what that means (INS-006).
    let ipc = CoreIpc::new();
    ipc.publish_ready(ready);
    let theme = ipc.hub().snapshot().1.theme.unwrap();
    assert_eq!(theme.failure.as_deref(), Some("hash-mismatch"));
    let found = support::warnings(runtime.events());
    let fallback = found
        .iter()
        .find(|(code, _)| *code == warnings::THEME_FALLBACK)
        .unwrap();
    assert!(fallback.1.starts_with("integrity-failed: "), "{fallback:?}");
    assert!(fallback.1.contains(&mono), "{fallback:?}");
    assert!(
        runtime
            .shutdown(ShutdownReason::Requested)
            .unwrap()
            .is_clean()
    );
}

#[test]
fn a_missing_package_triggers_the_default_theme_with_a_diagnostic() {
    let home = Home::new();
    let (mono, _) = home.activate_mix();
    // Someone emptied the store entry.
    let entry = home.paths.store_dir().join(&mono);
    glint_package::unseal_package_dir(&entry).unwrap();
    fs::rename(&entry, home.tmp.path().join("moved-away")).unwrap();

    let backend = HeadlessBackend::new();
    let mut runtime = home.runtime(Daemon::new(host(SHOWN)), &backend);
    let ready = runtime.start().unwrap();
    assert_eq!(ready.theme.theme_id, "official.default");
    assert!(ready.theme.is_fallback());
    assert!(
        support::warnings(runtime.events())
            .iter()
            .any(|(code, message)| *code == warnings::THEME_FALLBACK
                && message.contains("missing"))
    );
}

/// What the manager's Integrations and Settings pages read (MGR-009).
#[test]
fn clients_see_capability_states_and_the_settings_in_effect() {
    let home = Home::new();
    let mut runtime = home.runtime(Daemon::new(host(SHOWN)), &HeadlessBackend::new());
    let ipc = CoreIpc::new();
    ipc.publish_ready(runtime.start().unwrap());
    let snapshot = ipc.hub().snapshot().1;
    let states: Vec<(String, String)> = snapshot
        .capabilities
        .unwrap()
        .states
        .into_iter()
        .map(|capability| (capability.id, capability.state))
        .collect();
    assert_eq!(
        states,
        [
            ("surface.dock", "supported"),
            ("surface.panel", "supported")
        ]
        .map(|(id, state)| (id.to_owned(), state.to_owned()))
    );
    let settings = snapshot.config.unwrap().settings.unwrap();
    assert_eq!(settings.startup, "user-session");
    assert_eq!(settings.cache_ttl_seconds, 24 * 60 * 60);
    let [source] = settings.sources.as_slice() else {
        panic!("one source by default: {:?}", settings.sources);
    };
    assert!(source.default);
    assert_eq!(
        source.url,
        "https://github.com/Astraive/glint-library.git"
    );
}

#[test]
fn a_recreated_database_says_that_pins_are_gone() {
    let home = Home::new();
    let (mono, _) = home.activate_mix();
    fs::write(home.paths.database_file(), "not a database").unwrap();
    let mut runtime = home.runtime(Daemon::new(host(SHOWN)), &HeadlessBackend::new());
    runtime.start().unwrap();
    let found = support::warnings(runtime.events());
    let recovered = found
        .iter()
        .find(|(code, _)| *code == warnings::DATABASE_RECOVERED)
        .unwrap();
    assert!(recovered.1.contains("not pinned any more"), "{recovered:?}");
    let installer = runtime.daemon().installer().unwrap();
    assert!(!installer.package(&mono).unwrap().unwrap().pinned);
}

#[test]
fn a_damaged_profile_file_boots_the_last_known_good_profile() {
    let home = Home::new();
    home.activate_mix();
    fs::write(home.paths.profile_dir("work").join("profile.json"), "{").unwrap();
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
    let found = support::warnings(runtime.events());
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, warnings::PROFILE_FINDING);
    assert!(found[0].1.starts_with("GLINT_PROFILE_FILE_REJECTED: "));
}
