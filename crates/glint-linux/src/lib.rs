//! Linux host session discovery over caller-supplied observations (LNX-001).
//!
//! This unshipped adapter slice neither reads the process environment nor
//! connects to the display server, advertises usable host capabilities, or
//! changes the desktop. It is testable on any workspace CI runner.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod capabilities;
mod session;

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
