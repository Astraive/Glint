//! What a Linux session reports about itself (LNX-004): the volume through
//! PulseAudio's `pactl`, which PipeWire serves as well, and NetworkManager,
//! UPower, BlueZ and MPRIS players over D-Bus.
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

use glint_events::{SystemEvent, Topic, Volume};
use glint_platform::{Availability, CapabilityError, CapabilityErrorCode, UnavailableKind};
use glint_system::native::{AudioBackend, Changed, SystemBackend, Watch};

pub use bluetooth::Bluetooth;
pub use media::{Media, MediaControl, Playback};

use glint_system::tool::Tool;

use crate::dbus::{Connection, DbusError};
use crate::environment::Environment;

/// The providers of one session.
#[derive(Debug, Clone)]
pub struct LinuxSystem {
    system_bus: String,
    session_bus: Option<String>,
    pactl: Tool,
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
            pactl: environment.tool("pactl"),
        }
    }

    fn system(&self) -> Result<Connection, CapabilityError> {
        Connection::open(&self.system_bus).map_err(|error| bus_error("the system bus", &error))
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
        Connection::open(self.session_address()?)
            .map_err(|error| bus_error("the session bus", &error))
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

    /// One availability for each capability the providers serve, asked now.
    pub fn availability(&self) -> Vec<(&'static str, Availability)> {
        let audio = audio::output(&self.pactl);
        let writable = |result: &Result<(), CapabilityError>| match result {
            Ok(()) => Availability::Supported,
            Err(error) => unavailable(error),
        };
        let readable = |result: Result<(), CapabilityError>| match result {
            Ok(()) => Availability::ReadOnly,
            Err(error) => unavailable(&error),
        };
        let media = self.media().map(drop);
        // One connection for all of them, and one reason when there is none.
        let (network, battery, mains, bluetooth) = match self.system() {
            Ok(mut bus) => (
                network::online(&mut bus).map(drop),
                power::battery(&mut bus).map(drop),
                power::on_mains(&mut bus).map(drop),
                bluetooth::read(&mut bus).map(drop),
            ),
            Err(error) => (
                Err(error.clone()),
                Err(error.clone()),
                Err(error.clone()),
                Err(error),
            ),
        };
        vec![
            ("system.audio.read", readable(audio.clone())),
            ("system.audio.write", writable(&audio)),
            ("system.network.read", readable(network)),
            ("system.battery.read", readable(battery)),
            ("system.power.source.read", readable(mains)),
            ("system.bluetooth.read", readable(bluetooth)),
            ("system.media.read", readable(media.clone())),
            ("system.media.control", writable(&media)),
        ]
    }
}

impl AudioBackend for LinuxSystem {
    fn volume(&self) -> Result<Volume, CapabilityError> {
        audio::volume(&self.pactl)
    }

    fn set_volume(
        &self,
        percent: Option<u8>,
        muted: Option<bool>,
    ) -> Result<Volume, CapabilityError> {
        audio::set_volume(&self.pactl, percent, muted)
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
            Topic::Clock | Topic::Workspaces => Err(no_provider(topic)),
        }
    }

    fn watch(&self, topic: Topic, changed: Changed) -> Result<Watch, CapabilityError> {
        match topic {
            Topic::Audio => audio::watch(&self.pactl, changed),
            Topic::Battery => watch::service(&self.system_bus, power::SERVICE, changed),
            Topic::Network => watch::service(&self.system_bus, network::SERVICE, changed),
            Topic::Clock | Topic::Workspaces => Err(no_provider(topic)),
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
