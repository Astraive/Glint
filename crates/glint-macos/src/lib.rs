//! Discovery-only macOS adapter. There are no native providers or calls in
//! this crate yet. The adapter reports missing implementations, not measured
//! macOS support, device state, or OS permissions.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod capabilities;

pub use capabilities::{MacosCapabilityFamily, MacosCapabilityMap};

use glint_platform::{Capability, CapabilityAdapter, CapabilityError};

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
    /// Each is unavailable until a corresponding provider is implemented.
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
}
