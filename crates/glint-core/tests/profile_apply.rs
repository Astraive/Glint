//! Applying a profile from desired state to commit (COR-006): approval of
//! native changes, staging beside the known-good surfaces, rollback of a
//! failed mandatory step, and missing capabilities refused before any
//! change.
//!
//! Run with `cargo test -p glint-core --test profile_apply`.

mod support;

use glint_core::{
    ApplyRequest, ApplyTarget, Daemon, HeadlessBackend, OperationError, ShutdownReason,
    ThemeOperation, warnings,
};
use glint_daemon::{DaemonError, ErrorCode, ThemeOutcome};
use glint_installer::{
    ApplyErrorCode, FaultPoint, Installer, InstallerFailure, NativeAdapter, NativeChange,
    NativeError, NativeErrorKind, RestoreSemantics, SurfaceHost,
};
use glint_shell::{BackendError, BackendErrorKind};
use support::*;

const NEXT: &str = "dev.example.midnight";

struct Desk {
    home: Home,
    backend: HeadlessBackend,
    os: Os,
    runtime: TestRuntime,
    mono: String,
    glass: String,
}

/// The mixed profile presented, `midnight` (panel and dock, requires
/// `required`) installed.
fn desk(capabilities: &[&str], fail: Option<&'static str>, required: &[&str]) -> Desk {
    let home = Home::new();
    let (mono, glass) = home.activate_mix();
    let backend = HeadlessBackend::new();
    let os = Os::default()
        .with("wallpaper", "old.png")
        .with("cursor", "classic");
    let daemon = Daemon::new(host(capabilities)).with_native_adapter(Preferences {
        os: os.clone(),
        fail,
    });
    let mut runtime = home.runtime(daemon, &backend);
    runtime.start().unwrap();
    home.import(&mut runtime, NEXT, "2.0.0", &["panel", "dock"], required);
    Desk {
        home,
        backend,
        os,
        runtime,
        mono,
        glass,
    }
}

fn request() -> ApplyRequest {
    ApplyRequest::new(ApplyTarget::Theme(NEXT.into()))
        .with_native(NativeChange::new(
            "test.preferences",
            "wallpaper",
            "new.png",
        ))
        .with_native(NativeChange::new("test.preferences", "cursor", "neon"))
}

fn daemon_error(error: OperationError) -> DaemonError {
    match error {
        OperationError::Daemon(error) => error,
        other => panic!("expected a daemon error, got {other}"),
    }
}

impl Desk {
    /// The desktop is exactly as before the apply.
    fn assert_untouched(&self) {
        assert_eq!(self.os.get("wallpaper"), "old.png");
        assert_eq!(self.os.get("cursor"), "classic");
        assert_eq!(self.backend.open_surfaces(), ["dock", "panel"]);
        assert_eq!(self.backend.reservations(), 1, "the panel still reserves");
        assert_eq!(self.runtime.shell().open_surfaces(), ["dock", "panel"]);
        assert_eq!(self.runtime.ready_report().unwrap().theme.theme_id, MONO);
        let installer = self.runtime.daemon().installer().unwrap();
        assert_eq!(
            installer.active_theme().unwrap().unwrap().package_digest,
            self.mono
        );
        assert!(installer.pending_apply().unwrap().is_none());
        assert!(self.home.lock_text("work").contains(MONO));
    }
}

