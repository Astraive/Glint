//! SRF-005 and SEC-003 through the whole core: the user's consent in the
//! database, the user's configuration, the emergency switch and the taskbar,
//! over a fake host and fake native preferences.

mod support;

use std::fs;
use std::thread;
use std::time::Duration;

use glint_core::{
    ApplyRequest, ApplyTarget, CoreIpc, Daemon, DesktopContext, FullscreenApp, HeadlessBackend,
    LifecycleEvent, OperationError, RuntimeOptions, ShutdownReason, ShutdownSignal, ThemeOperation,
    operation_channel, warnings,
};
use glint_daemon::{ErrorCode, TASKBAR_SETTING};
use glint_installer::{
    NativeAdapter, NativeChange, NativeError, NativeErrorKind, RestoreSemantics,
};
use glint_ipc::{Client, ClientOptions, Endpoint, GlintRequest};
use glint_storage::Storage;
use glint_storage::rusqlite::{self, params};
use support::*;

const LAUNCHER: &str = "dev.example.launcher";

fn full_screen(app: &str) -> DesktopContext {
    DesktopContext {
        locked: false,
        fullscreen: Some(FullscreenApp {
            app: Some(app.to_owned()),
            workspace: None,
        }),
        ..DesktopContext::default()
    }
}

/// A launcher takes the keyboard while it is open.
#[test]
fn a_launcher_opens_only_after_the_user_allowed_it() {
    let home = Home::new();
    let backend = HeadlessBackend::new();
    let capabilities = ["surface.panel", "surface.launcher"];
    let mut runtime = home.runtime(Daemon::new(host(&capabilities)), &backend);
    runtime.start().unwrap();
    home.import(&mut runtime, LAUNCHER, "1.0.0", &["panel", "launcher"], &[]);
    runtime
        .perform(ThemeOperation::Use {
            theme: LAUNCHER.into(),
        })
        .unwrap();
    // The rest of the theme works, and the core says what is missing.
    assert_eq!(runtime.shell().open_surfaces(), ["panel"]);
    let theme = &runtime.ready_report().unwrap().theme;
    assert_eq!(theme.skipped[0].id, "launcher");
    assert_eq!(theme.skipped[0].capability.as_str(), "surface.launcher");
    assert_eq!(theme.skipped[0].error.code().as_str(), "permission-denied");
    runtime.shutdown(ShutdownReason::Requested).unwrap();

    // The consent of this profile for this exact release (CAP-004).
    let db = Storage::open(&home.paths).unwrap();
    let granted = db
        .connection()
        .execute(
            "INSERT INTO profile_grants
               (digest,kind,package_id,origin,version,profile_id,capability)
             SELECT p.digest,p.kind,p.package_id,p.origin,p.version,f.profile_id,?1
               FROM packages p, profiles f WHERE p.package_id=?2",
            params!["surface.launcher", LAUNCHER],
        )
        .unwrap();
    assert_eq!(granted, 1);
    drop(db);

    let backend = HeadlessBackend::new();
    let mut runtime = home.runtime(Daemon::new(host(&capabilities)), &backend);
    let ready = runtime.start().unwrap();
    assert!(ready.theme.skipped.is_empty());
    assert_eq!(backend.open_surfaces(), ["launcher", "panel"]);
}

#[test]
fn the_users_configuration_decides_about_full_screen_applications() {
    let home = Home::new();
    home.paths.ensure_dirs().unwrap();
    fs::write(
        home.paths.config_file(),
        "[shell]\nfullscreen_keep_over_apps = [\"editor.exe\"]\n",
    )
    .unwrap();
    let backend = HeadlessBackend::new();
    let mut runtime = home.runtime(Daemon::new(host(&["surface.panel"])), &backend);
    runtime.start().unwrap();
    runtime.desktop_changed(full_screen("editor.exe"));
    assert_eq!(backend.visible_surfaces(), ["panel"]);
    runtime.desktop_changed(full_screen("game.exe"));
    assert!(backend.visible_surfaces().is_empty());
    runtime.desktop_changed(DesktopContext::default());
    assert_eq!(backend.visible_surfaces(), ["panel"]);
}

#[test]
fn the_emergency_switch_works_while_the_core_serves() {
    let home = Home::new();
    let backend = HeadlessBackend::new();
    let mut runtime = glint_core::Runtime::new(
        Daemon::new(host(&["surface.panel"])),
        glint_core::Shell::new(backend.clone()),
        RuntimeOptions::with_paths(home.paths.clone()),
    );
    runtime.start().unwrap();
    let signal = ShutdownSignal::new();
    let (switch, stop, screen) = (runtime.panic_switch(), signal.clone(), backend.clone());
    let user = thread::spawn(move || {
        let wait = |shown: usize| {
            (0..400).any(|_| {
                thread::sleep(Duration::from_millis(25));
                screen.visible_surfaces().len() == shown
            })
        };
        switch.press();
        let closed = wait(0);
        switch.press();
        let opened = wait(1);
        stop.trigger(ShutdownReason::Requested);
        (closed, opened)
    });
    let (_operations, inbox) = operation_channel();
    let report = runtime.run_serving(&signal, &inbox).unwrap();
    assert_eq!(user.join().unwrap(), (true, true));
    assert!(report.is_clean());
    let codes = support::warnings(runtime.events());
    assert!(
        codes
            .iter()
            .any(|(code, _)| *code == warnings::SURFACES_DISABLED)
    );
}

