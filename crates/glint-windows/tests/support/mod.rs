//! Shared by the tests that use the real Windows session.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_MENU, VK_SHIFT,
};

/// Presses Ctrl+Alt+Shift and `letter`, as a keyboard would.
pub fn press(letter: u8) {
    keys(&[
        VK_CONTROL,
        VK_MENU,
        VK_SHIFT,
        VIRTUAL_KEY(u16::from(letter)),
    ]);
}

pub fn escape() {
    keys(&[VK_ESCAPE]);
}

/// Windows lets a program come to the front only after input of the user. The
/// Alt key counts as such for every program. Not for a window of the test: Alt
/// opens its menu, and its thread stays there.
pub fn allow_foreground() {
    keys(&[VK_MENU]);
    std::thread::sleep(std::time::Duration::from_millis(200));
}

fn keys(keys: &[VIRTUAL_KEY]) {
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
    let press: Vec<INPUT> = keys
        .iter()
        .map(|k| key(*k, KEYBD_EVENT_FLAGS(0)))
        .chain(keys.iter().rev().map(|k| key(*k, KEYEVENTF_KEYUP)))
        .collect();
    // SAFETY: an array of complete INPUT values with their size.
    let sent = unsafe { SendInput(&press, size_of::<INPUT>() as i32) };
    assert_eq!(sent as usize, press.len());
}

/// What a PowerShell expression prints: another view of the same machine.
pub fn powershell(expression: &str) -> String {
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", expression])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{expression}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// A synthetic picture of one colour: a 24-bit bitmap of 2 by 2 pixels.
pub fn picture(dir: &Path, name: &str, color: [u8; 3]) -> PathBuf {
    let mut bytes = b"BM".to_vec();
    for number in [70u32, 0, 54, 40, 2, 2] {
        bytes.extend(number.to_le_bytes());
    }
    bytes.extend([1, 0, 24, 0]);
    for number in [0u32, 16, 0, 0, 0, 0] {
        bytes.extend(number.to_le_bytes());
    }
    for _row in 0..2 {
        bytes.extend(color);
        bytes.extend(color);
        bytes.extend([0, 0]);
    }
    let path = dir.join(name);
    fs::write(&path, bytes).unwrap();
    path
}
