//! Shows the surfaces of a theme on macOS (MAC-002, ADR 0017): borderless
//! AppKit panels with a WKWebView each.
//!
//! AppKit belongs to the main thread of a process. [`with_application`] keeps
//! that thread for it and runs the core on another; [`MacosSurfaces`] is the
//! core's side and only passes plain data across. macOS lets no program reserve
//! screen space, so a panel is an overlay below the menu bar.

mod application;
mod backend;
mod page;
mod window;

pub(crate) use application::is_running;
pub use application::with_application;
pub use backend::MacosSurfaces;
pub(crate) use backend::is_started;
