//! `glint-desktop`: the Glint manager window (MGR-001). Thin: everything is
//! in the library.

// A release build is a GUI app with no console window on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

use std::process::ExitCode;

#[cfg(windows)]
fn main() -> ExitCode {
    // "Open with Glint" passes the file as the only argument.
    let file = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    glint_desktop::run(file)
}

/// Exit code for "not supported on this platform" (matches the CLI's 3).
#[cfg(not(windows))]
const EXIT_UNSUPPORTED: u8 = 3;

#[cfg(not(windows))]
fn main() -> ExitCode {
    eprintln!(
        "glint-desktop: the manager window is only built for Windows so far (ADR 0002, MGR-001); \
         this platform is unsupported"
    );
    ExitCode::from(EXIT_UNSUPPORTED)
}
