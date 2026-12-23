//! Windows capability discovery (WIN-001).
//!
//! [`WindowsAdapter::discover`] asks this Windows session what it offers,
//! through documented user-level calls: it needs no elevation, changes no
//! setting, and no family is assumed from the Windows version. A probe that
//! does not answer in time is reported as such.
//!
//! What the host offers is not yet what Glint can use. No provider is wired in
//! this build, so the [`CapabilityAdapter`] view never reports a registered
//! capability as usable: it passes on why the host lacks one (for example no
//! battery) and otherwise says that the provider is missing. The WIN tickets
//! that add providers change that per family.

#![warn(missing_docs)]

mod capabilities;
mod credentials;
#[cfg(windows)]
mod probe;
mod shortcut;

pub use capabilities::{WindowsCapabilityFamily, WindowsCapabilityMap};
pub use credentials::git_credentials;
pub use shortcut::{PANIC_SHORTCUT, PanicShortcut};

use std::sync::Arc;

use glint_platform::{
    Capability, CapabilityAdapter, CapabilityError, PlatformAdapter, PlatformSession,
};

/// The adapter for a Windows session, for a
/// [`PlatformRegistry`](glint_platform::PlatformRegistry).
pub fn platform_adapter(session: &PlatformSession) -> Option<Arc<dyn PlatformAdapter>> {
    (session.os() == "windows")
        .then(|| -> Arc<dyn PlatformAdapter> { Arc::new(WindowsAdapter::new()) })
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
}
