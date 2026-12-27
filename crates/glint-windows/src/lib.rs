//! Windows capability discovery (WIN-001).
//!
//! [`WindowsAdapter::discover`] asks this Windows session what it offers,
//! through documented user-level calls: it needs no elevation, changes no
//! setting, and no family is assumed from the Windows version. A probe that
//! does not answer in time is reported as such.
//!
//! What the host offers is not yet what Glint can use. The [`CapabilityAdapter`]
//! view reports a registered capability as usable only when this build has a
//! provider for it: `WindowsSystem` for audio, power and network,
//! `WindowsWallpaper` for the wallpaper ([`native_adapters`]), `WindowsHost` for
//! theme surfaces ([`surface_host`]). It passes on why the host lacks one (for
//! example no battery) and otherwise says that the provider is missing.

#![warn(missing_docs)]

mod capabilities;
mod credentials;
mod display;
#[cfg(any(windows, test))]
mod displays;
#[cfg(windows)]
mod host;
mod login_item;
#[cfg(windows)]
mod probe;
mod session;
mod shortcut;
#[cfg(windows)]
mod system;
#[cfg(windows)]
mod wallpaper;

pub use capabilities::{WindowsCapabilityFamily, WindowsCapabilityMap};
pub use credentials::git_credentials;
pub use display::display_identity;
pub use login_item::login_item;
pub use session::watch_session_end;
pub use shortcut::{GlobalShortcut, KeyCombination, PANIC_SHORTCUT, RECOVERY_SHORTCUT};

#[cfg(windows)]
pub use host::WindowsHost;

#[cfg(windows)]
pub use system::{NetworkLabel, NetworkState, WindowsSystem};
#[cfg(windows)]
pub use wallpaper::WindowsWallpaper;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glint_installer::NativeAdapter;
#[cfg(windows)]
use glint_platform::Accessibility;
use glint_platform::{
    Capability, CapabilityAdapter, CapabilityError, PlatformAdapter, PlatformSession,
};

use glint_surfaces::{BackendError, SurfaceBackend};
use glint_system::native::SystemBackend;
use glint_system::wallpaper::SlideshowControl;
#[cfg(windows)]
use glint_system::wallpaper::WallpaperAdapter;

/// The adapter for a Windows session, for a
/// [`PlatformRegistry`](glint_platform::PlatformRegistry).
pub fn platform_adapter(session: &PlatformSession) -> Option<Arc<dyn PlatformAdapter>> {
    (session.os() == "windows")
        .then(|| -> Arc<dyn PlatformAdapter> { Arc::new(WindowsAdapter::new()) })
}

/// ID of the wallpaper adapter.
pub const WALLPAPER_ADAPTER: &str = "windows.wallpaper";

/// The preferences of a Windows desktop that the core can change and put back,
/// and the control of its slideshows. `record` is the file that remembers the
/// slideshows over a restart. Empty for another system's session.
pub fn native_adapters(
    session: &PlatformSession,
    record: Option<PathBuf>,
) -> (Vec<Box<dyn NativeAdapter>>, Option<SlideshowControl>) {
    #[cfg(windows)]
    if session.os() == "windows"
        && let Ok(adapter) =
            WallpaperAdapter::new(WALLPAPER_ADAPTER, WindowsWallpaper).with_slideshows(record)
    {
        let slideshows = adapter.slideshows();
        return (vec![Box::new(adapter)], slideshows);
    }
    #[cfg(not(windows))]
    let _ = (session, record);
    (Vec::new(), None)
}

/// What shows the surfaces of themes on a Windows desktop. `data` is a directory
/// for the engine's files. `None` for another system's session.
///
/// # Errors
///
/// Why it cannot show any here; without the WebView2 Runtime with how to get it.
pub fn surface_host(
    session: &PlatformSession,
    data: &Path,
) -> Option<Result<Box<dyn SurfaceBackend>, BackendError>> {
    #[cfg(windows)]
    if session.os() == "windows" {
        return Some(
            WindowsHost::start(data).map(|host| -> Box<dyn SurfaceBackend> { Box::new(host) }),
        );
    }
    #[cfg(not(windows))]
    let _ = (session, data);
    None
}

/// What the pages of themes read and change of a Windows computer. `None` for
/// another system's session.
pub fn system_backend(session: &PlatformSession) -> Option<Arc<dyn SystemBackend>> {
    #[cfg(windows)]
    if session.os() == "windows" {
        return Some(Arc::new(WindowsSystem::new()));
    }
    #[cfg(not(windows))]
    let _ = session;
    None
}

/// Gives every reserved screen edge back at once, from any thread. For a process
/// that has to end without closing its surfaces.
pub fn release_reservations() {
    #[cfg(windows)]
    host::release_all();
}

/// The version of the installed WebView2 Runtime, which shows the surfaces of
/// themes (RND-010). `None` for another system's session.
///
/// # Errors
///
/// `unavailable` when it is not installed, with how to get it.
pub fn renderer_version(session: &PlatformSession) -> Option<Result<String, BackendError>> {
    #[cfg(windows)]
    if session.os() == "windows" {
        return Some(host::runtime_version());
    }
    #[cfg(not(windows))]
    let _ = session;
    None
}

/// The Windows discovery adapter.
#[derive(Debug, Default)]
pub struct WindowsAdapter;

impl WindowsAdapter {
    /// Creates an adapter without probing the operating system.
    pub const fn new() -> Self {
        Self
    }

    /// Probes the current session. Blocks for the time the probes take, at
    /// most a few seconds each, so call it off the UI thread. On other
    /// operating systems every family is `unsupported-platform`.
    pub fn discover(&self) -> WindowsCapabilityMap {
        #[cfg(windows)]
        {
            probe::discover()
        }
        #[cfg(not(windows))]
        {
            WindowsCapabilityMap::unsupported_platform()
        }
    }
}

impl CapabilityAdapter for WindowsAdapter {
    fn name(&self) -> &str {
        "windows"
    }

    fn discover(&self) -> Result<Vec<Capability>, CapabilityError> {
        Ok(WindowsAdapter::discover(self).registered_capabilities())
    }

    #[cfg(windows)]
    fn accessibility(&self) -> Accessibility {
        probe::accessibility()
    }
}
