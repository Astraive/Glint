//! RND-004 through the whole core: dead renderers of a presented theme, reported
//! as a surface host does it. The windows are in memory; a real browser process
//! dies in `glint-preview/tests/browser` and in the manager's window test.

mod support;

use std::thread;
use std::time::{Duration, Instant};

use glint_core::{
    CoreIpc, Daemon, HeadlessBackend, LifecycleEvent, ReadyReport, ShutdownReason, ShutdownSignal,
    ThemeOperation, operation_channel, warnings,
};
use glint_ipc::{Client, GlintRequest};
use glint_shell::{BackendError, BackendErrorKind};
use support::*;

const DEFAULTS: &[&str] = &["surface.panel", "surface.dock"];

/// The theme `mono` with a panel and a dock, in use.
fn presenting(home: &Home, backend: &HeadlessBackend) -> TestRuntime {
    let mut runtime = home.runtime(Daemon::new(host(DEFAULTS)), backend);
    runtime.start().unwrap();
    home.import(&mut runtime, MONO, "1.0.0", &["panel", "dock"], &[]);
    runtime
        .perform(ThemeOperation::Use { theme: MONO.into() })
        .unwrap();
    assert_eq!(shown(backend), ["dock", "panel"]);
    runtime
}

/// Surface IDs of the backend's allocations: a second `panel` is `panel#2` there.
fn ids(allocations: Vec<String>) -> Vec<String> {
    let id = |key: &String| key.split('#').next().unwrap_or_default().to_owned();
    allocations.iter().map(id).collect()
}

fn shown(backend: &HeadlessBackend) -> Vec<String> {
    ids(backend.visible_surfaces())
}

fn shown_theme(ready: Option<&ReadyReport>) -> String {
    ready.unwrap().theme.theme_id.clone()
}

