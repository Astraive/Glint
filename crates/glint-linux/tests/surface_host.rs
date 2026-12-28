//! LNX-003, LNX-010: real GTK windows with real WebKitGTK pages. Needs a display
//! with a window manager, which has to help a page that wants the whole screen:
//! `xvfb-run sh -c 'openbox & cargo test -p glint-linux --features gtk --test surface_host -- --ignored'`.
//!
//! The same with the real core and the default theme:
//! `apps/daemon/e2e/linux-surfaces.sh`.
#![cfg(all(target_os = "linux", feature = "gtk"))]

#[path = "../../glint-renderer/tests/support/mod.rs"]
mod themes;
#[path = "../../glint-renderer/tests/support/webkit_host.rs"]
mod webkit_host;

use std::path::Path;
use std::process::Command;

use glint_platform::PlatformSession;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, MapState};

/// Every window on the screen with its place, and the files where downloads go.
fn outside() -> Vec<String> {
    let (connection, screen) = x11rb::connect(None).unwrap();
    let root = connection.setup().roots[screen].root;
    let mut seen = Vec::new();
    for window in connection
        .query_tree(root)
        .unwrap()
        .reply()
        .unwrap()
        .children
    {
        // One that is closed meanwhile is not on the screen.
        let (Ok(state), Ok(place)) = (
            connection.get_window_attributes(window).unwrap().reply(),
            connection.get_geometry(window).unwrap().reply(),
        ) else {
            continue;
        };
        if state.map_state == MapState::VIEWABLE {
            seen.push(format!(
                "{window:#x} {}x{}+{}+{}",
                place.width, place.height, place.x, place.y
            ));
        }
    }
    let home = std::env::var("HOME").unwrap();
    for folder in [home.clone(), format!("{home}/Downloads")] {
        for entry in Path::new(&folder).read_dir().into_iter().flatten() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            if name.contains("glint-test") {
                seen.push(name);
            }
        }
    }
    seen
}

/// A click of the user in the middle of the top edge.
fn click() {
    let done = Command::new("xdotool")
        .args(["mousemove", "600", "20", "click", "1"])
        .status()
        .expect("xdotool");
    assert!(done.success());
}

// One test and one host: GTK belongs to the first thread of a process that uses
// it.
#[test]
#[ignore = "needs a display"]
fn pages_open_close_and_stay_in_their_windows() {
    let host = glint_linux::surface_host(&PlatformSession::current())
        .expect("a Linux session")
        .unwrap();
    let host = webkit_host::it_closes_and_opens_again(host);
    let (host, refused) = webkit_host::a_panel_follows_another(host);
    let host = webkit_host::a_click_does_not_let_a_page_out(host, click, outside);
    assert_eq!(refused, 0);
    webkit_host::a_page_stays_in_its_window(host);
}