#[test]
fn a_successful_apply_asks_once_and_replaces_everything() {
    let mut desk = desk(SHOWN, None, &[]);
    let mut asked: Vec<Vec<(String, String, String, bool)>> = Vec::new();
    let report = desk
        .runtime
        .apply_profile(request(), &mut |desired| {
            asked.push(
                desired
                    .native
                    .iter()
                    .map(|p| {
                        (
                            p.setting.setting.clone(),
                            p.current.clone().unwrap(),
                            p.desired.clone(),
                            p.reversible,
                        )
                    })
                    .collect::<Vec<_>>(),
            );
            // Asked before anything changed.
            assert!(desk.os.writes().is_empty());
            true
        })
        .unwrap();
    let change = |setting: &str, from: &str, to: &str| {
        (setting.to_owned(), from.to_owned(), to.to_owned(), true)
    };
    let expected = vec![
        change("wallpaper", "old.png", "new.png"),
        change("cursor", "classic", "neon"),
    ];
    assert_eq!(asked, [expected]);
    assert_eq!(desk.os.get("wallpaper"), "new.png");
    assert_eq!(desk.os.get("cursor"), "neon");
    let theme = report.theme.unwrap();
    assert_eq!(theme.theme_id, NEXT);
    // The dock override of the profile is kept.
    assert_eq!(
        entries(&theme),
        [
            ("dock", "dev.example.glassdock/dock.html"),
            ("panel", "dev.example.midnight/panel.html"),
        ]
    );
    // The old surfaces are gone, the new ones are the only ones left.
    assert_eq!(desk.backend.open_surfaces().len(), 2);
    assert_eq!(desk.backend.reservations(), 1);
    assert_eq!(desk.runtime.shell().open_surfaces(), ["dock", "panel"]);
    let lock = desk.home.lock_text("work");
    assert!(lock.contains(NEXT) && lock.contains(&desk.glass) && !lock.contains(MONO));
    let closed = desk.runtime.shutdown(ShutdownReason::Requested).unwrap();
    assert!(closed.is_clean());
    assert!(desk.backend.open_surfaces().is_empty());
}

#[test]
fn native_changes_need_approval_and_unchanged_ones_do_not() {
    let mut desk = desk(SHOWN, None, &[]);
    let error = desk
        .runtime
        .apply_profile(request(), &mut |_| false)
        .unwrap_err();
    assert_eq!(daemon_error(error).code(), ErrorCode::NativeNotApproved);
    assert!(desk.os.writes().is_empty());
    desk.assert_untouched();

    // Preferences that already have the wanted value need no question.
    let same = ApplyRequest::new(ApplyTarget::Theme(NEXT.into())).with_native(NativeChange::new(
        "test.preferences",
        "wallpaper",
        "old.png",
    ));
    desk.runtime
        .apply_profile(same, &mut |_| panic!("nothing to approve"))
        .unwrap();
    assert!(desk.os.writes().is_empty());
}

/// What is approved is what is committed; an edit made while the question is
/// open is neither used nor lost.
#[test]
fn an_edit_during_approval_is_kept_aside_and_not_applied() {
    let mut desk = desk(SHOWN, None, &[]);
    let dir = desk.home.paths.profile_dir("work");
    let mut edited = mix();
    edited.surfaces.clear();
    let edit = edited.to_json_string();
    let report = desk
        .runtime
        .apply_profile(request(), &mut |_| {
            std::fs::write(dir.join("profile.json"), &edit).unwrap();
            true
        })
        .unwrap();
    assert_eq!(
        entries(&report.theme.unwrap())[0].1,
        "dev.example.glassdock/dock.html"
    );
    let kept = std::fs::read_to_string(dir.join("profile.json.kept-0")).unwrap();
    assert_eq!(kept, edit);
    assert!(
        support::warnings(desk.runtime.events())
            .iter()
            .any(|(code, message)| *code == warnings::ACTIVATION_FILES
                && message.contains("profile.json.kept-0"))
    );
}

/// After the commit the new theme is active and presented, so a file that
/// cannot be replaced is a warning and not a failure.
#[test]
fn a_profile_file_that_cannot_be_replaced_is_a_warning() {
    let mut desk = desk(SHOWN, None, &[]);
    let lock = desk.home.paths.profile_dir("work").join("profile.lock");
    std::fs::remove_file(&lock).unwrap();
    std::fs::create_dir_all(lock.join("in-the-way")).unwrap();
    let report = desk
        .runtime
        .perform(ThemeOperation::Use { theme: NEXT.into() })
        .unwrap();
    let theme = report.theme.unwrap();
    assert_eq!(theme.theme_id, NEXT);
    assert_eq!(
        theme.resolution.warnings[0].code,
        "GLINT_PROFILE_FILES_NOT_WRITTEN"
    );
    assert_eq!(desk.runtime.shell().open_surfaces(), ["dock", "panel"]);
    assert_eq!(
        desk.backend.open_surfaces().len(),
        2,
        "the old ones are gone"
    );
    let installer = desk.runtime.daemon().installer().unwrap();
    let active = installer.active_theme().unwrap().unwrap();
    assert_ne!(active.package_digest, desk.mono);
    assert!(
        support::warnings(desk.runtime.events())
            .iter()
            .any(|(code, message)| *code == warnings::ACTIVATION_FILES
                && message.contains("could not be written"))
    );
}

