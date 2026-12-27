//! What a Linux session reports about itself (LNX-004): the volume through
//! PulseAudio's `pactl`, which PipeWire serves as well, NetworkManager, UPower,
//! BlueZ and MPRIS players over D-Bus, and the workspaces of an X11 desktop
//! (LNX-010).
//!
//! No service is assumed from the distribution. Each read asks for the
//! service; one that is not there is unavailable. A watch follows the service
//! by name, so it goes on when the service restarts.

mod audio;
mod bluetooth;
mod media;
mod network;
mod power;
mod watch;

use std::thread;
use std::time::{Duration, Instant};

use glint_events::{SystemEvent, Topic, Volume, Workspaces};
use glint_platform::{Availability, CapabilityError, CapabilityErrorCode, UnavailableKind};
use glint_system::native::{AudioBackend, Changed, SystemBackend, Watch};

pub use bluetooth::Bluetooth;
pub use media::{Media, MediaControl, Playback};

use crate::dbus::{Connection, DbusError};
use crate::environment::Environment;
use crate::x11;

/// The providers of one session.
#[derive(Debug, Clone)]
pub struct LinuxSystem {
    system_bus: String,
    session_bus: Option<String>,
    x11_display: Option<String>,
    audio: audio::Server,
    starts_services: bool,
}

impl LinuxSystem {
    /// The providers of the session that `environment` describes.
    pub fn new(environment: &Environment) -> Self {
        Self {
            system_bus: environment
                .system_bus
                .clone()
                .unwrap_or_else(|| "unix:path=/run/dbus/system_bus_socket".to_owned()),
            session_bus: environment.session_bus.clone(),
            x11_display: environment.x11_display.clone(),
            audio: audio::Server::new(environment),
            starts_services: true,
        }
    }

    fn system(&self) -> Result<Connection, CapabilityError> {
        let bus = Connection::open(&self.system_bus)
            .map_err(|error| bus_error("the system bus", &error))?;
        Ok(if self.starts_services {
            bus
        } else {
            bus.only_running()
        })
    }

    fn session_address(&self) -> Result<&str, CapabilityError> {
        self.session_bus.as_deref().ok_or_else(|| {
            failure(
                CapabilityErrorCode::TemporaryUnavailable,
                "this session has no message bus",
            )
        })
    }

    fn session(&self) -> Result<Connection, CapabilityError> {
        // Players are found by the names on the bus, so they all run.
        Connection::open(self.session_address()?)
            .map(Connection::only_running)
            .map_err(|error| bus_error("the session bus", &error))
    }

    fn desktop(&self) -> Result<x11::Desktop, CapabilityError> {
        let display = self
            .x11_display
            .as_deref()
            .ok_or_else(|| no_provider(Topic::Workspaces))?;
        x11::Desktop::connect(display)
    }

    /// Whether the computer runs on mains power.
    ///
    /// # Errors
    ///
    /// `temporary-unavailable` without UPower.
    pub fn on_mains(&self) -> Result<bool, CapabilityError> {
        power::on_mains(&mut self.system()?)
    }

    /// The Bluetooth radio and the devices connected to it.
    ///
    /// # Errors
    ///
    /// `temporary-unavailable` without BlueZ, `hardware-unavailable` without a
    /// radio.
    pub fn bluetooth(&self) -> Result<Bluetooth, CapabilityError> {
        bluetooth::read(&mut self.system()?)
    }

    /// Calls `changed` when [`bluetooth`](Self::bluetooth) may have changed.
    ///
    /// # Errors
    ///
    /// Without a system bus.
    pub fn watch_bluetooth(&self, changed: Changed) -> Result<Watch, CapabilityError> {
        watch::service(&self.system_bus, bluetooth::SERVICE, changed)
    }

    /// What the media player of this session plays.
    ///
    /// # Errors
    ///
    /// `temporary-unavailable` when no player runs.
    pub fn media(&self) -> Result<Media, CapabilityError> {
        media::read(&mut self.session()?)
    }

