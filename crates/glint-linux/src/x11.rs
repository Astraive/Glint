//! X11 desktops through EWMH and ICCCM (LNX-010): docks and their work area,
//! the desktop layer, the window list and the workspaces.
//!
//! Every one of these is a request to the window manager, which may ignore it,
//! so what depends on it is reported as experimental. Access differs from
//! Wayland too: X11 has no permissions, so any program in the session, Glint
//! included, can read and move every window. [`Desktop`] therefore reads no
//! window titles, and changes no window that is not Glint's own.

use std::sync::Arc;
use std::thread;

use glint_events::Workspaces;
use glint_platform::{CapabilityError, CapabilityErrorCode as Code};
use glint_system::native::{Changed, Watch, join};
use x11rb::connection::Connection;
use x11rb::errors::{ConnectError, ConnectionError, ReplyError, ReplyOrIdError};
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ConfigureWindowAux,
    ConnectionExt as _, CreateWindowAux, EventMask, PropMode, Window as WindowId, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        UTF8_STRING,
        _NET_SUPPORTED,
        _NET_SUPPORTING_WM_CHECK,
        _NET_WM_NAME,
        _NET_WORKAREA,
        _NET_CLIENT_LIST,
        _NET_ACTIVE_WINDOW,
        _NET_NUMBER_OF_DESKTOPS,
        _NET_CURRENT_DESKTOP,
        _NET_WM_DESKTOP,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DOCK,
        _NET_WM_WINDOW_TYPE_DESKTOP,
        _NET_WM_WINDOW_TYPE_UTILITY,
        _NET_WM_STRUT,
        _NET_WM_STRUT_PARTIAL,
        _NET_WM_STATE,
        _NET_WM_STATE_ABOVE,
        _NET_WM_STATE_BELOW,
        _NET_WM_STATE_FULLSCREEN,
        _NET_WM_STATE_SKIP_PAGER,
        _NET_WM_STATE_SKIP_TASKBAR,
        _NET_WM_STATE_STICKY,
    }
}

/// `_NET_WM_DESKTOP` of a window that is on every workspace.
const EVERY_WORKSPACE: u32 = u32::MAX;
/// The most items of one list property that are read, in 32-bit units.
const MAX_ITEMS: u32 = 4096;

/// A rectangle in the root window's pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[expect(missing_docs, reason = "plain geometry")]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    fn right(self) -> i64 {
        i64::from(self.x) + i64::from(self.width)
    }

    fn bottom(self) -> i64 {
        i64::from(self.y) + i64::from(self.height)
    }
}

/// The screen edge a dock is attached to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(missing_docs, reason = "the four edges")]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

/// What a window of Glint's is on the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// A panel at a screen edge.
    Dock,
    /// The background, below every window.
    Desktop,
    /// Anything else: placed by Glint, and in no task list.
    Utility,
}

/// Where a window is kept among the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(missing_docs, reason = "named after what they do")]
pub enum Level {
    Below,
    Normal,
    Above,
}

/// A window of another program, or of Glint's.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Window {
    /// The window manager's number for it.
    pub id: u32,
    /// The program's class name (`WM_CLASS`).
    pub app: Option<String>,
    /// The workspace it is on, counted from 1. `None` when it is on all of them
    /// or the window manager does not say.
    pub workspace: Option<u32>,
    /// It has the keyboard.
    pub active: bool,
    /// It fills a screen.
    pub fullscreen: bool,
}

/// The `_NET_WM_STRUT_PARTIAL` value that keeps other windows off `dock`.
///
/// Struts are measured from the edges of the root window, which spans every
/// display. `None` when one of the `displays` lies between the dock's own edge
/// and that of the root window: the strut would take the space of that display.
pub fn strut(edge: Edge, dock: Rect, root: (u32, u32), displays: &[Rect]) -> Option<[u32; 12]> {
    let (root_right, root_bottom) = (i64::from(root.0), i64::from(root.1));
    let (left, top) = (i64::from(dock.x), i64::from(dock.y));
    let beside = |other: &Rect| i64::from(other.y) < dock.bottom() && top < other.bottom();
    let in_line = |other: &Rect| i64::from(other.x) < dock.right() && left < other.right();
    let blocked = displays.iter().any(|other| match edge {
        Edge::Left => beside(other) && other.right() <= left,
        Edge::Right => beside(other) && i64::from(other.x) >= dock.right(),
        Edge::Top => in_line(other) && other.bottom() <= top,
        Edge::Bottom => in_line(other) && i64::from(other.y) >= dock.bottom(),
    });
    if blocked || dock.width == 0 || dock.height == 0 {
        return None;
    }
    let number = |value: i64| u32::try_from(value).unwrap_or(0);
    let (thickness, position, start, end) = match edge {
        Edge::Left => (dock.right(), 0, top, dock.bottom()),
        Edge::Right => (root_right - left, 1, top, dock.bottom()),
        Edge::Top => (dock.bottom(), 2, left, dock.right()),
        Edge::Bottom => (root_bottom - top, 3, left, dock.right()),
    };
    let mut strut = [0; 12];
    strut[position] = number(thickness);
    strut[4 + 2 * position] = number(start);
    strut[5 + 2 * position] = number(end - 1);
    Some(strut)
}

