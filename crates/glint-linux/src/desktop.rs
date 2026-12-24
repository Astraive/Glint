//! Preferences of the user's desktop that Glint can change and put back:
//! the GTK colour scheme and cursor ([`gtk`]), Plasma's colour scheme and
//! global theme ([`plasma`]) and the wallpaper ([`wallpaper`]).
//!
//! Each is a [`NativeAdapter`]: the core only calls it after the user approved
//! the change, with the value from before in the apply journal. Everything goes
//! through the desktop's own documented tool or interface, and is read back.
//! Nothing here restyles single applications, installs a theme or touches the
//! compositor.

mod gtk;
mod plasma;
mod wallpaper;

use std::path::PathBuf;

use glint_installer::{NativeAdapter, NativeError, NativeErrorKind};
use glint_platform::{Availability, CapabilityError, CapabilityErrorCode, ErrorCategory};
use glint_system::wallpaper::WallpaperAdapter;

pub(crate) use gtk::accessibility;
pub use gtk::{CURSOR_THEME, GTK_ADAPTER, GTK_COLOR_SCHEME, GtkAdapter};
pub use plasma::{KDE_COLOR_SCHEME, KDE_GLOBAL_THEME, PLASMA_ADAPTER, PlasmaAdapter};
pub use wallpaper::{LinuxWallpaper, WALLPAPER_ADAPTER};

use crate::environment::Environment;
use crate::system::unavailable;
use crate::{Compositor, DesktopEnvironment, SessionDiscovery};

/// The adapters for `session`. The wallpaper adapter is always there and says
/// so when the session has no way to set one.
pub fn native_adapters(
    session: &SessionDiscovery,
    environment: &Environment,
) -> Vec<Box<dyn NativeAdapter>> {
    let mut adapters: Vec<Box<dyn NativeAdapter>> = vec![Box::new(WallpaperAdapter::new(
        WALLPAPER_ADAPTER,
        LinuxWallpaper::of(session, environment),
    ))];
    if uses_gtk_settings(session) {
        adapters.push(Box::new(GtkAdapter::new(environment)));
    }
    if session.desktop == DesktopEnvironment::KdePlasma {
        adapters.push(Box::new(PlasmaAdapter::new(environment)));
    }
    adapters
}

/// Whether the wallpaper can be set now.
pub(crate) fn wallpaper_state(
    session: &SessionDiscovery,
    environment: &Environment,
) -> Availability {
    state(LinuxWallpaper::of(session, environment).probe())
}

/// Whether the desktop's appearance can be changed now.
pub(crate) fn theme_state(session: &SessionDiscovery, environment: &Environment) -> Availability {
    state(if session.desktop == DesktopEnvironment::KdePlasma {
        PlasmaAdapter::new(environment).probe()
    } else if uses_gtk_settings(session) {
        GtkAdapter::new(environment).probe()
    } else {
        Err(unsupported_session(
            "this desktop has no appearance setting that Glint knows",
        ))
    })
}

fn state(probed: Result<(), NativeError>) -> Availability {
    match probed {
        Ok(()) => Availability::Supported,
        Err(error) => unavailable(&capability_error(&error)),
    }
}

/// GNOME keeps these settings, and GTK applications in the small compositors
/// read them. Plasma has its own and passes them on to GTK itself.
fn uses_gtk_settings(session: &SessionDiscovery) -> bool {
    session.desktop == DesktopEnvironment::Gnome
        || matches!(
            session.compositor,
            Compositor::Hyprland | Compositor::Sway | Compositor::Niri
        )
}

/// The user's and the system's icon directories, which hold cursor themes.
pub(crate) fn icon_directories() -> Vec<PathBuf> {
    let variable = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let home = variable("HOME").map(PathBuf::from);
    let mut directories = Vec::new();
    if let Some(home) = &home {
        directories.push(home.join(".icons"));
    }
    let data = variable("XDG_DATA_HOME").map(PathBuf::from);
    if let Some(data) = data.or_else(|| home.map(|home| home.join(".local/share"))) {
        directories.push(data.join("icons"));
    }
    let shared = variable("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    directories.extend(std::env::split_paths(&shared).map(|dir| dir.join("icons")));
    directories
}

fn native_error(error: &CapabilityError) -> NativeError {
    let kind = match error.category() {
        ErrorCategory::Unsupported => NativeErrorKind::Unsupported,
        ErrorCategory::Permission => NativeErrorKind::PermissionDenied,
        ErrorCategory::Unavailable => NativeErrorKind::Unavailable,
        ErrorCategory::Timeout => NativeErrorKind::Timeout,
        _ => NativeErrorKind::Failure,
    };
    NativeError::new(kind, error.message())
}

fn capability_error(error: &NativeError) -> CapabilityError {
    let code = match error.kind {
        NativeErrorKind::Unsupported => CapabilityErrorCode::UnsupportedSession,
        NativeErrorKind::PermissionDenied => CapabilityErrorCode::PermissionRequired,
        NativeErrorKind::Timeout => CapabilityErrorCode::Timeout,
        NativeErrorKind::Unavailable => CapabilityErrorCode::TemporaryUnavailable,
        _ => CapabilityErrorCode::AdapterFailure,
    };
    CapabilityError::new(code, None, &error.message)
}

fn unsupported_session(why: &str) -> NativeError {
    NativeError::new(
        NativeErrorKind::Unsupported,
        format!("{}: {why}", CapabilityErrorCode::UnsupportedSession),
    )
}

fn failure(why: impl Into<String>) -> NativeError {
    NativeError::new(NativeErrorKind::Failure, why)
}

/// A setting this adapter does not have. Nothing is passed on to a tool.
fn unknown_intent(adapter: &str, setting: &str) -> NativeError {
    NativeError::new(
        NativeErrorKind::Unsupported,
        format!("{adapter} has no setting {setting}"),
    )
}

/// Names go to a tool as one argument. One that starts with a dash would be
/// an option, and a path separator would leave the themes' directory.
fn check_name<'a>(what: &str, name: &'a str) -> Result<&'a str, NativeError> {
    let plain = !name.is_empty()
        && name.len() <= 200
        && !name.starts_with(['-', '.'])
        && !name.contains(['/', '\\'])
        && !name.contains(char::is_control);
    if plain {
        Ok(name)
    } else {
        Err(failure(format!("{name:?} is not the name of a {what}")))
    }
}
