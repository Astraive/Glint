//! System state for themes: the ports that native adapters implement
//! ([`native`], [`wallpaper`]) and simulated providers for tests ([`mock`]).
//! It reads no OS or renderer data itself; the adapters live in
//! `glint-windows`, `glint-linux` and `glint-macos`. The two Unix ones share
//! `session_end`, the signals that end a session.
#![forbid(unsafe_code)]
pub mod mock;
pub mod native;
#[cfg(unix)]
pub mod session_end;
pub mod tool;
pub mod wallpaper;