#[test]
fn a_failed_native_step_restores_preferences_and_the_old_surfaces() {
    let mut desk = desk(SHOWN, Some("cursor"), &[]);
    let error = daemon_error(
        desk.runtime
            .apply_profile(request(), &mut |_| true)
            .unwrap_err(),
    );
    assert_eq!(error.code(), ErrorCode::ApplyFailed);
    let apply = error.apply_error().unwrap();
    assert_eq!(apply.code(), ApplyErrorCode::NativeApplyFailed);
    assert!(apply.rollback().unwrap().is_complete());
    assert_eq!(
        desk.os.writes(),
        [
            "wallpaper=new.png",
            "cursor=half-written",
            "cursor=classic",
            "wallpaper=old.png"
        ]
    );
    desk.assert_untouched();
    // The new surfaces really were open beside the old ones.
    assert_eq!(desk.backend.opened_total(), 4);
}

#[test]
fn a_failed_surface_keeps_the_old_surfaces_and_changes_no_preference() {
    for fail_show in [false, true] {
        let mut desk = desk(SHOWN, None, &[]);
        // The new panel is allocated beside the current one.
        let error = BackendError::new(BackendErrorKind::Failure, "renderer exited");
        if fail_show {
            desk.backend.fail_show("panel#2", error);
        } else {
            desk.backend.fail_open("panel#2", error);
        }
        let error = daemon_error(
            desk.runtime
                .apply_profile(request(), &mut |_| true)
                .unwrap_err(),
        );
        assert_eq!(
            error.apply_error().unwrap().code(),
            ApplyErrorCode::RendererStartFailed
        );
        assert!(error.to_string().contains("panel"), "{error}");
        assert!(desk.os.writes().is_empty());
        desk.assert_untouched();
    }
}

#[test]
fn a_missing_hard_capability_blocks_before_anything_changes() {
    let mut desk = desk(SHOWN, None, &["system.audio.read"]);
    let opened = desk.backend.opened_total();
    let error = daemon_error(
        desk.runtime
            .apply_profile(request(), &mut |_| panic!("refused before approval"))
            .unwrap_err(),
    );
    assert_eq!(error.code(), ErrorCode::ThemeIncompatible);
    let DaemonError::ActivationRefused(refusal) = error else {
        panic!("typed refusal");
    };
    assert_eq!(refusal.blockers()[0].capability, "system.audio.read");
    assert!(desk.os.writes().is_empty());
    assert_eq!(desk.backend.opened_total(), opened, "nothing was staged");
    desk.assert_untouched();
}

#[test]
fn an_override_that_lacks_a_hard_capability_blocks_the_whole_profile() {
    let mut desk = desk(SHOWN, None, &["system.audio.read"]);
    let mut profile = mix();
    profile.surfaces.insert(
        "panel".into(),
        glint_schema::ThemeRef::new(
            glint_schema::PackageKey::new(glint_schema::PackageKind::Theme, NEXT).unwrap(),
            "2.0.0".parse().unwrap(),
        ),
    );
    let error = daemon_error(
        desk.runtime
            .apply_profile(profile_request(profile), &mut |_| true)
            .unwrap_err(),
    );
    assert_eq!(error.code(), ErrorCode::ThemeIncompatible);
    desk.assert_untouched();
}

#[test]
fn partial_mode_applies_what_works_and_reports_the_rest() {
    let mut desk = desk(SHOWN, None, &["system.audio.read"]);
    let mut profile = mix();
    profile.surfaces.insert(
        "panel".into(),
        glint_schema::ThemeRef::new(
            glint_schema::PackageKey::new(glint_schema::PackageKind::Theme, NEXT).unwrap(),
            "2.0.0".parse().unwrap(),
        ),
    );
    let report = desk
        .runtime
        .apply_profile(profile_request(profile).allow_partial(), &mut |_| false)
        .unwrap();
    let theme = report.theme.unwrap();
    assert_eq!(
        entries(&theme),
        [
            ("dock", "dev.example.glassdock/dock.html"),
            ("panel", "dev.example.mono/panel.html"),
        ]
    );
    let panel = theme
        .resolution
        .surfaces
        .iter()
        .find(|report| report.surface == "panel")
        .unwrap();
    assert_eq!(
        panel.fallback.as_ref().unwrap().reason,
        "capability-refused"
    );
    assert!(
        support::warnings(desk.runtime.events())
            .iter()
            .any(|(code, message)| *code == warnings::APPLIED_PARTIALLY
                && message.contains("system.audio.read"))
    );
}

