//! The Linux adapter: what a session is, what its services report and which of
//! its preferences Glint can change and put back.
//!
//! [`LinuxSystem`] reads audio, network, power, Bluetooth and media players;
//! [`desktop`] changes the wallpaper, GTK preferences and Plasma's appearance;
//! [`x11`] places docks and reads windows and workspaces on X11. They exist on
//! Linux only. [`host`] shows a theme's surfaces, in a build with the `gtk`
//! feature.
//!
//! Session discovery and the Sway/Niri workspace providers interpret supplied
//! observations without I/O. The read-only Hyprland client requires an
//! explicitly selected endpoint. The core selects [`SessionAdapter`], which
//! reports what the session offers and explains what it lacks.
//! `glint doctor` prints what [`wayland::registry_globals`] sees.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod adapter;
mod capabilities;
mod credentials;
#[cfg(target_os = "linux")]
mod dbus;
#[cfg(target_os = "linux")]
mod environment;
mod login_item;
mod session;
mod stop;
#[cfg(target_os = "linux")]
mod system;

pub mod compositors;
#[cfg(target_os = "linux")]
pub mod desktop;
pub mod host;
pub mod hyprland;
pub mod wayland;
#[cfg(target_os = "linux")]
pub mod x11;

pub use adapter::{
    SessionAdapter, native_adapters, platform_adapter, surface_host, system_backend,
    watch_session_end,
};
pub use capabilities::{LayerShellAdvertisement, WaylandGlobal, WaylandRegistry};
pub use credentials::git_credentials;
#[cfg(target_os = "linux")]
pub use environment::Environment;
pub use login_item::login_item;
pub use session::{
    Compositor, DesktopEnvironment, SessionDiscovery, SessionEnvironment, SessionKind,
};

pub use stop::watch_session_end;
#[cfg(target_os = "linux")]
pub use system::{Bluetooth, LinuxSystem, Media, MediaControl, Playback};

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
