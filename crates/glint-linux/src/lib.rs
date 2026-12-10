//! Unshipped Linux adapter components: session discovery and read-only Hyprland IPC.
//!
//! Session discovery does no I/O. The Hyprland client requires an explicitly
//! selected endpoint and is not wired to an application or capability grant.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod capabilities;
mod session;

pub mod compositors;
pub mod hyprland;

pub use capabilities::{LayerShellAdvertisement, WaylandGlobal, WaylandRegistry};
pub use session::{
    Compositor, DesktopEnvironment, SessionDiscovery, SessionEnvironment, SessionKind,
};

/// Linux host adapter's fixture-driven discovery boundary.
pub struct LinuxAdapter;

impl LinuxAdapter {
    /// Interpret supplied environment and registry observations without I/O.
    ///
    /// Observations must be from the same session. The resulting metadata is
    /// not a Glint capability report and does not authorize a connection.
    pub fn discover_session(
        environment: &SessionEnvironment<'_>,
        registry: WaylandRegistry<'_>,
    ) -> SessionDiscovery {
        session::discover(environment, registry)
    }
}
