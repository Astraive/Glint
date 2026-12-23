//! RND-004 through the whole core: dead renderers of a presented theme, reported
//! as a surface host does it. The windows are in memory; a real browser process
//! dies in `glint-preview/tests/browser` and in the manager's window test.

mod support;

use std::thread;
use std::time::{Duration, Instant};

use glint_core::{
    Daemon, HeadlessBackend, ReadyReport, ShutdownReason, ShutdownSignal, ThemeOperation,
    operation_channel, warnings,
};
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
    support::warnings(runtime.events())
        .into_iter()
        .filter(|(code, _)| *code == warnings::RENDERER_CRASHED)
        .map(|(_, message)| message)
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
    assert_eq!(shown(&backend), ["panel"], "the default panel");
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
    assert_eq!(told[4], "panel crashed (5 times); safe mode follows");

    // The default theme crashes as well: it stays closed, and the core lives on.
    for _ in 0..5 {
        runtime.renderer_crashed("panel", now);
        now += Duration::from_secs(10);
        runtime.restart_due(now);
    }
    assert!(shown(&backend).is_empty());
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
    backend.fail_close("dock", stuck);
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
        fullscreen: None,
    });
    let now = Instant::now();
    runtime.renderer_crashed("dock", now);
    runtime.restart_due(now + Duration::from_secs(1));
    assert_eq!(ids(backend.open_surfaces()), ["dock", "panel"]);
    assert!(shown(&backend).is_empty());
    runtime.desktop_changed(glint_core::DesktopContext::default());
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
