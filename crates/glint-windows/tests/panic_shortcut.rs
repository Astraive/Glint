//! SRF-005, WIN-013: the shortcuts in the real session. The keys are sent as
//! input, as a keyboard would, so this needs an interactive desktop.

use glint_platform::CapabilityErrorCode;
use glint_windows::{GlobalShortcut, PANIC_SHORTCUT, RECOVERY_SHORTCUT};

#[cfg(windows)]
mod support;

#[cfg(not(windows))]
#[test]
fn other_systems_say_that_there_is_none() {
    for (combination, name) in [
        (PANIC_SHORTCUT, "the emergency shortcut"),
        (RECOVERY_SHORTCUT, "the recovery shortcut"),
    ] {
        let error = GlobalShortcut::register(combination, || {}).unwrap_err();
        assert_eq!(error.code(), CapabilityErrorCode::UnsupportedPlatform);
        assert!(error.message().starts_with(name), "{error}");
    }
}

#[cfg(windows)]
#[test]
fn the_keys_reach_glint_and_are_given_back() {
    use std::sync::mpsc;
    use std::time::Duration;

    let (sender, presses) = mpsc::channel();
    let mut held = Vec::new();
    for (combination, letter) in [(PANIC_SHORTCUT, b'G'), (RECOVERY_SHORTCUT, b'R')] {
        let sender = sender.clone();
        let shortcut = GlobalShortcut::register(combination, move || {
            let _ = sender.send(letter);
        });
        held.push(shortcut.unwrap());
        // One owner per session, and the second one is told whose it is.
        let taken = GlobalShortcut::register(combination, || {}).unwrap_err();
        assert_eq!(taken.code(), CapabilityErrorCode::Conflict);
        assert!(taken.message().contains(combination.name), "{taken}");
    }
    for letter in [b'R', b'G'] {
        support::press(letter);
        let pressed = presses.recv_timeout(Duration::from_secs(10));
        assert_eq!(pressed, Ok(letter), "the shortcut was not reported");
    }
    drop(held);
    for combination in [PANIC_SHORTCUT, RECOVERY_SHORTCUT] {
        drop(GlobalShortcut::register(combination, || {}).unwrap());
    }
}