    /// Asks that player to do something.
    ///
    /// # Errors
    ///
    /// As [`media`](Self::media), or when the player refuses.
    pub fn control_media(&self, control: MediaControl) -> Result<(), CapabilityError> {
        media::control(&mut self.session()?, control)
    }

    /// Calls `changed` when [`media`](Self::media) may have changed.
    ///
    /// # Errors
    ///
    /// Without a session bus.
    pub fn watch_media(&self, changed: Changed) -> Result<Watch, CapabilityError> {
        watch::rules(self.session_address()?, media::rules(), changed)
    }

    /// The same providers, which leave a service alone that does not run. A
    /// question that is asked again and again must not start one that the user
    /// stopped.
    #[must_use]
    pub(crate) fn only_running(mut self) -> Self {
        self.starts_services = false;
        self
    }

    /// One availability for each capability the providers serve, asked now, one
    /// service after another.
    pub fn availability(&self) -> Vec<(&'static str, Availability)> {
        QUESTIONS
            .iter()
            .flat_map(|&(_, about, ask)| about.iter().copied().zip(ask(self)))
            .collect()
    }
}

/// Whom a question goes to, the capabilities it is about, and how to ask: one
/// state for each of them.
type Question = (
    &'static str,
    &'static [&'static str],
    fn(&LinuxSystem) -> Vec<Availability>,
);

/// Each of them asks one service only.
pub(crate) const QUESTIONS: [Question; 6] = [
    (
        "the window manager",
        &[
            "desktop.windows.list",
            "desktop.workspaces.read",
            "desktop.workspaces.switch",
        ],
        |system| match system.desktop() {
            // What a window manager says it does and what it does differ.
            Ok(desktop) => vec![
                experimental(&desktop.windows().map(drop)),
                experimental(&desktop.workspaces().map(drop)),
                experimental(&desktop.workspaces().map(drop)),
            ],
            Err(error) => vec![unavailable(&error); 3],
        },
    ),
    (
        "the audio server",
        &["system.audio.read", "system.audio.write"],
        |system| both(&audio::output(&system.audio)),
    ),
    (
        "the media player",
        &["system.media.read", "system.media.control"],
        |system| both(&system.media().map(drop)),
    ),
    ("NetworkManager", &["system.network.read"], |system| {
        let online = system
            .system()
            .and_then(|mut bus| network::online(&mut bus));
        vec![readable(&online.map(drop))]
    }),
    (
        "UPower",
        &["system.battery.read", "system.power.source.read"],
        |system| match system.system() {
            Ok(mut bus) => vec![
                readable(&power::battery(&mut bus).map(drop)),
                readable(&power::on_mains(&mut bus).map(drop)),
            ],
            Err(error) => vec![unavailable(&error); 2],
        },
    ),
    ("BlueZ", &["system.bluetooth.read"], |system| {
        vec![readable(&system.bluetooth().map(drop))]
    }),
];

fn readable(result: &Result<(), CapabilityError>) -> Availability {
    match result {
        Ok(()) => Availability::ReadOnly,
        Err(error) => unavailable(error),
    }
}

fn experimental(result: &Result<(), CapabilityError>) -> Availability {
    match result {
        Ok(()) => Availability::Experimental,
        Err(error) => unavailable(error),
    }
}

/// Reading and changing the same thing.
fn both(result: &Result<(), CapabilityError>) -> Vec<Availability> {
    let writable = match result {
        Ok(()) => Availability::Supported,
        Err(error) => unavailable(error),
    };
    vec![readable(result), writable]
}

impl AudioBackend for LinuxSystem {
    fn volume(&self) -> Result<Volume, CapabilityError> {
        audio::volume(&self.audio)
    }

    fn set_volume(
        &self,
        percent: Option<u8>,
        muted: Option<bool>,
    ) -> Result<Volume, CapabilityError> {
        audio::set_volume(&self.audio, percent, muted)
    }
}

impl SystemBackend for LinuxSystem {
    fn read(&self, topic: Topic) -> Result<SystemEvent, CapabilityError> {
        match topic {
            Topic::Audio => self.volume().map(SystemEvent::Volume),
            Topic::Battery => power::battery(&mut self.system()?).map(SystemEvent::Battery),
            Topic::Network => {
                network::online(&mut self.system()?).map(|online| SystemEvent::Network { online })
            }
            Topic::Workspaces => self.desktop()?.workspaces().map(SystemEvent::Workspaces),
            Topic::Clock | Topic::Brightness => Err(no_provider(topic)),
        }
    }

