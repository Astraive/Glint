//! The adapter the core selects for a Linux session (CAP-007).

use std::sync::Arc;

use glint_installer::NativeAdapter;
use glint_platform::{
    Availability, Capability, CapabilityAdapter, CapabilityError, PlatformAdapter, PlatformSession,
    UnavailableKind, registry,
};

use crate::{
    Compositor, LayerShellAdvertisement, LinuxAdapter, SessionDiscovery, SessionEnvironment,
    SessionKind, WaylandRegistry,
};

/// What Glint can say about one Linux session: which desktop it is, what its
/// services and settings offer ([`Environment`]), and why each capability that
/// depends on a window of Glint's cannot be used yet.
#[derive(Debug)]
pub struct SessionAdapter {
    session: SessionDiscovery,
    #[cfg(target_os = "linux")]
    live: Option<live::Live>,
}

/// The adapter for a Linux session, for a
/// [`PlatformRegistry`](glint_platform::PlatformRegistry).
pub fn platform_adapter(session: &PlatformSession) -> Option<Arc<dyn PlatformAdapter>> {
    let adapter = SessionAdapter::new(discover(session)?);
    #[cfg(target_os = "linux")]
    let adapter = adapter.with_environment(crate::Environment::of(session));
    Some(Arc::new(adapter))
}

/// The preferences of this session's desktop that the core can change. Empty
/// for another system's session.
pub fn native_adapters(session: &PlatformSession) -> Vec<Box<dyn NativeAdapter>> {
    #[cfg(target_os = "linux")]
    {
        discover(session).map_or_else(Vec::new, |found| {
            crate::desktop::native_adapters(&found, &crate::Environment::of(session))
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = session;
        Vec::new()
    }
}

fn discover(session: &PlatformSession) -> Option<SessionDiscovery> {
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
    Some(LinuxAdapter::discover_session(
        &environment,
        WaylandRegistry::NotObserved,
    ))
}

impl SessionAdapter {
    /// The adapter for an already classified session. It asks no service.
    pub fn new(session: SessionDiscovery) -> Self {
        Self {
            session,
            #[cfg(target_os = "linux")]
            live: None,
        }
    }

    /// Also asks the services and settings of `environment`.
    #[cfg(target_os = "linux")]
    #[must_use]
    pub fn with_environment(mut self, environment: crate::Environment) -> Self {
        self.live = Some(live::Live::new(self.session.clone(), environment));
        self
    }

    fn live(&self) -> Vec<(&'static str, Availability)> {
        #[cfg(target_os = "linux")]
        if let Some(live) = &self.live {
            return live.availability();
        }
        Vec::new()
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
        .map(|(id, (kind, detail))| {
            let availability = Availability::unavailable(kind, detail)
                .expect("every reason in this file has a text");
            (id, availability)
        })
        .chain(self.live())
        .filter_map(|(id, availability)| {
            let spec = registry::lookup(id)?;
            Some(Capability::new(
                spec.capability_id(),
                availability,
                spec.effect,
            ))
        })
        .collect())
    }
}

#[cfg(target_os = "linux")]
mod live {
    //! Asks the services beside the caller: one that hangs must not hang the
    //! core, which asks again every few seconds.

    use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
    use std::sync::{Mutex, PoisonError};
    use std::thread;
    use std::time::Duration;

    use glint_platform::{Availability, UnavailableKind};

    use crate::system::LinuxSystem;
    use crate::{Environment, SessionDiscovery, desktop};

    /// Longer than all of them take together on a working system.
    const PATIENCE: Duration = Duration::from_secs(5);

    type Answers = Vec<(&'static str, Availability)>;

    const ASKED: [&str; 10] = [
        "system.audio.read",
        "system.audio.write",
        "system.network.read",
        "system.battery.read",
        "system.power.source.read",
        "system.bluetooth.read",
        "system.media.read",
        "system.media.control",
        "native.wallpaper.set",
        "native.system-theme.apply",
    ];

    #[derive(Debug)]
    pub(super) struct Live {
        session: SessionDiscovery,
        environment: Environment,
        /// The question that is still open, if one hangs.
        open: Mutex<Option<Receiver<Answers>>>,
    }

    impl Live {
        pub(super) fn new(session: SessionDiscovery, environment: Environment) -> Self {
            Self {
                session,
                environment,
                open: Mutex::new(None),
            }
        }

        pub(super) fn availability(&self) -> Answers {
            let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
            let answers = open.take().unwrap_or_else(|| self.ask());
            match answers.recv_timeout(PATIENCE) {
                Ok(answers) => answers,
                Err(error) => {
                    // Its answer is old when it comes, and then the next
                    // refresh asks again.
                    if error == RecvTimeoutError::Timeout {
                        *open = Some(answers);
                    }
                    let late = Availability::unavailable(
                        UnavailableKind::TemporaryUnavailable,
                        "a service of this system did not answer in time",
                    )
                    .expect("the reason has a text");
                    ASKED.iter().map(|id| (*id, late.clone())).collect()
                }
            }
        }

        fn ask(&self) -> Receiver<Answers> {
            let (sender, answers) = mpsc::channel();
            let (session, environment) = (self.session.clone(), self.environment.clone());
            let ask = move || {
                let mut answers = LinuxSystem::new(&environment).availability();
                answers.extend(desktop::availability(&session, &environment));
                let _ = sender.send(answers);
            };
            // Without a thread the sender is gone, which reads as no answer.
            let _ = thread::Builder::new()
                .name("glint-discover".to_owned())
                .spawn(ask);
            answers
        }
    }
}
