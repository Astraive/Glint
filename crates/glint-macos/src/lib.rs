//! macOS capability discovery and Glint-owned native status item lifecycle.
//! Discovery is portable and does not call AppKit, report device state,
//! infer permissions, or advertise any native capability as usable.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod capabilities;
mod credentials;
#[cfg(any(target_os = "macos", test))]
mod status_bar;

pub use capabilities::{MacosCapabilityFamily, MacosCapabilityMap};
pub use credentials::git_credentials;
#[cfg(target_os = "macos")]
pub use status_bar::StatusItemBackend;

use std::sync::Arc;

#[cfg(target_os = "macos")]
use glint_platform::Accessibility;
use glint_platform::{
    Capability, CapabilityAdapter, CapabilityError, PlatformAdapter, PlatformSession,
};

/// The adapter for a macOS session, for a
/// [`PlatformRegistry`](glint_platform::PlatformRegistry).
pub fn platform_adapter(session: &PlatformSession) -> Option<Arc<dyn PlatformAdapter>> {
    (session.os() == "macos").then(|| -> Arc<dyn PlatformAdapter> { Arc::new(MacosAdapter::new()) })
}

/// A macOS discovery adapter with no native providers wired.
#[derive(Debug, Default)]
pub struct MacosAdapter;

impl MacosAdapter {
    /// Creates an adapter without probing the operating system.
    pub const fn new() -> Self {
        Self
    }

    /// Reports the availability of all seven adapter-local families.
    ///
    /// Each is unavailable until a corresponding provider is wired.
    /// This inventory can be serialized for internal diagnostics; it is not
    /// an SDK or IPC contract and does not report native observations.
    pub fn discover(&self) -> MacosCapabilityMap {
        MacosCapabilityMap::without_providers()
    }
}

impl CapabilityAdapter for MacosAdapter {
    fn name(&self) -> &str {
        "macos"
    }

    fn discover(&self) -> Result<Vec<Capability>, CapabilityError> {
        Ok(MacosAdapter::discover(self).registered_capabilities())
    }

    /// Under Accessibility, Display. macOS has no setting for the size of text that
    /// a program could read.
    #[cfg(target_os = "macos")]
    fn accessibility(&self) -> Accessibility {
        let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
        Accessibility {
            reduced_motion: workspace.accessibilityDisplayShouldReduceMotion(),
            more_contrast: workspace.accessibilityDisplayShouldIncreaseContrast(),
            ..Accessibility::default()
        }
    }
}