    fn watch(&self, topic: Topic, changed: Changed) -> Result<Watch, CapabilityError> {
        match topic {
            Topic::Audio => audio::watch(&self.audio, changed),
            Topic::Battery => watch::service(&self.system_bus, power::SERVICE, changed),
            Topic::Network => watch::service(&self.system_bus, network::SERVICE, changed),
            Topic::Workspaces => self.desktop()?.watch(changed),
            Topic::Clock | Topic::Brightness => Err(no_provider(topic)),
        }
    }

    /// On X11 only: `unknown-capability` elsewhere.
    fn switch_workspace(&self, index: u32) -> Result<Workspaces, CapabilityError> {
        let desktop = self.desktop()?;
        desktop.switch_workspace(index)?;
        // The window manager answers by changing the property.
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            let now = desktop.workspaces()?;
            if now.active() == index || Instant::now() >= deadline {
                return Ok(now);
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// On X11 only: `unknown-capability` elsewhere.
    fn switch_workspace(&self, index: u32) -> Result<Workspaces, CapabilityError> {
        let desktop = self.desktop()?;
        desktop.switch_workspace(index)?;
        // The window manager answers by changing the property.
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            let now = desktop.workspaces()?;
            if now.active() == index || Instant::now() >= deadline {
                return Ok(now);
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

fn no_provider(topic: Topic) -> CapabilityError {
    failure(
        CapabilityErrorCode::UnknownCapability,
        format!("this build has no Linux provider for {topic:?}"),
    )
}

fn failure(code: CapabilityErrorCode, message: impl Into<String>) -> CapabilityError {
    CapabilityError::new(code, None, message)
}

/// What a failed call to `whom` means.
pub(crate) fn bus_error(whom: &str, error: &DbusError) -> CapabilityError {
    const NAMES: &str = "org.freedesktop.DBus.Error.";
    let (code, message) = match error {
        DbusError::NoBus(_) => (
            CapabilityErrorCode::TemporaryUnavailable,
            format!("{whom} does not answer ({error})"),
        ),
        DbusError::Timeout => (
            CapabilityErrorCode::Timeout,
            format!("{whom} did not answer in time"),
        ),
        DbusError::Refused(name) => match name.strip_prefix(NAMES).unwrap_or(name) {
            "ServiceUnknown" | "NameHasNoOwner" | "Spawn.ServiceNotFound" => (
                CapabilityErrorCode::TemporaryUnavailable,
                format!("{whom} is not running"),
            ),
            "AccessDenied" | "InteractiveAuthorizationRequired" => (
                CapabilityErrorCode::PermissionRequired,
                format!("{whom} did not allow it"),
            ),
            "NoReply" | "Timeout" => (
                CapabilityErrorCode::Timeout,
                format!("{whom} did not answer in time"),
            ),
            _ => (
                CapabilityErrorCode::AdapterFailure,
                format!("{whom}: {error}"),
            ),
        },
        DbusError::Broken(_) => (
            CapabilityErrorCode::AdapterFailure,
            format!("{whom}: {error}"),
        ),
    };
    failure(code, message)
}

/// A provider's error as the state of its capability.
pub(crate) fn unavailable(error: &CapabilityError) -> Availability {
    let kind = match error.code() {
        CapabilityErrorCode::PermissionRequired | CapabilityErrorCode::PermissionDenied => {
            return Availability::PermissionRequired;
        }
        CapabilityErrorCode::HardwareUnavailable => UnavailableKind::HardwareUnavailable,
        CapabilityErrorCode::UnsupportedSession => UnavailableKind::UnsupportedSession,
        CapabilityErrorCode::UnsupportedPlatform => UnavailableKind::UnsupportedPlatform,
        _ => UnavailableKind::TemporaryUnavailable,
    };
    Availability::unavailable(kind, error.message()).expect("every error here has a text")
}
