//! WIN-013: the recovery shortcut while the window in front hangs, with the
//! real core on the real session. The hanging window stands in for a theme's
//! renderer, and the surfaces are the headless ones: no native surface host
//! exists yet.
#![cfg(windows)]

mod support;

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use glint_core::{
    Daemon, HeadlessBackend, Runtime, RuntimeOptions, Shell, ShutdownReason, ShutdownSignal,
    operation_channel,
};
use glint_platform::mock::MockAdapter;
use glint_platform::{Availability, Capability, CapabilityId, IntegrationEffect};
use glint_storage::GlintPaths;
use glint_windows::{GlobalShortcut, PANIC_SHORTCUT, RECOVERY_SHORTCUT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, IsHungAppWindow, SW_SHOW, SetForegroundWindow, ShowWindow, WINDOW_EX_STYLE,
    WS_OVERLAPPEDWINDOW,
};
use windows::core::w;

/// A window whose thread never looks at its messages.
fn hanging_window() {
    let (sender, made) = mpsc::channel();
    thread::spawn(move || {
        // SAFETY: a plain window of a system class, owned by this thread.
        let window = unsafe {
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("Glint test: hangs"),
                WS_OVERLAPPEDWINDOW,
                50,
                50,
                300,
                200,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let _ = ShowWindow(window, SW_SHOW);
            let _ = SetForegroundWindow(window);
            window
        };
        sender.send(window.0 as usize).unwrap();
        thread::sleep(Duration::from_secs(600));
    });
    let window = windows::Win32::Foundation::HWND(made.recv().unwrap() as *mut _);
    // Windows calls a window hung when it has not answered for five seconds
    // and there is input or a message for it.
    support::press(b'9');
    thread::sleep(Duration::from_secs(7));
    // SAFETY: only reads a state.
    let hangs = unsafe { IsHungAppWindow(window) }.as_bool();
    println!("the window in front hangs: {hangs}");
}

#[test]
fn the_shortcut_turns_safe_mode_on_while_a_window_hangs() {
    let dir = tempfile::tempdir().unwrap();
    let paths = GlintPaths::under_root(dir.path().join("glint")).unwrap();
    let host = MockAdapter::new("test").with(Capability::new(
        CapabilityId::parse("surface.panel").unwrap(),
        Availability::Supported,
        IntegrationEffect::GlintOwnedUi,
    ));
    let screen = HeadlessBackend::new();
    let mut runtime = Runtime::new(
        Daemon::new(host),
        Shell::new(screen.clone()),
        RuntimeOptions::with_paths(paths),
    );
    runtime.start().unwrap();
    let (off, recover) = (runtime.panic_switch(), runtime.panic_switch());
    let _off = GlobalShortcut::register(PANIC_SHORTCUT, move || off.press()).unwrap();
    let _recover = GlobalShortcut::register(RECOVERY_SHORTCUT, move || recover.recover()).unwrap();

    let signal = ShutdownSignal::new();
    let stop = signal.clone();
    let user = thread::spawn(move || {
        let wait = |shown: usize| {
            (0..1600).any(|_| {
                thread::sleep(Duration::from_millis(25));
                screen.visible_surfaces().len() == shown
            })
        };
        hanging_window();
        support::press(b'G');
        let closed = wait(0);
        support::press(b'R');
        let back = wait(1);
        stop.trigger(ShutdownReason::Requested);
        (closed, back, screen.visible_surfaces())
    });
    let (_operations, inbox) = operation_channel();
    runtime.run_serving(&signal, &inbox).unwrap();
    let (closed, back, visible) = user.join().unwrap();
    let events: Vec<String> = runtime.events().iter().map(ToString::to_string).collect();
    assert!(
        closed && back,
        "closed: {closed}, back: {back}, {events:#?}"
    );
    println!("surfaces after recovery: {visible:?}");
    let recovered = events
        .iter()
        .find(|event| event.starts_with("operation safe-mode"));
    println!("{recovered:?}");
    assert!(recovered.is_some(), "{events:#?}");
}
#[test]
fn diag_hotkeys() {
    let t0 = std::time::Instant::now();
    let mut held = Vec::new();
    for (c, l) in [(PANIC_SHORTCUT, 'G'), (RECOVERY_SHORTCUT, 'R')] {
        held.push(GlobalShortcut::register(c, move || println!("{:?} got {l}", t0.elapsed())).unwrap());
    }
    for hang in [false, true] {
        if hang { hanging_window(); }
        println!("{:?} hang {hang}", t0.elapsed());
        for l in [b'G', b'R', b'R', b'G', b'G', b'R'] {
            println!("{:?} press {}", t0.elapsed(), l as char);
            support::press(l);
            thread::sleep(Duration::from_millis(1500));
        }
    }
}