fn crash_messages(runtime: &TestRuntime) -> Vec<String> {
    let events = runtime.events().iter();
    events
        .filter_map(|event| match event {
            LifecycleEvent::RendererCrashed { message, .. } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_fifth_crash_enters_safe_mode_with_the_default_surface() {
    let home = Home::new();
    let backend = HeadlessBackend::new();
    let mut runtime = presenting(&home, &backend);
    let mut now = Instant::now();
    for _ in 0..4 {
        runtime.renderer_crashed("panel", now);
        // Gone at once, with its reservation; the rest of the desktop stays.
        assert_eq!(shown(&backend), ["dock"]);
        assert_eq!(backend.reservations(), 0);
        runtime.restart_due(now);
        assert_eq!(shown(&backend), ["dock"], "not before the pause");
        now += Duration::from_secs(10);
        runtime.restart_due(now);
        assert_eq!(shown(&backend), ["dock", "panel"]);
        assert_eq!(backend.reservations(), 1);
        assert_eq!(shown_theme(runtime.ready_report()), MONO);
    }
    runtime.renderer_crashed("panel", now);
    assert_eq!(shown_theme(runtime.ready_report()), "official.default");
    assert_eq!(shown(&backend), ["dock", "panel"], "the default ones");
    let opened = backend.opened_total();
    runtime.restart_due(now + Duration::from_secs(3600));
    assert_eq!(
        backend.opened_total(),
        opened,
        "nothing is waiting to restart"
    );
    let told = crash_messages(&runtime);
    assert_eq!(told.len(), 5);
    assert_eq!(told[0], "panel crashed (1 times); it opens again in 500 ms");
    assert_eq!(told[4], "panel crashed (5 times); safe mode is on");

    // The default theme crashes as well: it stays closed, and the core lives on.
    for _ in 0..5 {
        runtime.renderer_crashed("panel", now);
        now += Duration::from_secs(10);
        runtime.restart_due(now);
    }
    assert_eq!(shown(&backend), ["dock"]);
    assert!(
        crash_messages(&runtime)
            .last()
            .unwrap()
            .contains("stays closed")
    );
    // Choosing a theme again starts afresh.
    runtime
        .perform(ThemeOperation::Use { theme: MONO.into() })
        .unwrap();
    assert_eq!(shown(&backend), ["dock", "panel"]);
    assert!(
        runtime
            .shutdown(ShutdownReason::Requested)
            .unwrap()
            .is_clean()
    );
}

/// A host may say that a renderer does not answer and then that it ended, or say
/// it for the window on each monitor.
#[test]
fn several_reports_of_one_death_count_once() {
    let home = Home::new();
    let backend = HeadlessBackend::new();
    let mut runtime = presenting(&home, &backend);
    let mut now = Instant::now();
    for death in 1..=4 {
        for _ in 0..5 {
            runtime.renderer_crashed("panel", now);
        }
        assert_eq!(shown_theme(runtime.ready_report()), MONO, "death {death}");
        assert_eq!(crash_messages(&runtime).len(), death);
        if death == 1 {
            // Nor does the pause grow or start again.
            runtime.renderer_crashed("panel", now + Duration::from_millis(400));
            runtime.restart_due(now + Duration::from_millis(500));
            assert_eq!(shown(&backend), ["dock", "panel"]);
        }
        now += Duration::from_secs(10);
        runtime.restart_due(now);
        assert_eq!(shown(&backend), ["dock", "panel"]);
    }
    runtime.renderer_crashed("panel", now);
    assert_eq!(shown_theme(runtime.ready_report()), "official.default");
}

#[test]
fn a_crash_report_that_fits_nothing_changes_nothing() {
    let home = Home::new();
    let backend = HeadlessBackend::new();
    let mut runtime = presenting(&home, &backend);
    runtime.renderer_crashed("launcher", Instant::now());
    assert_eq!(shown(&backend), ["dock", "panel"]);

    // A window that does not close is not opened a second time.
    let stuck = BackendError::new(BackendErrorKind::Failure, "stuck");
    // The default theme's dock was there first, so this one has a number.
    let docks = backend.open_surfaces().into_iter();
    let dock = docks
        .filter(|key| key.starts_with("dock"))
        .collect::<Vec<_>>();
    assert_eq!(dock.len(), 1, "{dock:?}");
    backend.fail_close(&dock[0], stuck);
    runtime.renderer_crashed("dock", Instant::now());
    runtime.restart_due(Instant::now() + Duration::from_secs(60));
    assert_eq!(ids(backend.open_surfaces()), ["dock", "panel"]);
    assert_eq!(shown_theme(runtime.ready_report()), MONO);
    assert!(crash_messages(&runtime).is_empty());
}

/// A theme that hides its launcher or that is behind a full-screen application
/// does not pop up because it crashed.
#[test]
fn a_restarted_surface_comes_back_as_it_was_wanted() {
    let home = Home::new();
    let backend = HeadlessBackend::new();
    let mut runtime = presenting(&home, &backend);
    runtime.desktop_changed(glint_core::DesktopContext {
        locked: true,
        ..glint_core::DesktopContext::default()
    });
    let now = Instant::now();
    runtime.renderer_crashed("dock", now);
    runtime.restart_due(now + Duration::from_secs(1));
    assert_eq!(ids(backend.open_surfaces()), ["dock", "panel"]);
    assert!(shown(&backend).is_empty());
    runtime.desktop_changed(glint_core::DesktopContext::default());
    assert_eq!(shown(&backend), ["dock", "panel"]);
}

/// What a client reads: the theme, its profile, and the crashes of its surfaces.
fn seen(ipc: &CoreIpc) -> (String, String, Vec<String>) {
    let (_, snapshot) = ipc.hub().snapshot();
    let theme = snapshot.theme.unwrap();
    let crashes = snapshot
        .warnings
        .into_iter()
        .filter(|warning| warning.code == warnings::RENDERER_CRASHED)
        .map(|warning| warning.message)
        .collect();
    (theme.theme_id, theme.profile_id.unwrap(), crashes)
}

/// The theme `mono` in use, with clients that follow the core.
fn observed(home: &Home, backend: &HeadlessBackend) -> (TestRuntime, CoreIpc) {
    let ipc = CoreIpc::new();
    let observer = ipc.clone();
    let mut runtime = home
        .runtime(Daemon::new(host(DEFAULTS)), backend)
        .with_observer(move |event| observer.observe(event));
    runtime.start().unwrap();
    home.import(&mut runtime, MONO, "1.0.0", &["panel", "dock"], &[]);
    runtime
        .perform(ThemeOperation::Use { theme: MONO.into() })
        .unwrap();
    ipc.publish_ready(runtime.ready_report().unwrap());
    (runtime, ipc)
}

/// What a client such as the manager reads (MGR-010): the newest crash of the theme
/// that is shown, that safe mode took over, and nothing of it once the user
/// chose a theme again.
#[test]
fn a_client_sees_the_crashes_of_the_theme_that_is_shown() {
    let home = Home::new();
    let backend = HeadlessBackend::new();
    let (mut runtime, ipc) = observed(&home, &backend);
    let mut now = Instant::now();
    for _ in 0..2 {
        runtime.renderer_crashed("panel", now);
        now += Duration::from_secs(10);
        runtime.restart_due(now);
    }
    let (theme, profile, crashes) = seen(&ipc);
    assert_eq!(theme, MONO);
    assert_ne!(profile, "safe-mode");
    assert_eq!(
        crashes,
        ["panel crashed (2 times); it opens again in 1000 ms"]
    );
    for _ in 0..3 {
        runtime.renderer_crashed("panel", now);
        now += Duration::from_secs(10);
        runtime.restart_due(now);
    }
    let (theme, profile, crashes) = seen(&ipc);
    assert_eq!(
        (theme.as_str(), profile.as_str()),
        ("official.default", "safe-mode")
    );
    assert_eq!(crashes, ["panel crashed (5 times); safe mode is on"]);

    let paths = home.paths.clone();
    let signal = ShutdownSignal::new();
    let (sender, inbox) = operation_channel();
    let server = ipc.serve_with_operations(&paths, &signal, sender).unwrap();
    let client = thread::spawn(move || {
        let mut client = Client::connect(&paths).unwrap();
        client
            .request(GlintRequest::ThemeUse { theme: MONO.into() })
            .unwrap();
        client.shutdown().unwrap();
    });
    assert!(runtime.run_serving(&signal, &inbox).unwrap().is_clean());
    client.join().unwrap();
    let (theme, _, crashes) = seen(&ipc);
    assert_eq!(theme, MONO);
    assert!(crashes.is_empty(), "{crashes:?}");
    ipc.close("stopped");
    server.stop();
}

/// WIN-013: no client asked for safe mode, and still each one sees it.
#[test]
fn a_client_sees_the_recovery_and_no_crash_from_before() {
    let home = Home::new();
    let backend = HeadlessBackend::new();
    let (mut runtime, ipc) = observed(&home, &backend);
    runtime.renderer_crashed("panel", Instant::now());
    let (theme, _, crashes) = seen(&ipc);
    assert_eq!((theme.as_str(), crashes.len()), (MONO, 1));

    runtime.recover();
    let (theme, profile, crashes) = seen(&ipc);
    assert_eq!(
        (theme.as_str(), profile.as_str()),
        ("official.default", "safe-mode")
    );
    assert!(crashes.is_empty(), "{crashes:?}");
    assert_eq!(shown(&backend), ["dock", "panel"]);
}

#[test]
fn a_host_reports_from_another_thread_while_the_core_serves() {
    let home = Home::new();
    let backend = HeadlessBackend::new();
    let mut runtime = presenting(&home, &backend);
    let opened = backend.opened_total();
    let signal = ShutdownSignal::new();
    let (reports, stop, screen) = (runtime.crash_reports(), signal.clone(), backend.clone());
    let host = thread::spawn(move || {
        let wait = |shown: usize| {
            (0..400).any(|_| {
                thread::sleep(Duration::from_millis(10));
                screen.visible_surfaces().len() == shown
            })
        };
        reports.report("panel");
        let seen = (wait(1), wait(2));
        stop.trigger(ShutdownReason::Requested);
        seen
    });
    let (_operations, inbox) = operation_channel();
    let report = runtime.run_serving(&signal, &inbox).unwrap();
    assert_eq!(host.join().unwrap(), (true, true), "closed, then back");
    assert_eq!(backend.opened_total(), opened + 1);
    assert!(report.is_clean());
}
