//! `glint-desktop`: the Glint manager's thin native host (MGR-001,
//! ADR 0011).
//!
//! The interface is the React and UI SDK app in `apps/desktop`, served from
//! assets embedded in this binary (no dev server, no remote content). This
//! crate only wires it to the core:
//!
//! - [`bridge`] reads the core's state and asks it for theme operations over
//!   local IPC (`glint-ipc`), and turns every failure into a typed, honest
//!   answer. It is portable and tested on every OS.
//! - [`discover`] reads the registries and downloads the theme the user
//!   picked; the core has no network code.
//! - [`files`] keeps the files the user dropped, opened or chose; the page
//!   only gets a number for each.
//! - [`navigation`] is the window's navigation policy: only the app's own
//!   embedded origin may load, and no page opens another window.
//! - On Windows, [`host`] opens the Tauri window and answers the commands in
//!   [`commands`], each allow-listed in `capabilities/main.json`. No command
//!   takes a path or runs anything, and the core stays the only writer.
//!   [`preview_window`] is a second window that shows themes on a simulated
//!   desktop (`glint-preview`). It may call no command.
//!
//! Windows is the only host the manager is built for (ADR 0002). Elsewhere
//! the binary reports that the platform is unsupported.

#![forbid(unsafe_code)]

pub mod bridge;
pub mod commands;
pub mod discover;
pub mod files;
pub mod navigation;
pub mod picture;
pub mod sources;

#[cfg(windows)]
pub mod host;
#[cfg(windows)]
pub mod preview_window;

#[cfg(windows)]
pub use host::run;
