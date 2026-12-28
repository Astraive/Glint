//! Shows the surfaces of a theme on a Linux desktop (LNX-003, LNX-009,
//! LNX-010; ADR 0017).
//!
//! [`HostPlan`] says how this session can show them: as Wayland layer surfaces,
//! as X11 docks, or as ordinary windows with the reason. It opens nothing.
//! `LinuxSurfaces` does, in a build with the `gtk` feature, which needs GTK 4,
//! gtk4-layer-shell and WebKitGTK 6.0.

#[cfg(all(target_os = "linux", feature = "gtk"))]
mod backend;
#[cfg(all(target_os = "linux", feature = "gtk"))]
mod page;
#[cfg(all(target_os = "linux", feature = "gtk"))]
mod window;

use std::sync::{Mutex, PoisonError};

use glint_platform::{CapabilityError, CapabilityErrorCode as Code};
use glint_surfaces::PlacementKind;

use crate::{Compositor, LayerShellAdvertisement, SessionDiscovery, SessionKind};

#[cfg(all(target_os = "linux", feature = "gtk"))]
pub use backend::LinuxSurfaces;

/// How surfaces become windows in a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum HostMode {
    /// Wayland layer surfaces.
    LayerShell,
    /// X11 windows that the window manager places by their EWMH hints.
    X11,
    /// Ordinary windows, which the desktop places like any other.
    Window,
}

/// How one kind of placement works out in a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PlacementMode {
    /// Where the theme asks for it.
    Native,
    /// As a window among the others, wherever the desktop puts it.
    Overlay,
    /// Not at all.
    Unsupported,
}

/// What a host can do in one session, and why not more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostPlan {
    mode: HostMode,
    limit: Option<CapabilityError>,
}

impl HostPlan {
    /// The plan for `session`.
    ///
    /// # Errors
    ///
    /// `unsupported-session` for a session without a display, and the error of
    /// a compositor that could not be asked.
    pub fn of(session: &SessionDiscovery) -> Result<Self, CapabilityError> {
        match (session.kind, &session.layer_shell) {
            (_, LayerShellAdvertisement::Advertised { .. }) => Ok(Self {
                mode: HostMode::LayerShell,
                limit: None,
            }),
            (SessionKind::X11, _) => Ok(Self {
                mode: HostMode::X11,
                limit: None,
            }),
            (SessionKind::Wayland, LayerShellAdvertisement::ProbeFailed(error)) => {
                Err(error.clone())
            }
            (SessionKind::Wayland, _) => Ok(Self::window(session.compositor)),
            _ => Err(CapabilityError::new(
                Code::UnsupportedSession,
                None,
                "this session has no Wayland or X11 display",
            )),
        }
    }

    fn window(compositor: Compositor) -> Self {
        let who = match compositor {
            Compositor::Mutter => "GNOME lets only its own extensions add",
            _ => "This desktop does not let programs add",
        };
        Self {
            mode: HostMode::Window,
            limit: Some(CapabilityError::new(
                Code::UnsupportedSession,
                None,
                format!("{who} panels, so Glint shows its surfaces in ordinary windows"),
            )),
        }
    }

    /// How surfaces become windows.
    pub fn mode(&self) -> HostMode {
        self.mode
    }

    /// Why the session gets ordinary windows only: `unsupported-session`, with
    /// a text for the user.
    pub fn limit(&self) -> Option<&CapabilityError> {
        self.limit.as_ref()
    }

    /// How surfaces of `kind` are placed. The [`limit`](Self::limit) explains
    /// anything but [`PlacementMode::Native`].
    pub fn placement(&self, kind: PlacementKind) -> PlacementMode {
        match (self.mode, kind) {
            (HostMode::LayerShell | HostMode::X11, _) => PlacementMode::Native,
            // Nothing keeps an ordinary window below the others.
            (HostMode::Window, PlacementKind::Desktop) => PlacementMode::Unsupported,
            (HostMode::Window, _) => PlacementMode::Overlay,
        }
    }

    /// Whether a panel at an edge can keep other windows off it.
    pub fn reserves_work_area(&self) -> bool {
        self.mode != HostMode::Window
    }

    /// The name of the backend, for diagnostics.
    pub fn name(&self) -> &'static str {
        match self.mode {
            HostMode::LayerShell => "linux-layer-shell",
            HostMode::X11 => "linux-x11",
            HostMode::Window => "linux-window",
        }
    }
}

/// The host of this process. GTK allows one at most, for the life of a process.
static RUNNING: Mutex<Option<HostPlan>> = Mutex::new(None);

/// The plan of the host that runs in this process.
pub(crate) fn running() -> Option<HostPlan> {
    RUNNING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

#[cfg(all(target_os = "linux", feature = "gtk"))]
fn set_running(plan: Option<HostPlan>) {
    *RUNNING.lock().unwrap_or_else(PoisonError::into_inner) = plan;
}

#[cfg(all(target_os = "linux", feature = "gtk"))]
pub(crate) fn backend_error(error: &CapabilityError) -> glint_surfaces::BackendError {
    use glint_platform::ErrorCategory;
    use glint_surfaces::{BackendError, BackendErrorKind};

    let kind = match error.category() {
        ErrorCategory::Unsupported => BackendErrorKind::Unsupported,
        ErrorCategory::Permission => BackendErrorKind::PermissionDenied,
        ErrorCategory::Unavailable => BackendErrorKind::Unavailable,
        ErrorCategory::Timeout => BackendErrorKind::Timeout,
        _ => BackendErrorKind::Failure,
    };
    BackendError::new(kind, error.message())
}