/// The theme change clients send over IPC is the same transaction: the
/// shell really changes, and a failure keeps the old theme.
#[test]
fn theme_use_and_safe_mode_go_through_the_same_transaction() {
    let mut desk = desk(SHOWN, None, &[]);
    desk.backend.fail_open(
        "panel#2",
        BackendError::new(BackendErrorKind::Timeout, "host hung"),
    );
    let use_next = || ThemeOperation::Use { theme: NEXT.into() };
    let error = daemon_error(desk.runtime.perform(use_next()).unwrap_err());
    assert_eq!(error.code(), ErrorCode::ApplyFailed);
    desk.assert_untouched();

    // Safe mode comes up although the panel cannot open beside the old one.
    let report = desk.runtime.perform(ThemeOperation::SafeMode).unwrap();
    assert_eq!(report.theme.unwrap().theme_id, "official.default");
    // What is open now is the default theme's dock; the old theme is gone.
    assert_eq!(desk.backend.open_surfaces(), ["dock#2"]);
    assert!(
        support::warnings(desk.runtime.events())
            .iter()
            .any(|(code, _)| *code == warnings::SURFACE_FAILED)
    );

    // With the old panel gone its key is free again.
    let report = desk.runtime.perform(use_next()).unwrap();
    assert_eq!(report.theme.unwrap().theme_id, NEXT);
    assert_eq!(desk.backend.open_surfaces(), ["dock", "panel"]);
}

struct NoSurfaces;

impl SurfaceHost for NoSurfaces {
    fn stage(&mut self, _profile: &str, _digest: &str) -> Result<(), String> {
        Ok(())
    }
    fn promote(&mut self) {}
    fn discard(&mut self) {}
}

/// Crash in the middle of an apply that changed a native preference.
fn crash_mid_apply(home: &Home, os: &Os, target: &str) {
    let mut installer = Installer::open(&home.paths).unwrap();
    installer.set_fault_injector(|point| point == FaultPoint::ApplyAfterNative(0));
    let plan = glint_installer::ApplyPlan::new("work", target).with_native(NativeChange::new(
        "test.preferences",
        "wallpaper",
        "new.png",
    ));
    installer
        .apply(
            &plan,
            &mut NoSurfaces,
            &mut [Box::new(Preferences {
                os: os.clone(),
                fail: None,
            })],
        )
        .unwrap_err();
    assert_eq!(os.get("wallpaper"), "new.png", "the crash left it changed");
}

#[test]
fn an_interrupted_apply_is_rolled_back_on_the_next_boot_with_its_adapter() {
    let home = Home::new();
    let (mono, _) = home.activate_mix();
    let os = Os::default().with("wallpaper", "old.png");
    crash_mid_apply(&home, &os, &mono);
    let backend = HeadlessBackend::new();
    let daemon = Daemon::new(host(SHOWN)).with_native_adapter(Preferences {
        os: os.clone(),
        fail: None,
    });
    let mut runtime = home.runtime(daemon, &backend);
    let ready = runtime.start().unwrap();
    assert_eq!(ready.theme.theme_id, MONO);
    assert!(
        ready
            .state
            .rolled_back_apply
            .as_ref()
            .unwrap()
            .is_complete()
    );
    assert_eq!(os.get("wallpaper"), "old.png");
    assert!(
        support::warnings(runtime.events())
            .iter()
            .any(|(code, _)| *code == warnings::RECOVERY_PERFORMED)
    );
    // The journal is free: the next activation works.
    runtime
        .perform(ThemeOperation::Use { theme: MONO.into() })
        .unwrap();
}