/// WIN-013: back to the default theme, with the hostile one on screen and after
/// the emergency switch closed everything, and through the switch while the
/// core serves.
#[test]
fn recovery_brings_the_default_theme_back() {
    let home = Home::new();
    let backend = HeadlessBackend::new();
    let capabilities = ["surface.panel", "surface.dock"];
    let mut runtime = home.runtime(Daemon::new(host(&capabilities)), &backend);
    runtime.start().unwrap();
    home.import(&mut runtime, "dev.example.hostile", "1.0.0", &["dock"], &[]);
    let hostile = || ThemeOperation::Use {
        theme: "dev.example.hostile".into(),
    };
    for closed_first in [false, true] {
        runtime.perform(hostile()).unwrap();
        assert_eq!(backend.visible_surfaces().len(), 2);
        if closed_first {
            runtime.toggle_surfaces();
            assert!(backend.visible_surfaces().is_empty());
        }
        runtime.recover();
        assert_eq!(
            backend.visible_surfaces(),
            ["dock", "panel"],
            "{closed_first}"
        );
    }

    runtime.perform(hostile()).unwrap();
    let signal = ShutdownSignal::new();
    let (switch, stop, screen) = (runtime.panic_switch(), signal.clone(), backend.clone());
    let user = thread::spawn(move || {
        switch.recover();
        let recovered = (0..400).any(|_| {
            thread::sleep(Duration::from_millis(25));
            screen.visible_surfaces() == ["dock", "panel"]
        });
        stop.trigger(ShutdownReason::Requested);
        recovered
    });
    let (_operations, inbox) = operation_channel();
    runtime.run_serving(&signal, &inbox).unwrap();
    assert!(user.join().unwrap());
    let codes = support::warnings(runtime.events());
    assert!(
        !codes
            .iter()
            .any(|(code, _)| *code == warnings::RECOVERY_FAILED)
    );
    // They were off in the second round only.
    assert_eq!(switched(runtime.events()), [false, true]);
}

/// How the emergency switch went, as the daemon's slideshows hear of it.
fn switched(events: &[LifecycleEvent]) -> Vec<bool> {
    events
        .iter()
        .filter_map(LifecycleEvent::surfaces_switched)
        .collect()
}

/// Surfaces are allowed again even when safe mode cannot start, and what follows
/// the switch, such as a slideshow, is told.
#[test]
fn a_recovery_that_fails_still_switches_surfaces_on() {
    let home = Home::new();
    let backend = HeadlessBackend::new();
    let mut runtime = home.runtime(Daemon::new(host(&["surface.panel"])), &backend);
    runtime.start().unwrap();
    runtime.toggle_surfaces();
    // Another program holds the database, so nothing can be activated.
    let other = rusqlite::Connection::open(home.paths.database_file()).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    runtime.recover();
    other.execute_batch("ROLLBACK").unwrap();
    let codes = support::warnings(runtime.events());
    assert!(
        codes
            .iter()
            .any(|(code, _)| *code == warnings::RECOVERY_FAILED),
        "{codes:?}"
    );
    assert_eq!(switched(runtime.events()), [false, true]);
}