/// Whether the strut of another window (`_NET_WM_STRUT_PARTIAL`, or the four
/// numbers of `_NET_WM_STRUT`, which has no ends) keeps `dock` off its `edge`.
fn is_in_the_way(strut: &[u32], edge: Edge, dock: Rect) -> bool {
    let (position, from, to) = match edge {
        Edge::Left => (0, i64::from(dock.y), dock.bottom()),
        Edge::Right => (1, i64::from(dock.y), dock.bottom()),
        Edge::Top => (2, i64::from(dock.x), dock.right()),
        Edge::Bottom => (3, i64::from(dock.x), dock.right()),
    };
    if strut.get(position).is_none_or(|space| *space == 0) {
        return false;
    }
    match strut.get(4 + 2 * position..6 + 2 * position) {
        // Some programs leave the ends out, and mean the whole edge.
        None | Some([0, 0]) => true,
        Some(ends) => i64::from(ends[0]) < to && i64::from(ends[1]) >= from,
    }
}

/// A connection to the X server of one session.
pub struct Desktop {
    connection: Arc<RustConnection>,
    root: WindowId,
    atoms: Atoms,
}

impl std::fmt::Debug for Desktop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Desktop")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

impl Desktop {
    /// Connects to `display`, as `DISPLAY` names it.
    ///
    /// # Errors
    ///
    /// `temporary-unavailable` when no server answers there.
    pub fn connect(display: &str) -> Result<Self, CapabilityError> {
        let (connection, screen) = x11rb::connect(Some(display)).map_err(|e| no_server(&e))?;
        let atoms = Atoms::new(&connection)
            .map_err(ReplyError::from)
            .and_then(AtomsCookie::reply)
            .map_err(|e| broken(&e))?;
        let screen = connection
            .setup()
            .roots
            .get(screen)
            .ok_or_else(|| error(Code::AdapterFailure, "the X server has no such screen"))?;
        Ok(Self {
            root: screen.root,
            connection: Arc::new(connection),
            atoms,
        })
    }

    fn numbers(&self, window: WindowId, property: u32) -> Result<Vec<u32>, ReplyError> {
        let reply = self
            .connection
            .get_property(false, window, property, AtomEnum::ANY, 0, MAX_ITEMS)?
            .reply()?;
        Ok(reply.value32().into_iter().flatten().collect())
    }

    fn number(&self, window: WindowId, property: u32) -> Result<Option<u32>, ReplyError> {
        Ok(self.numbers(window, property)?.first().copied())
    }

    /// The name of the running window manager.
    ///
    /// # Errors
    ///
    /// `unsupported-session` when none runs that follows EWMH, without which
    /// nobody honours a dock.
    pub fn window_manager(&self) -> Result<String, CapabilityError> {
        let name = || -> Result<Option<String>, ReplyError> {
            let check = self.atoms._NET_SUPPORTING_WM_CHECK;
            let Some(window) = self.number(self.root, check)? else {
                return Ok(None);
            };
            // One that ended without tidying up leaves the property behind.
            match self.number(window, check) {
                Ok(Some(own)) if own == window => {}
                Ok(_) | Err(ReplyError::X11Error(_)) => return Ok(None),
                Err(error) => return Err(error),
            }
            let name = self
                .connection
                .get_property(false, window, self.atoms._NET_WM_NAME, AtomEnum::ANY, 0, 64)?
                .reply()?;
            Ok(Some(String::from_utf8_lossy(&name.value).into_owned()))
        };
        name().map_err(|e| broken(&e))?.ok_or_else(|| {
            error(
                Code::UnsupportedSession,
                "no window manager runs that places docks",
            )
        })
    }

