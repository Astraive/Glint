//! Unshipped Linux adapter components: session discovery and compositor IPC.
//!
//! Session discovery and the Sway/Niri workspace providers interpret supplied
//! observations without I/O. The read-only Hyprland client requires an
//! explicitly selected endpoint. The core selects [`SessionAdapter`], which only
//! explains what a session lacks; no provider is wired, so nothing is usable.
//! `glint doctor` prints what [`wayland::registry_globals`] sees.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod adapter;
mod capabilities;
mod credentials;
mod session;

pub mod compositors;
pub mod hyprland;
pub mod wayland;

pub use adapter::{SessionAdapter, platform_adapter};
pub use capabilities::{LayerShellAdvertisement, WaylandGlobal, WaylandRegistry};
pub use credentials::git_credentials;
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