#[test]
fn without_the_adapter_the_journal_waits_and_safe_mode_still_works() {
    let home = Home::new();
    let (mono, _) = home.activate_mix();
    let os = Os::default().with("wallpaper", "old.png");
    crash_mid_apply(&home, &os, &mono);
    let backend = HeadlessBackend::new();
    let mut runtime = home.runtime(Daemon::new(host(SHOWN)), &backend);
    let ready = runtime.start().unwrap();
    assert_eq!(ready.state.rolled_back_apply, None);
    assert!(
        support::warnings(runtime.events())
            .iter()
            .any(|(code, _)| *code == warnings::PENDING_APPLY)
    );
    let error = daemon_error(
        runtime
            .perform(ThemeOperation::Use { theme: MONO.into() })
            .unwrap_err(),
    );
    assert_eq!(
        error.apply_error().unwrap().code(),
        ApplyErrorCode::RecoveryRequired
    );
    assert_eq!(error.failure(), Some(InstallerFailure::RollbackIncomplete));
    let report = runtime.perform(ThemeOperation::SafeMode).unwrap();
    assert_eq!(report.theme.unwrap().theme_id, "official.default");
    // The snapshot is still there for the adapter.
    assert!(
        runtime
            .daemon()
            .installer()
            .unwrap()
            .pending_apply()
            .unwrap()
            .is_some()
    );
}

/// The recovery that startup offers (INS-005): accepting it without the
/// adapter names what stays changed and makes changes possible again.
#[test]
fn accepting_the_recovery_reports_what_is_left_and_unblocks_changes() {
    let home = Home::new();
    let (mono, _) = home.activate_mix();
    let os = Os::default().with("wallpaper", "old.png");
    crash_mid_apply(&home, &os, &mono);
    let backend = HeadlessBackend::new();
    let mut runtime = home.runtime(Daemon::new(host(SHOWN)), &backend);
    runtime.start().unwrap();
    let offer = support::warnings(runtime.events())
        .into_iter()
        .find(|(code, _)| *code == warnings::PENDING_APPLY)
        .unwrap()
        .1;
    assert!(
        offer.contains("test.preferences/wallpaper") && offer.contains("glint recover"),
        "{offer}"
    );

    let error = daemon_error(runtime.perform(ThemeOperation::RecoverApply).unwrap_err());
    assert_eq!(error.failure(), Some(InstallerFailure::RollbackIncomplete));
    let rollback = error.apply_error().unwrap().rollback().unwrap();
    assert_eq!(rollback.not_restored.len(), 1);
    assert_eq!(
        rollback.not_restored[0].to_string(),
        "test.preferences/wallpaper (adapter-missing)"
    );
    assert_eq!(
        rollback.active.as_ref().unwrap().package_digest,
        mono,
        "the previous theme is active"
    );

    runtime
        .perform(ThemeOperation::Use { theme: MONO.into() })
        .unwrap();
    let report = runtime.perform(ThemeOperation::RecoverApply).unwrap();
    let ThemeOutcome::Recovered { rollback, active } = report.outcome else {
        panic!("a recovery outcome");
    };
    assert_eq!(rollback, None, "nothing is left to recover");
    assert_eq!(active.unwrap().package_digest, mono);
}

/// An adapter that cannot put its preference back is named at startup.
#[test]
fn an_incomplete_rollback_at_startup_names_the_preference() {
    let home = Home::new();
    let (mono, _) = home.activate_mix();
    let os = Os::default().with("wallpaper", "old.png");
    crash_mid_apply(&home, &os, &mono);
    let backend = HeadlessBackend::new();
    let daemon = Daemon::new(host(SHOWN)).with_native_adapter(Locked);
    let mut runtime = home.runtime(daemon, &backend);
    runtime.start().unwrap();
    let warned = support::warnings(runtime.events());
    let (_, message) = warned
        .iter()
        .find(|(code, _)| *code == warnings::ROLLBACK_INCOMPLETE)
        .unwrap_or_else(|| panic!("{warned:?}"));
    assert!(
        message.contains("test.preferences/wallpaper (restore-failed)"),
        "{message}"
    );
}

/// The `test.preferences` adapter on a host that refuses every write.
struct Locked;

impl NativeAdapter for Locked {
    fn id(&self) -> &str {
        "test.preferences"
    }
    fn semantics(&self) -> RestoreSemantics {
        RestoreSemantics::REVERSIBLE
    }
    fn snapshot(&mut self, _setting: &str) -> Result<String, NativeError> {
        Err(NativeError::new(
            NativeErrorKind::PermissionDenied,
            "policy",
        ))
    }
    fn apply(&mut self, _setting: &str, _value: &str) -> Result<(), NativeError> {
        Err(NativeError::new(
            NativeErrorKind::PermissionDenied,
            "policy",
        ))
    }
    fn restore(&mut self, _setting: &str, _snapshot: &str) -> Result<(), NativeError> {
        Err(NativeError::new(
            NativeErrorKind::PermissionDenied,
            "policy",
        ))
    }
}
