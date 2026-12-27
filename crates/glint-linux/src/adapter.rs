//! The adapter the core selects for a Linux session (CAP-007).

use std::sync::Arc;

use glint_installer::NativeAdapter;
use glint_platform::{
    Accessibility, Availability, Capability, CapabilityAdapter, CapabilityError, PlatformAdapter,
    PlatformSession, UnavailableKind, registry,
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
        self.live = Some(live::Live::new(&self.session, &environment));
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

    fn accessibility(&self) -> Accessibility {
        #[cfg(target_os = "linux")]
        if let Some(live) = &self.live {
            return live.accessibility();
        }
        Accessibility::default()
    }
}

#[cfg(target_os = "linux")]
mod live {
    //! Asks the services beside the caller, which is the core's only thread and
    //! asks again every few seconds. Each service has a question of its own, so
    //! one that hangs neither hangs the core nor takes the others with it.

    use std::fmt;
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
    use std::sync::{Arc, Mutex, PoisonError};
    use std::thread;
    use std::time::{Duration, Instant};

    use glint_platform::{Accessibility, Availability, UnavailableKind};

    use crate::system::{LinuxSystem, QUESTIONS};
    use crate::{Environment, SessionDiscovery, desktop};

    /// How long the caller waits, for all of them together. A working service
    /// answers in milliseconds; the limits of a single call are longer.
    const PATIENCE: Duration = Duration::from_secs(2);

    type Desktop = fn(&SessionDiscovery, &Environment) -> Availability;

    pub(super) struct Live {
        questions: Mutex<Vec<Question>>,
        settings: Mutex<Settings>,
    }

    /// The accessibility settings as they were last read. A tool that hangs is
    /// waited for once; until it answers, they are taken to be as before.
    struct Settings {
        environment: Environment,
        last: Accessibility,
        open: Option<Receiver<Accessibility>>,
    }

    impl Settings {
        fn read(&mut self) -> Accessibility {
            let patience = if self.open.is_some() {
                Duration::ZERO
            } else {
                PATIENCE
            };
            let open = self.open.take().unwrap_or_else(|| {
                let (sender, answer) = mpsc::channel();
                let environment = self.environment.clone();
                let ask = move || {
                    let _ = sender.send(desktop::accessibility(&environment));
                };
                let _ = thread::Builder::new()
                    .name("glint-settings".to_owned())
                    .spawn(ask);
                answer
            });
            match open.recv_timeout(patience) {
                Ok(settings) => self.last = settings,
                Err(RecvTimeoutError::Timeout) => self.open = Some(open),
                Err(RecvTimeoutError::Disconnected) => {}
            }
            self.last
        }
    }

    impl fmt::Debug for Live {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("Live(..)")
        }
    }

    impl Live {
        pub(super) fn new(session: &SessionDiscovery, environment: &Environment) -> Self {
            let first = LinuxSystem::new(environment);
            let later = first.clone().only_running();
            let mut questions: Vec<Question> = QUESTIONS
                .iter()
                .map(|&(whom, about, ask)| {
                    let (first, later) = (first.clone(), later.clone());
                    Question::new(whom, about, move |again| {
                        ask(if again { &later } else { &first })
                    })
                })
                .collect();
            let desktop: [(&'static [&'static str], Desktop); 2] = [
                (&["native.wallpaper.set"], desktop::wallpaper_state),
                (&["native.system-theme.apply"], desktop::theme_state),
            ];
            for (about, ask) in desktop {
                let (session, environment) = (session.clone(), environment.clone());
                questions.push(Question::new("the desktop", about, move |_| {
                    vec![ask(&session, &environment)]
                }));
            }
            Self {
                questions: Mutex::new(questions),
                settings: Mutex::new(Settings {
                    environment: environment.clone(),
                    last: Accessibility::default(),
                    open: None,
                }),
            }
        }

        pub(super) fn accessibility(&self) -> Accessibility {
            let mut settings = self.settings.lock().unwrap_or_else(PoisonError::into_inner);
            settings.read()
        }

        pub(super) fn availability(&self) -> Vec<(&'static str, Availability)> {
            let mut questions = self
                .questions
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let deadline = Instant::now() + PATIENCE;
            // All of them before the wait for the first.
            questions.iter_mut().for_each(Question::put);
            questions
                .iter_mut()
                .flat_map(|question| {
                    question
                        .about
                        .iter()
                        .copied()
                        .zip(question.answer(deadline))
                })
                .collect()
        }
    }

    type Ask = Arc<dyn Fn(bool) -> Vec<Availability> + Send + Sync>;

    struct Question {
        whom: &'static str,
        about: &'static [&'static str],
        /// Told whether it was asked before.
        ask: Ask,
        asked: bool,
        open: Option<Receiver<Answer>>,
        /// Set while the service is too slow to wait for: the newest answer
        /// there is. It is then asked in the background, and an answer counts
        /// from the refresh after it came.
        behind: Option<Vec<Availability>>,
    }

    struct Answer {
        states: Vec<Availability>,
        in_time: bool,
    }

    impl Question {
        fn new(
            whom: &'static str,
            about: &'static [&'static str],
            ask: impl Fn(bool) -> Vec<Availability> + Send + Sync + 'static,
        ) -> Self {
            Self {
                whom,
                about,
                ask: Arc::new(ask),
                asked: false,
                open: None,
                behind: None,
            }
        }

        /// Asks, unless an earlier question is still open.
        fn put(&mut self) {
            if let Some(open) = &self.open {
                match open.try_recv() {
                    Err(TryRecvError::Empty) => return,
                    Ok(answer) if !answer.in_time => self.behind = Some(answer.states),
                    // Worth waiting for again.
                    _ => self.behind = None,
                }
            }
            let (sender, answers) = mpsc::channel();
            let (ask, asked) = (self.ask.clone(), self.asked);
            let ask = move || {
                let start = Instant::now();
                let states = ask(asked);
                let in_time = start.elapsed() < PATIENCE;
                let _ = sender.send(Answer { states, in_time });
            };
            // Without a thread the sender is gone, which reads as no answer.
            let _ = thread::Builder::new()
                .name("glint-discover".to_owned())
                .spawn(ask);
            self.asked = true;
            self.open = Some(answers);
        }

        fn answer(&mut self, deadline: Instant) -> Vec<Availability> {
            if let Some(known) = &self.behind {
                return known.clone();
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let error = match self.open.as_ref().map(|open| open.recv_timeout(left)) {
                Some(Ok(answer)) => {
                    self.open = None;
                    return answer.states;
                }
                Some(Err(error)) => error,
                None => RecvTimeoutError::Disconnected,
            };
            let late = Availability::unavailable(
                UnavailableKind::TemporaryUnavailable,
                format!("{} did not answer in time", self.whom),
            )
            .expect("the reason has a text");
            let late = vec![late; self.about.len()];
            if error == RecvTimeoutError::Timeout {
                self.behind = Some(late.clone());
            } else {
                self.open = None;
            }
            late
        }
    }
}
