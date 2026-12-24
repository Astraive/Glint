//! LNX-003: real GTK windows with real WebKitGTK pages. Needs a display:
//! `xvfb-run cargo test -p glint-linux --features gtk --test surface_host -- --ignored`.
//!
//! The same with the real core and the default theme:
//! `apps/daemon/e2e/linux-surfaces.sh`.
#![cfg(all(target_os = "linux", feature = "gtk"))]

#[path = "../../glint-renderer/tests/support/mod.rs"]
mod themes;
#[path = "../../glint-renderer/tests/support/webkit_host.rs"]
mod webkit_host;

use glint_platform::PlatformSession;

// One test and one host: GTK belongs to the first thread of a process that uses
// it.
#[test]
#[ignore = "needs a display"]
fn pages_open_close_and_stay_in_their_windows() {
    let host = glint_linux::surface_host(&PlatformSession::current())
        .expect("a Linux session")
        .unwrap();
    let host = webkit_host::it_closes_and_opens_again(host);
    webkit_host::a_page_stays_in_its_window(host);
}