    /// Whether the window manager says that it keeps space free for docks.
    ///
    /// # Errors
    ///
    /// When the server does not answer.
    pub fn reserves_work_area(&self) -> Result<bool, CapabilityError> {
        let supported = self
            .numbers(self.root, self.atoms._NET_SUPPORTED)
            .map_err(|e| broken(&e))?;
        Ok([self.atoms._NET_WM_STRUT_PARTIAL, self.atoms._NET_WM_STRUT]
            .iter()
            .any(|atom| supported.contains(atom)))
    }

    /// The space that docks leave free on the current workspace, if the window
    /// manager publishes it.
    ///
    /// # Errors
    ///
    /// When the server does not answer.
    pub fn work_area(&self) -> Result<Option<Rect>, CapabilityError> {
        let read = || -> Result<Option<Rect>, ReplyError> {
            let areas = self.numbers(self.root, self.atoms._NET_WORKAREA)?;
            let current = self
                .number(self.root, self.atoms._NET_CURRENT_DESKTOP)?
                .unwrap_or(0);
            let index = usize::try_from(current).unwrap_or(0);
            let area = areas.chunks_exact(4).nth(index).or(areas.get(..4));
            Ok(area.map(|area| Rect {
                x: area[0].cast_signed(),
                y: area[1].cast_signed(),
                width: area[2],
                height: area[3],
            }))
        };
        read().map_err(|e| broken(&e))
    }

    /// The programs' windows that the window manager lists, oldest first. Docks
    /// and the desktop itself are in its list as well, but are no such windows.
    ///
    /// # Errors
    ///
    /// `unsupported-session` when it publishes no list.
    pub fn windows(&self) -> Result<Vec<Window>, CapabilityError> {
        self.window_manager()?;
        let read = || -> Result<Vec<Window>, ReplyError> {
            let active = self.number(self.root, self.atoms._NET_ACTIVE_WINDOW)?;
            let mut windows = Vec::new();
            for id in self.numbers(self.root, self.atoms._NET_CLIENT_LIST)? {
                match self.window(id, active == Some(id)) {
                    Ok(window) => windows.extend(window),
                    // It was closed meanwhile.
                    Err(ReplyError::X11Error(_)) => {}
                    Err(error) => return Err(error),
                }
            }
            Ok(windows)
        };
        read().map_err(|e| broken(&e))
    }

    fn window(&self, id: WindowId, active: bool) -> Result<Option<Window>, ReplyError> {
        let kinds = self.numbers(id, self.atoms._NET_WM_WINDOW_TYPE)?;
        if kinds.iter().any(|kind| {
            [
                self.atoms._NET_WM_WINDOW_TYPE_DOCK,
                self.atoms._NET_WM_WINDOW_TYPE_DESKTOP,
            ]
            .contains(kind)
        }) {
            return Ok(None);
        }
        let class = self
            .connection
            .get_property(false, id, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256)?
            .reply()?;
        // Two strings, each with a NUL at its end: the instance and the class.
        let app = class
            .value
            .split(|byte| *byte == 0)
            .nth(1)
            .filter(|name| !name.is_empty())
            .map(|name| String::from_utf8_lossy(name).into_owned());
        let states = self.numbers(id, self.atoms._NET_WM_STATE)?;
        Ok(Some(Window {
            id,
            app,
            workspace: self
                .number(id, self.atoms._NET_WM_DESKTOP)?
                .filter(|workspace| *workspace != EVERY_WORKSPACE)
                .and_then(|workspace| workspace.checked_add(1)),
            active,
            fullscreen: states.contains(&self.atoms._NET_WM_STATE_FULLSCREEN),
        }))
    }

    /// The active workspace and how many there are.
    ///
    /// # Errors
    ///
    /// `unsupported-session` when the window manager has none.
    pub fn workspaces(&self) -> Result<Workspaces, CapabilityError> {
        let read = || -> Result<Option<Workspaces>, ReplyError> {
            let count = self.number(self.root, self.atoms._NET_NUMBER_OF_DESKTOPS)?;
            let active = self.number(self.root, self.atoms._NET_CURRENT_DESKTOP)?;
            Ok(active
                .and_then(|active| active.checked_add(1))
                .zip(count)
                .and_then(|(active, count)| Workspaces::new(active, count)))
        };
        read()
            .map_err(|e| broken(&e))?
            .ok_or_else(|| error(Code::UnsupportedSession, "this desktop has no workspaces"))
    }

