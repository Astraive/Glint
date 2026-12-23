//! The adapter the core selects for a Linux session (CAP-007).

use std::sync::Arc;

use glint_platform::{
    Availability, Capability, CapabilityAdapter, CapabilityError, PlatformAdapter, PlatformSession,
    UnavailableKind, registry,
};

use crate::{
    Compositor, LayerShellAdvertisement, LinuxAdapter, SessionDiscovery, SessionEnvironment,
    SessionKind, WaylandRegistry,
};

/// What Glint can say about one Linux session: which desktop it is, and why
/// each capability that depends on the desktop cannot be used. This build has
/// no Linux provider, so none is reported usable.
#[derive(Debug)]
pub struct SessionAdapter {
    session: SessionDiscovery,
}

/// The adapter for a Linux session, for a
/// [`PlatformRegistry`](glint_platform::PlatformRegistry).
pub fn platform_adapter(session: &PlatformSession) -> Option<Arc<dyn PlatformAdapter>> {
    if session.os() != "linux" {
        return None;
    }
    let environment = SessionEnvironment {
        xdg_session_type: session.variable("XDG_SESSION_TYPE"),
        wayland_display: session.variable("WAYLAND_DISPLAY"),
        display: session.variable("DISPLAY"),
        xdg_current_desktop: session.variable("XDG_CURRENT_DESKTOP"),
        xdg_session_desktop: session.variable("XDG_SESSION_DESKTOP"),
        xdg_runtime_dir: session.variable("XDG_RUNTIME_DIR"),
        hyprland_instance_signature: session.variable("HYPRLAND_INSTANCE_SIGNATURE"),
        sway_sock: session.variable("SWAYSOCK"),
        niri_socket: session.variable("NIRI_SOCKET"),
    };
    // Reading the Wayland registry needs a connection, which comes with the
    // Linux surface host (LNX-003).
    let session = LinuxAdapter::discover_session(&environment, WaylandRegistry::NotObserved);
    Some(Arc::new(SessionAdapter::new(session)))
}

impl SessionAdapter {
    /// The adapter for an already classified session.
    pub fn new(session: SessionDiscovery) -> Self {
        Self { session }
    }

    /// Why surfaces cannot use the layer-shell protocol here.
    fn layer_shell(&self) -> (UnavailableKind, String) {
        let missing = |why: &str| {
            (
                UnavailableKind::UnsupportedSession,
                format!("{why}, so Glint can only open ordinary windows here"),
            )
        };
        match (&self.session.layer_shell, self.session.compositor) {
            (LayerShellAdvertisement::NotWayland, _) => {
                missing("Only Wayland sessions have the layer-shell protocol")
            }
            (LayerShellAdvertisement::Missing, _) => {
                missing("This compositor does not offer the layer-shell protocol")
            }
            (LayerShellAdvertisement::ProbeFailed(error), _) => (
                UnavailableKind::TemporaryUnavailable,
                format!("The compositor could not be asked ({})", error.code()),
            ),
            (LayerShellAdvertisement::Unknown, Compositor::Mutter) => {
                missing("GNOME does not offer the layer-shell protocol")
            }
            _ => no_provider(),
        }
    }

    /// Why Glint cannot follow or control the desktop's windows here.
    fn desktop(&self) -> (UnavailableKind, String) {
        match (self.session.kind, self.session.compositor) {
            (SessionKind::Wayland, Compositor::Mutter) => (
                UnavailableKind::UnsupportedSession,
                "GNOME shares windows and workspaces with its own extensions only".to_owned(),
            ),
            _ => no_provider(),
        }
    }
}

fn no_provider() -> (UnavailableKind, String) {
    (
        UnavailableKind::NotAdvertised,
        "This build has no Linux provider for this capability".to_owned(),
    )
}

impl CapabilityAdapter for SessionAdapter {
    fn name(&self) -> &str {
        match (self.session.kind, self.session.compositor) {
            (_, Compositor::Hyprland) => "linux-hyprland",
            (_, Compositor::Sway) => "linux-sway",
            (_, Compositor::Niri) => "linux-niri",
            (_, Compositor::KWin) => "linux-kde",
            (_, Compositor::Mutter) => "linux-gnome",
            (SessionKind::X11, _) => "linux-x11",
            (SessionKind::Wayland, _) => "linux-wayland",
            _ => "linux",
        }
    }

    fn discover(&self) -> Result<Vec<Capability>, CapabilityError> {
        Ok([
            ("host.layer-shell", self.layer_shell()),
            ("host.desktop-layer", self.layer_shell()),
            ("desktop.windows.list", self.desktop()),
            ("desktop.windows.focus", self.desktop()),
            ("desktop.workspaces.read", self.desktop()),
            ("desktop.workspaces.switch", self.desktop()),
        ]
        .into_iter()
        .filter_map(|(id, (kind, detail))| {
            let spec = registry::lookup(id)?;
            let availability = Availability::unavailable(kind, detail)
                .expect("every reason in this file has a text");
            Some(Capability::new(
                spec.capability_id(),
                availability,
                spec.effect,
            ))
        })
        .collect())
    }
}
