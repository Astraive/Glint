//! EWMH docks, the desktop layer and the workspaces (LNX-010) with a real
//! window manager. `x11-window-managers.sh` runs this under Xvfb, once for each
//! of several window managers; that is a virtual screen, not a desktop somebody
//! uses.
#![cfg(target_os = "linux")]

use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use glint_linux::x11::{Desktop, Edge, Level, Rect, Role};
use glint_platform::CapabilityErrorCode as Code;
use x11rb::connection::Connection;
use x11rb::protocol::randr::{ConnectionExt as _, SetConfig};
use x11rb::protocol::xproto::{
    AtomEnum, ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, WindowClass,
};
use x11rb::rust_connection::RustConnection;

const HEIGHT: u32 = 44;

fn display() -> String {
    std::env::var("DISPLAY").expect("an X server")
}

/// Waits for `check`: a window manager answers when it gets to it.
fn eventually(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !check() {
        assert!(Instant::now() < deadline, "not within 10 s: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

struct Client {
    connection: RustConnection,
    root: u32,
    size: Rect,
}

impl Client {
    fn new() -> Self {
        let (connection, screen) = x11rb::connect(Some(&display())).unwrap();
        let screen = &connection.setup().roots[screen];
        let size = Rect {
            x: 0,
            y: 0,
            width: screen.width_in_pixels.into(),
            height: screen.height_in_pixels.into(),
        };
        Self {
            root: screen.root,
            size,
            connection,
        }
    }

    fn window(&self) -> u32 {
        let id = self.connection.generate_id().unwrap();
        self.connection
            .create_window(
                0,
                id,
                self.root,
                300,
                300,
                200,
                100,
                0,
                WindowClass::INPUT_OUTPUT,
                0,
                &CreateWindowAux::new(),
            )
            .unwrap()
            .check()
            .unwrap();
        id
    }

    fn map(&self, window: u32) {
        self.connection.map_window(window).unwrap().check().unwrap();
    }

    fn workspace(&self, window: u32) -> Option<u32> {
        let property = self
            .connection
            .intern_atom(false, b"_NET_WM_DESKTOP")
            .unwrap()
            .reply()
            .unwrap()
            .atom;
        self.connection
            .get_property(false, window, property, AtomEnum::CARDINAL, 0, 1)
            .unwrap()
            .reply()
            .unwrap()
            .value32()?
            .next()
    }

    fn position(&self, window: u32) -> (i32, i32) {
        let own = self
            .connection
            .translate_coordinates(window, self.root, 0, 0)
            .unwrap()
            .reply()
            .unwrap();
        (own.dst_x.into(), own.dst_y.into())
    }
}

#[test]
fn a_display_that_is_not_there_is_an_error() {
    let error = Desktop::connect(":4095").unwrap_err();
    assert_eq!(error.code(), Code::TemporaryUnavailable);
}

#[test]
#[ignore = "needs an X server without a window manager in GLINT_TEST_BARE_DISPLAY"]
fn without_a_window_manager_nothing_is_promised() {
    let bare = std::env::var("GLINT_TEST_BARE_DISPLAY").expect("a bare X server");
    let desktop = Desktop::connect(&bare).unwrap();
    for error in [
        desktop.window_manager().unwrap_err(),
        desktop.windows().unwrap_err(),
        desktop.workspaces().unwrap_err(),
    ] {
        assert_eq!(error.code(), Code::UnsupportedSession, "{error}");
    }
    assert!(!desktop.reserves_work_area().unwrap());
    assert_eq!(desktop.work_area().unwrap(), None);
}

#[test]
#[ignore = "needs an X server without a window manager in GLINT_TEST_BARE_DISPLAY"]
fn a_strut_follows_the_size_of_the_screen() {
    let bare = std::env::var("GLINT_TEST_BARE_DISPLAY").expect("a bare X server");
    let (connection, screen) = x11rb::connect(Some(&bare)).unwrap();
    let screen = &connection.setup().roots[screen];
    let (root, before) = (
        screen.root,
        (screen.width_in_pixels, screen.height_in_pixels),
    );
    // The virtual display goes, so that the root window may be smaller than it.
    let resources = connection
        .randr_get_screen_resources_current(root)
        .unwrap()
        .reply()
        .unwrap();
    let off = connection
        .randr_set_crtc_config(
            resources.crtcs[0],
            0,
            resources.config_timestamp,
            0,
            0,
            0,
            x11rb::protocol::randr::Rotation::ROTATE0,
            &[],
        )
        .unwrap()
        .reply()
        .unwrap();
    assert_eq!(off.status, SetConfig::SUCCESS);
    let resize = |(width, height): (u16, u16)| {
        connection
            .randr_set_screen_size(root, width, height, 300, 200)
            .unwrap()
            .check()
            .unwrap();
    };
    let docks = |desktop: &Desktop, (width, height): (u16, u16)| {
        let whole = Rect {
            x: 0,
            y: 0,
            width: width.into(),
            height: height.into(),
        };
        let bottom = Rect {
            y: i32::from(height) - HEIGHT.cast_signed(),
            height: HEIGHT,
            ..whole
        };
        let right = Rect {
            x: i32::from(width) - HEIGHT.cast_signed(),
            width: HEIGHT,
            ..whole
        };
        let reserved = |edge, dock| desktop.strut(edge, dock, &[whole]).unwrap().unwrap();
        (
            reserved(Edge::Bottom, bottom)[3],
            reserved(Edge::Right, right)[1],
        )
    };
    let small = (before.0 - 256, before.1 - 200);
    let early = Desktop::connect(&bare).unwrap();
    assert_eq!(docks(&early, before), (HEIGHT, HEIGHT));
    resize(small);
    assert_eq!(docks(&early, small), (HEIGHT, HEIGHT), "smaller");
    let late = Desktop::connect(&bare).unwrap();
    resize(before);
    assert_eq!(docks(&late, before), (HEIGHT, HEIGHT), "larger");
}

#[test]
#[ignore = "needs an X server with a window manager in DISPLAY"]
fn a_dock_keeps_its_edge_free() {
    let desktop = Desktop::connect(&display()).unwrap();
    println!("window manager: {}", desktop.window_manager().unwrap());
    println!(
        "advertises struts: {}",
        desktop.reserves_work_area().unwrap()
    );
    let client = Client::new();
    // Smaller than the screen when the window manager has a bar of its own.
    let before = desktop.work_area().unwrap().unwrap();
    println!("work area before: {before:?}");
    let area = Rect {
        height: HEIGHT,
        ..client.size
    };
    let taken = |own: &[u32]| desktop.is_edge_taken(Edge::Top, area, own).unwrap();
    assert!(!taken(&[]));

    let dock = client.window();
    let strut = desktop.strut(Edge::Top, area, &[client.size]).unwrap();
    desktop.describe(dock, Role::Dock).unwrap();
    desktop.reserve(dock, strut).unwrap();
    client.map(dock);
    desktop.place(dock, area, Level::Above).unwrap();
    eventually("the dock is at the top", || client.position(dock) == (0, 0));
    eventually("the edge is taken", || taken(&[]));
    assert!(!taken(&[dock]), "but not for its own program");
    let free = Rect {
        y: HEIGHT.cast_signed(),
        height: before.height - HEIGHT,
        ..before
    };
    eventually("the work area starts below the dock", || {
        desktop.work_area().unwrap() == Some(free)
    });
    eventually("it is on every workspace", || {
        client.workspace(dock) == Some(u32::MAX)
    });
    // It is no window that somebody would switch to.
    let listed = desktop.windows().unwrap();
    assert!(listed.iter().all(|window| window.id != dock), "{listed:?}");

    client
        .connection
        .unmap_window(dock)
        .unwrap()
        .check()
        .unwrap();
    eventually("the work area is back", || {
        desktop.work_area().unwrap() == Some(before)
    });
    client
        .connection
        .destroy_window(dock)
        .unwrap()
        .check()
        .unwrap();
}

#[test]
#[ignore = "needs an X server with a window manager in DISPLAY"]
fn a_desktop_window_lies_below_the_others() {
    let desktop = Desktop::connect(&display()).unwrap();
    let client = Client::new();
    let ordinary = client.window();
    client.map(ordinary);
    thread::sleep(Duration::from_millis(500));
    println!("listed: {:?}", desktop.windows().unwrap());
    eventually("the window is listed", || {
        desktop
            .windows()
            .unwrap()
            .iter()
            .any(|window| window.id == ordinary && window.workspace.is_some())
    });
    let background = client.window();
    desktop.describe(background, Role::Desktop).unwrap();
    client.map(background);
    desktop
        .place(background, client.size, Level::Below)
        .unwrap();
    eventually("it covers the screen", || {
        client.position(background) == (0, 0)
    });
    // Asking to be on top does not help it.
    client
        .connection
        .configure_window(
            background,
            &ConfigureWindowAux::new().stack_mode(x11rb::protocol::xproto::StackMode::ABOVE),
        )
        .unwrap()
        .check()
        .unwrap();
    thread::sleep(Duration::from_millis(300));
    let at = client
        .connection
        .translate_coordinates(client.root, client.root, 310, 310)
        .unwrap()
        .reply()
        .unwrap();
    println!("window at the ordinary one's place: {:#x}", at.child);
    let top = topmost(&client, &[ordinary, background]);
    assert_eq!(top, ordinary, "the ordinary window is above");
    for window in [ordinary, background] {
        client
            .connection
            .destroy_window(window)
            .unwrap()
            .check()
            .unwrap();
    }
}

/// Which of `windows`, or its frame, is highest in the stack.
fn topmost(client: &Client, windows: &[u32]) -> u32 {
    let tree = client
        .connection
        .query_tree(client.root)
        .unwrap()
        .reply()
        .unwrap();
    let frame = |mut window: u32| {
        loop {
            let parent = client
                .connection
                .query_tree(window)
                .unwrap()
                .reply()
                .unwrap()
                .parent;
            if parent == client.root {
                return window;
            }
            window = parent;
        }
    };
    let position = |window: &u32| {
        let frame = frame(*window);
        tree.children.iter().position(|child| *child == frame)
    };
    *windows
        .iter()
        .max_by_key(|window| position(window))
        .unwrap()
}

#[test]
#[ignore = "needs an X server with a window manager in DISPLAY"]
fn workspaces_are_read_followed_and_switched() {
    let desktop = Desktop::connect(&display()).unwrap();
    let start = desktop.workspaces().unwrap();
    println!("workspace {} of {}", start.active(), start.count());
    let refused = desktop.switch_workspace(start.count() + 1).unwrap_err();
    assert_eq!(refused.code(), Code::InvalidState);
    let (changed, changes) = mpsc::channel();
    let watch = Desktop::connect(&display())
        .unwrap()
        .watch(Arc::new(move || {
            let _ = changed.send(());
        }))
        .unwrap();
    if start.count() > 1 {
        let next = start.active() % start.count() + 1;
        desktop.switch_workspace(next).unwrap();
        changes.recv_timeout(Duration::from_secs(10)).unwrap();
        eventually("the other workspace is active", || {
            desktop.workspaces().unwrap().active() == next
        });
        desktop.switch_workspace(start.active()).unwrap();
    }
    drop(watch);
}