    /// Asks the window manager for workspace `index`, counted from 1.
    ///
    /// # Errors
    ///
    /// `invalid-state` when there is no such workspace.
    pub fn switch_workspace(&self, index: u32) -> Result<(), CapabilityError> {
        let count = self.workspaces()?.count();
        if index == 0 || index > count {
            return Err(error(
                Code::InvalidState,
                &format!("there are {count} workspaces"),
            ));
        }
        self.tell(self.root, self.atoms._NET_CURRENT_DESKTOP, [index - 1, 0])
            .map_err(|e| broken(&e))
    }

    /// Says what one of Glint's own windows is, before it is shown for the first
    /// time. Window managers read it then.
    ///
    /// # Errors
    ///
    /// When the server refuses it.
    pub fn describe(&self, window: u32, role: Role) -> Result<(), CapabilityError> {
        let kind = match role {
            Role::Dock => self.atoms._NET_WM_WINDOW_TYPE_DOCK,
            Role::Desktop => self.atoms._NET_WM_WINDOW_TYPE_DESKTOP,
            Role::Utility => self.atoms._NET_WM_WINDOW_TYPE_UTILITY,
        };
        self.replace(
            window,
            self.atoms._NET_WM_WINDOW_TYPE,
            AtomEnum::ATOM,
            &[kind],
        )
        .map_err(|e| broken(&e))
    }

    /// Whether a dock of another program has space at `edge` where `dock` would
    /// be. `own` are Glint's docks: the window manager lists one for a moment
    /// after it is gone.
    ///
    /// # Errors
    ///
    /// When the server does not answer.
    pub fn is_edge_taken(
        &self,
        edge: Edge,
        dock: Rect,
        own: &[u32],
    ) -> Result<bool, CapabilityError> {
        // A window has none, or was closed meanwhile.
        let numbers = |id, property| match self.numbers(id, property) {
            Err(ReplyError::X11Error(_)) => Ok(Vec::new()),
            other => other,
        };
        let read = || -> Result<bool, ReplyError> {
            for id in self.numbers(self.root, self.atoms._NET_CLIENT_LIST)? {
                if own.contains(&id) {
                    continue;
                }
                let mut strut = numbers(id, self.atoms._NET_WM_STRUT_PARTIAL)?;
                if strut.is_empty() {
                    strut = numbers(id, self.atoms._NET_WM_STRUT)?;
                }
                if is_in_the_way(&strut, edge, dock) {
                    return Ok(true);
                }
            }
            Ok(false)
        };
        read().map_err(|e| broken(&e))
    }

    /// The [`strut`] of a dock in this root window, which has another size after
    /// each change of the displays.
    ///
    /// # Errors
    ///
    /// When the server does not answer.
    pub fn strut(
        &self,
        edge: Edge,
        dock: Rect,
        displays: &[Rect],
    ) -> Result<Option<[u32; 12]>, CapabilityError> {
        let read = || self.connection.get_geometry(self.root)?.reply();
        let root = read().map_err(|e: ReplyError| broken(&e))?;
        let size = (root.width.into(), root.height.into());
        Ok(strut(edge, dock, size, displays))
    }

    /// Keeps other windows off the dock `window` with a [`strut`], or with `None` stops
    /// doing so.
    ///
    /// # Errors
    ///
    /// When the server refuses it.
    pub fn reserve(&self, window: u32, strut: Option<[u32; 12]>) -> Result<(), CapabilityError> {
        let set = || -> Result<(), ReplyError> {
            let Some(strut) = strut else {
                for property in [self.atoms._NET_WM_STRUT_PARTIAL, self.atoms._NET_WM_STRUT] {
                    self.connection.delete_property(window, property)?.check()?;
                }
                return Ok(());
            };
            let cardinal = AtomEnum::CARDINAL;
            self.replace(window, self.atoms._NET_WM_STRUT_PARTIAL, cardinal, &strut)?;
            // For window managers from before the partial one.
            self.replace(window, self.atoms._NET_WM_STRUT, cardinal, &strut[..4])
        };
        set().map_err(|e| broken(&e))
    }

