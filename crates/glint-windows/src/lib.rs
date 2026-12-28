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
//! `WindowsWallpaper` for the wallpaper ([`native_adapters`]). It passes on why
//! the host lacks one (for example no battery) and otherwise says that the
//! provider is missing.

#![warn(missing_docs)]

mod capabilities;
mod credentials;
mod display;
mod login_item;
#[cfg(windows)]
mod probe;
mod shortcut;
#[cfg(windows)]
mod system;
#[cfg(windows)]
mod wallpaper;

pub use capabilities::{WindowsCapabilityFamily, WindowsCapabilityMap};
pub use credentials::git_credentials;
pub use display::display_identity;
pub use login_item::login_item;
pub use shortcut::{GlobalShortcut, KeyCombination, PANIC_SHORTCUT, RECOVERY_SHORTCUT};

#[cfg(windows)]
pub use system::{NetworkLabel, NetworkState, WindowsSystem};
#[cfg(windows)]
pub use wallpaper::WindowsWallpaper;

use std::path::PathBuf;
use std::sync::Arc;

use glint_installer::NativeAdapter;
#[cfg(windows)]
use glint_platform::Accessibility;
use glint_platform::{
    Capability, CapabilityAdapter, CapabilityError, PlatformAdapter, PlatformSession,
};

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