/// The way out after a hostile theme was closed with the shortcut: every change
/// of the theme works while nothing is shown, and only the new one comes back.
#[test]
fn the_theme_can_be_left_while_the_emergency_switch_is_on() {
    let home = Home::new();
    let backend = HeadlessBackend::new();
    let capabilities = ["surface.panel", "surface.dock"];
    let mut runtime = home.runtime(Daemon::new(host(&capabilities)), &backend);
    runtime.start().unwrap();
    home.import(&mut runtime, "dev.example.hostile", "1.0.0", &["dock"], &[]);
    home.import(&mut runtime, "dev.example.other", "1.0.0", &["dock"], &[]);
    runtime
        .perform(ThemeOperation::Use {
            theme: "dev.example.hostile".into(),
        })
        .unwrap();
    // Its dock, and the default theme's panel, which it does not replace.
    assert_eq!(backend.visible_surfaces().len(), 2);

    let ipc = CoreIpc::new();
    ipc.publish_ready(runtime.ready_report().unwrap());
    let signal = ShutdownSignal::new();
    let (operations, inbox) = operation_channel();
    let server = ipc
        .serve_with_operations(&home.paths, &signal, operations)
        .unwrap();
    let (switch, stop, screen) = (runtime.panic_switch(), signal.clone(), backend.clone());
    // Pressed twice before the core could act: still one request to close.
    switch.press();
    switch.press();
    let paths = home.paths.clone();
    let user = thread::spawn(move || {
        let wait = |shown: &[&str]| {
            (0..400).any(|_| {
                thread::sleep(Duration::from_millis(25));
                screen.visible_surfaces() == shown
            })
        };
        let run = |request| {
            // Not about speed: a hosted Windows took more than the usual 5 s.
            let options = ClientOptions::default().with_timeout(Duration::from_secs(60));
            Endpoint::read(&paths)
                .and_then(|endpoint| Client::connect_with(&endpoint, options))
                .and_then(|mut client| client.request(request))
                .map(|_| screen.visible_surfaces())
        };
        let closed = wait(&[]);
        let other = run(GlintRequest::ThemeUse {
            theme: "dev.example.other".into(),
        });
        let safe = run(GlintRequest::SafeMode);
        switch.press();
        let opened = wait(&["dock", "panel"]);
        stop.trigger(ShutdownReason::Requested);
        (closed, other, safe, opened)
    });
    runtime.run_serving(&signal, &inbox).unwrap();
    ipc.close("stopped");
    server.stop();
    let (closed, other, safe, opened) = user.join().unwrap();
    assert!(closed);
    assert_eq!(other.unwrap(), [""; 0]);
    assert_eq!(safe.unwrap(), [""; 0]);
    assert!(opened, "only the default theme's dock and panel are back");
    // Neither the other theme nor safe mode switched Glint on again.
    assert_eq!(switched(runtime.events()), [false, true]);
}

fn hide_taskbar(adapter: &str) -> ApplyRequest {
    ApplyRequest::new(ApplyTarget::Theme("default".into())).with_native(NativeChange::new(
        adapter,
        TASKBAR_SETTING,
        "hidden",
    ))
}

fn refusal(error: OperationError) -> ErrorCode {
    match error {
        OperationError::Daemon(error) => error.code(),
        other => panic!("{other}"),
    }
}

#[test]
fn the_taskbar_is_hidden_only_with_approval() {
    let home = Home::new();
    let os = Os::default().with(TASKBAR_SETTING, "shown");
    let daemon = Daemon::new(host(SHOWN)).with_native_adapter(Preferences {
        os: os.clone(),
        fail: None,
    });
    let mut runtime = home.runtime(daemon, &HeadlessBackend::new());
    runtime.start().unwrap();
    let error = runtime
        .apply_profile(hide_taskbar("test.preferences"), &mut |_| false)
        .unwrap_err();
    assert_eq!(refusal(error), ErrorCode::NativeNotApproved);
    assert!(os.writes().is_empty());

    // The user is asked about exactly this, and told that it can be undone.
    runtime
        .apply_profile(hide_taskbar("test.preferences"), &mut |desired| {
            let change = &desired.native[0];
            assert_eq!(change.setting.setting, TASKBAR_SETTING);
            assert_eq!(change.current.as_deref(), Some("shown"));
            change.reversible
        })
        .unwrap();
    assert_eq!(os.get(TASKBAR_SETTING), "hidden");
    // And back, the same way.
    let show = ApplyRequest::new(ApplyTarget::Theme("default".into())).with_native(
        NativeChange::new("test.preferences", TASKBAR_SETTING, "shown"),
    );
    runtime.apply_profile(show, &mut |_| true).unwrap();
    assert_eq!(os.get(TASKBAR_SETTING), "shown");
}

/// An adapter that could hide the taskbar but not bring it back.
struct OneWay;

impl NativeAdapter for OneWay {
    fn id(&self) -> &str {
        "test.one-way"
    }
    fn semantics(&self) -> RestoreSemantics {
        RestoreSemantics::IRREVERSIBLE
    }
    fn snapshot(&mut self, _: &str) -> Result<String, NativeError> {
        Err(NativeError::new(NativeErrorKind::Unsupported, "one way"))
    }
    fn apply(&mut self, _: &str, _: &str) -> Result<(), NativeError> {
        panic!("the taskbar was hidden for good");
    }
    fn restore(&mut self, _: &str, _: &str) -> Result<(), NativeError> {
        Err(NativeError::new(NativeErrorKind::Unsupported, "one way"))
    }
}

#[test]
fn a_change_of_the_taskbar_that_cannot_be_undone_is_not_even_offered() {
    let home = Home::new();
    let daemon = Daemon::new(host(SHOWN)).with_native_adapter(OneWay);
    let mut runtime = home.runtime(daemon, &HeadlessBackend::new());
    runtime.start().unwrap();
    let error = runtime
        .apply_profile(hide_taskbar("test.one-way"), &mut |_| {
            panic!("nobody may approve this")
        })
        .unwrap_err();
    assert_eq!(refusal(error), ErrorCode::InvalidRequest);
}
