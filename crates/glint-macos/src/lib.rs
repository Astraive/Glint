//! macOS capability discovery, the surface host and Glint-owned native status
//! item lifecycle.
//!
//! Discovery is portable and does not call AppKit, report device state or infer
//! permissions. It advertises the surfaces while [`surface_host`] shows them in
//! this process, and nothing else as usable.

// The host calls AppKit and WebKit, whose bindings cannot check everything.
#![deny(unsafe_code)]
#![warn(missing_docs)]

mod capabilities;
mod credentials;
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod host;
#[cfg(any(target_os = "macos", test))]
mod status_bar;
mod stop;
mod system;

pub use capabilities::{MacosCapabilityFamily, MacosCapabilityMap};
pub use credentials::git_credentials;
#[cfg(target_os = "macos")]
pub use host::MacosSurfaces;
#[cfg(target_os = "macos")]
pub use status_bar::StatusItemBackend;
pub use stop::watch_session_end;
pub use system::MacosSystem;

use std::sync::Arc;

use glint_platform::{
    Capability, CapabilityAdapter, CapabilityError, PlatformAdapter, PlatformSession,
};
use glint_surfaces::{BackendError, SurfaceBackend};
use glint_system::native::SystemBackend;

/// The adapter for a macOS session, for a
/// [`PlatformRegistry`](glint_platform::PlatformRegistry).
pub fn platform_adapter(session: &PlatformSession) -> Option<Arc<dyn PlatformAdapter>> {
    (session.os() == "macos").then(|| -> Arc<dyn PlatformAdapter> { Arc::new(MacosAdapter::new()) })
}

/// Runs `core` and returns what it returns. On macOS, windows belong to the main
/// thread of a process, so there `core` gets a thread of its own and has to be
/// called through this for [`surface_host`] to work. On other systems, and
/// outside a login session, `core` simply runs.
pub fn with_application<T: Send + 'static>(core: impl FnOnce() -> T + Send + 'static) -> T {
    #[cfg(target_os = "macos")]
    {
        host::with_application(core)
    }
    #[cfg(not(target_os = "macos"))]
    {
        core()
    }
}

/// What shows the surfaces of themes on a Mac. `None` for another system's
/// session.
///
/// # Errors
///
/// Why this session cannot show any.
pub fn surface_host(
    session: &PlatformSession,
) -> Option<Result<Box<dyn SurfaceBackend>, BackendError>> {
    #[cfg(target_os = "macos")]
    if session.os() == "macos" {
        let host = MacosSurfaces::start();
        return Some(host.map(|host| -> Box<dyn SurfaceBackend> { Box::new(host) }));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = session;
    None
}

/// What the pages of themes can ask on a Mac. `None` for another system's
/// session.
pub fn system_backend(session: &PlatformSession) -> Option<Arc<dyn SystemBackend>> {
    (session.os() == "macos").then(|| -> Arc<dyn SystemBackend> { Arc::new(MacosSystem) })
}

/// A macOS discovery adapter. Its only provider is the surface host.
#[derive(Debug, Default)]
pub struct MacosAdapter;

impl MacosAdapter {
    /// Creates an adapter without probing the operating system.
    pub const fn new() -> Self {
        Self
    }

    /// Reports the availability of all seven adapter-local families.
    ///
    /// Each is unavailable until a corresponding provider is wired. Glint's own
    /// windows are available while [`surface_host`] shows them in this process.
    /// This inventory can be serialized for internal diagnostics; it is not
    /// an SDK or IPC contract and does not report native observations.
    pub fn discover(&self) -> MacosCapabilityMap {
        let map = MacosCapabilityMap::without_providers();
        #[cfg(target_os = "macos")]
        if host::is_started() {
            return map.with_host();
        }
        map
    }
}

impl CapabilityAdapter for MacosAdapter {
    fn name(&self) -> &str {
        "macos"
    }

    fn discover(&self) -> Result<Vec<Capability>, CapabilityError> {
        Ok(MacosAdapter::discover(self).registered_capabilities())
    }
}
