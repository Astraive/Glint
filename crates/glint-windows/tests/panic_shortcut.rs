//! SRF-005: the emergency shortcut in the real session. The keys are sent as
//! input, as a keyboard would, so this needs an interactive desktop.

use glint_windows::PanicShortcut;

#[cfg(not(windows))]
#[test]
fn other_systems_say_that_there_is_none() {
    let error = PanicShortcut::register(|| {}).unwrap_err();
    assert_eq!(
        error.code(),
        glint_platform::CapabilityErrorCode::UnsupportedPlatform
    );
}

#[cfg(windows)]
#[test]
fn the_keys_reach_glint_and_are_given_back() {
    use std::sync::mpsc;
    use std::time::Duration;

    use glint_platform::CapabilityErrorCode;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
        VIRTUAL_KEY, VK_CONTROL, VK_MENU, VK_SHIFT,
    };

    let key = |key: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let keys = [VK_CONTROL, VK_MENU, VK_SHIFT, VIRTUAL_KEY(u16::from(b'G'))];
    let press: Vec<INPUT> = keys
        .iter()
        .map(|k| key(*k, KEYBD_EVENT_FLAGS(0)))
        .chain(keys.iter().rev().map(|k| key(*k, KEYEVENTF_KEYUP)))
        .collect();

    let (sender, presses) = mpsc::channel();
    let shortcut = PanicShortcut::register(move || {
        let _ = sender.send(());
    })
    .unwrap();
    // One owner per session.
    let taken = PanicShortcut::register(|| {}).unwrap_err();
    assert_eq!(taken.code(), CapabilityErrorCode::Conflict);

    // SAFETY: an array of complete INPUT values with their size.
    let sent = unsafe { SendInput(&press, size_of::<INPUT>() as i32) };
    assert_eq!(sent as usize, press.len());
    presses
        .recv_timeout(Duration::from_secs(10))
        .expect("the shortcut was not reported");

    drop(shortcut);
    drop(PanicShortcut::register(|| {}).unwrap());
}
