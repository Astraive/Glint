//! Reserved screen edges (WIN-003): `SHAppBarMessage` with an account of what is
//! registered, so that every way out of the process can give it back.

use std::collections::BTreeSet;
use std::ffi::c_void;
use std::sync::{Mutex, PoisonError};

use glint_surfaces::Anchor;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS,
    APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

use crate::displays::Rect;

/// What Explorer sends the window of a bar.
pub(super) const WM_APPBAR: u32 = WM_APP + 1;

/// The windows that Explorer keeps as bars.
static REGISTERED: Mutex<BTreeSet<isize>> = Mutex::new(BTreeSet::new());

fn data(window: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: window,
        uCallbackMessage: WM_APPBAR,
        ..Default::default()
    }
}

fn send(message: u32, data: &mut APPBARDATA) -> usize {
    // SAFETY: a complete structure of the size it names; the shell copies it.
    unsafe { SHAppBarMessage(message, data) }
}

/// Explorer now knows the window as a bar. Without Explorer it does not; it
/// announces itself when it comes back.
pub(super) fn register(window: HWND) -> bool {
    if is_registered(window) {
        return true;
    }
    let known = send(ABM_NEW, &mut data(window)) != 0;
    if known {
        registered().insert(window.0 as isize);
    }
    known
}

/// Explorer restarted and has forgotten every bar.
pub(super) fn forget_all() {
    registered().clear();
}

/// Gives the edge back. Does nothing for a window that is no bar.
pub(super) fn remove(window: HWND) {
    if registered().remove(&(window.0 as isize)) {
        send(ABM_REMOVE, &mut data(window));
    }
}

/// Gives every edge back, from any thread. For a process that is about to end
/// without its clean shutdown.
pub(crate) fn release_all() {
    let windows = std::mem::take(&mut *registered());
    for window in windows {
        send(ABM_REMOVE, &mut data(HWND(window as *mut c_void)));
    }
}

pub(super) fn is_registered(window: HWND) -> bool {
    registered().contains(&(window.0 as isize))
}

/// Tells Explorer about a change of the window that it has to know.
pub(super) fn notify(message: u32, window: HWND) {
    if is_registered(window) {
        send(message, &mut data(window));
    }
}

fn registered() -> std::sync::MutexGuard<'static, BTreeSet<isize>> {
    REGISTERED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Asks for `wanted` at `edge` and returns what Explorer gives, beside its
/// taskbar and other bars. Asks nothing when the bar is there already, since
/// every request tells all other bars to look again.
pub(super) fn negotiate(window: HWND, edge: Anchor, wanted: Rect, current: Option<Rect>) -> Rect {
    let mut request = data(window);
    request.uEdge = match edge {
        Anchor::Bottom => ABE_BOTTOM,
        Anchor::Left => ABE_LEFT,
        Anchor::Right => ABE_RIGHT,
        _ => ABE_TOP,
    };
    request.rc = to_win(wanted);
    send(ABM_QUERYPOS, &mut request);
    let free = with_thickness(edge, from_win(request.rc), wanted);
    if current == Some(free) {
        return free;
    }
    request.rc = to_win(free);
    send(ABM_SETPOS, &mut request);
    from_win(request.rc)
}

/// Explorer moves the outer side only; the bar keeps its thickness.
fn with_thickness(edge: Anchor, at: Rect, wanted: Rect) -> Rect {
    match edge {
        Anchor::Bottom => Rect {
            top: at.bottom - wanted.height(),
            ..at
        },
        Anchor::Left => Rect {
            right: at.left + wanted.width(),
            ..at
        },
        Anchor::Right => Rect {
            left: at.right - wanted.width(),
            ..at
        },
        _ => Rect {
            bottom: at.top + wanted.height(),
            ..at
        },
    }
}

pub(super) fn from_win(rect: RECT) -> Rect {
    Rect {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}

pub(super) fn to_win(rect: Rect) -> RECT {
    RECT {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}