    /// Puts one of Glint's own windows, which is shown, in its place.
    ///
    /// # Errors
    ///
    /// When the server refuses it.
    pub fn place(&self, window: u32, area: Rect, level: Level) -> Result<(), CapabilityError> {
        let place = || -> Result<(), ReplyError> {
            const ADD: u32 = 1;
            let atoms = &self.atoms;
            let state = atoms._NET_WM_STATE;
            self.tell(
                window,
                state,
                [
                    ADD,
                    atoms._NET_WM_STATE_SKIP_TASKBAR,
                    atoms._NET_WM_STATE_SKIP_PAGER,
                    1,
                ],
            )?;
            let level = match level {
                Level::Below => atoms._NET_WM_STATE_BELOW,
                Level::Normal => 0,
                Level::Above => atoms._NET_WM_STATE_ABOVE,
            };
            self.tell(window, state, [ADD, atoms._NET_WM_STATE_STICKY, level, 1])?;
            self.tell(window, atoms._NET_WM_DESKTOP, [EVERY_WORKSPACE, 1, 0, 0])?;
            let area = ConfigureWindowAux::new()
                .x(area.x)
                .y(area.y)
                .width(area.width.max(1))
                .height(area.height.max(1));
            self.connection.configure_window(window, &area)?.check()
        };
        place().map_err(|e| broken(&e))
    }

    /// Calls `changed` when the workspaces, the active window or its state may
    /// have changed.
    ///
    /// # Errors
    ///
    /// When the server refuses it or no thread can start.
    pub fn watch(self, changed: Changed) -> Result<Watch, CapabilityError> {
        let start = || -> Result<WindowId, ReplyOrIdError> {
            let events = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
            self.connection
                .change_window_attributes(self.root, &events)?
                .check()?;
            // A window of its own, never shown, through which it is told to stop.
            let own = self.connection.generate_id()?;
            self.connection
                .create_window(
                    0,
                    own,
                    self.root,
                    0,
                    0,
                    1,
                    1,
                    0,
                    WindowClass::INPUT_ONLY,
                    0,
                    &CreateWindowAux::new(),
                )?
                .check()?;
            Ok(own)
        };
        let own = start().map_err(|e| error(Code::AdapterFailure, &e.to_string()))?;
        let connection = self.connection.clone();
        let interesting = [
            self.atoms._NET_CURRENT_DESKTOP,
            self.atoms._NET_NUMBER_OF_DESKTOPS,
            self.atoms._NET_ACTIVE_WINDOW,
            self.atoms._NET_CLIENT_LIST,
            self.atoms._NET_WM_STATE,
        ];
        let worker = thread::Builder::new()
            .name("glint-x11-watch".to_owned())
            .spawn(move || {
                self.follow_active();
                loop {
                    match self.connection.wait_for_event() {
                        Ok(Event::PropertyNotify(event)) if interesting.contains(&event.atom) => {
                            if event.atom == self.atoms._NET_ACTIVE_WINDOW {
                                self.follow_active();
                            }
                            changed();
                        }
                        Ok(Event::ClientMessage(event)) if event.window == own => return,
                        Ok(_) => {}
                        // The session ended.
                        Err(_) => return changed(),
                    }
                }
            })
            .map_err(|e| error(Code::AdapterFailure, &e.to_string()))?;
        Ok(Box::new(DesktopWatch {
            connection,
            own,
            worker: Some(worker),
        }))
    }

    /// Hears of it when the active window starts or stops to fill the screen.
    fn follow_active(&self) {
        let events = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        if let Ok(Some(active)) = self.number(self.root, self.atoms._NET_ACTIVE_WINDOW)
            && active != 0
            && let Ok(asked) = self.connection.change_window_attributes(active, &events)
        {
            // It may be closed already.
            asked.ignore_error();
        }
    }

    fn replace(
        &self,
        window: WindowId,
        property: u32,
        kind: AtomEnum,
        values: &[u32],
    ) -> Result<(), ReplyError> {
        self.connection
            .change_property32(PropMode::REPLACE, window, property, kind, values)?
            .check()
    }

    /// A request to the window manager about `window`.
    fn tell<const N: usize>(
        &self,
        window: WindowId,
        kind: u32,
        values: [u32; N],
    ) -> Result<(), ReplyError> {
        let mut data = [0; 5];
        data[..N].copy_from_slice(&values);
        let event = ClientMessageEvent::new(32, window, kind, data);
        let to = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        self.connection
            .send_event(false, self.root, to, event)?
            .check()
    }
}

struct DesktopWatch {
    connection: Arc<RustConnection>,
    own: WindowId,
    worker: Option<thread::JoinHandle<()>>,
}

impl Drop for DesktopWatch {
    fn drop(&mut self) {
        let stop = ClientMessageEvent::new(32, self.own, AtomEnum::INTEGER, [0; 5]);
        let sent = self
            .connection
            .send_event(false, self.own, EventMask::NO_EVENT, stop)
            .map(|cookie| cookie.check());
        // A server that is gone has ended the thread already.
        if matches!(sent, Ok(Ok(()))) {
            join(&mut self.worker);
        }
    }
}

fn no_server(failure: &ConnectError) -> CapabilityError {
    error(
        Code::TemporaryUnavailable,
        &format!("the X server does not answer ({failure})"),
    )
}

fn broken(failure: &ReplyError) -> CapabilityError {
    match failure {
        ReplyError::ConnectionError(ConnectionError::IoError(_)) => error(
            Code::TemporaryUnavailable,
            "the connection to the X server was lost",
        ),
        other => error(Code::AdapterFailure, &format!("the X server: {other}")),
    }
}

fn error(code: Code, message: &str) -> CapabilityError {
    CapabilityError::new(code, None, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn a_strut_is_measured_from_the_root_windows_edges() {
        let screen = rect(0, 0, 1920, 1080);
        let root = (1920, 1080);
        assert_eq!(
            strut(Edge::Top, rect(0, 0, 1920, 44), root, &[screen]),
            Some([0, 0, 44, 0, 0, 0, 0, 0, 0, 1919, 0, 0])
        );
        assert_eq!(
            strut(Edge::Bottom, rect(0, 1036, 1920, 44), root, &[screen]),
            Some([0, 0, 0, 44, 0, 0, 0, 0, 0, 0, 0, 1919])
        );
        assert_eq!(
            strut(Edge::Left, rect(0, 0, 60, 1080), root, &[screen]),
            Some([60, 0, 0, 0, 0, 1079, 0, 0, 0, 0, 0, 0])
        );
        assert_eq!(
            strut(Edge::Right, rect(1860, 0, 60, 1080), root, &[screen]),
            Some([0, 60, 0, 0, 0, 0, 0, 1079, 0, 0, 0, 0])
        );
    }

    #[test]
    fn only_a_dock_beside_it_is_in_the_way() {
        let right_display = rect(1920, 0, 1280, 44);
        let left = [0, 0, 30, 0, 0, 0, 0, 0, 0, 1919, 0, 0];
        let right = [0, 0, 30, 0, 0, 0, 0, 0, 1920, 3199, 0, 0];
        assert!(!is_in_the_way(&left, Edge::Top, right_display));
        assert!(is_in_the_way(&right, Edge::Top, right_display));
        assert!(!is_in_the_way(&right, Edge::Bottom, right_display));
        // Without ends it is the whole edge.
        assert!(is_in_the_way(&[0, 0, 30, 0], Edge::Top, right_display));
        assert!(is_in_the_way(
            &[0, 0, 30, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            Edge::Top,
            right_display
        ));
        assert!(!is_in_the_way(&[], Edge::Top, right_display));
    }

    #[test]
    fn a_strut_never_takes_the_space_of_another_display() {
        // The second display is right of the first and lower.
        let displays = [rect(0, 0, 1920, 1080), rect(1920, 200, 1280, 720)];
        let root = (3200, 1080);
        let on_second = |edge, dock| strut(edge, dock, root, &displays);
        // Nothing lies above or below it, so the gap counts too.
        assert_eq!(
            on_second(Edge::Top, rect(1920, 200, 1280, 44)),
            Some([0, 0, 244, 0, 0, 0, 0, 0, 1920, 3199, 0, 0])
        );
        assert_eq!(
            on_second(Edge::Bottom, rect(1920, 876, 1280, 44)),
            Some([0, 0, 0, 204, 0, 0, 0, 0, 0, 0, 1920, 3199])
        );
        assert_eq!(on_second(Edge::Left, rect(1920, 200, 60, 720)), None);
        assert_eq!(on_second(Edge::Right, rect(1860, 0, 60, 1080)), None);
        assert_eq!(on_second(Edge::Top, rect(0, 0, 0, 0)), None);
    }
}
