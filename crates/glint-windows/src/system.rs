//! What Windows reports about this computer: the default output's volume (Core
//! Audio), power (`GetSystemPowerStatus`) and connectivity (the network
//! connectivity hint). Watches are woken by Windows; nothing polls.

mod audio;
mod network;
mod power;

use std::ffi::c_void;

use glint_events::{SystemEvent, Topic, Volume};
use glint_platform::{CapabilityError, CapabilityErrorCode};
use glint_system::native::{AudioBackend, Bell, Changed, SystemBackend, Watch};
use windows::Win32::Foundation::{E_ACCESSDENIED, REGDB_E_CLASSNOTREG};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::Error;

pub use network::{NetworkLabel, NetworkState};

/// The providers of this Windows session.
#[derive(Debug, Clone, Copy, Default)]
pub struct WindowsSystem;

impl WindowsSystem {
    /// The providers. Nothing is asked yet.
    pub const fn new() -> Self {
        Self
    }

    /// Whether the computer runs on mains power.
    ///
    /// # Errors
    ///
    /// `temporary-unavailable` when Windows does not know.
    pub fn on_mains(&self) -> Result<bool, CapabilityError> {
        power::on_mains()
    }

    /// Connectivity, and the network's name only with
    /// [`NetworkLabel::Granted`].
    ///
    /// # Errors
    ///
    /// `temporary-unavailable` when Windows does not know.
    pub fn network(&self, label: NetworkLabel) -> Result<NetworkState, CapabilityError> {
        network::state(label)
    }
}

impl AudioBackend for WindowsSystem {
    fn volume(&self) -> Result<Volume, CapabilityError> {
        audio::volume()
    }

    fn set_volume(
        &self,
        percent: Option<u8>,
        muted: Option<bool>,
    ) -> Result<Volume, CapabilityError> {
        audio::set_volume(percent, muted)
    }
}

impl SystemBackend for WindowsSystem {
    fn read(&self, topic: Topic) -> Result<SystemEvent, CapabilityError> {
        match topic {
            Topic::Audio => audio::volume().map(SystemEvent::Volume),
            Topic::Battery => power::battery().map(SystemEvent::Battery),
            Topic::Network => {
                network::state(NetworkLabel::Withheld).map(|state| SystemEvent::Network {
                    online: state.online,
                })
            }
            Topic::Clock | Topic::Workspaces | Topic::Brightness => Err(no_provider(topic)),
        }
    }

    fn watch(&self, topic: Topic, changed: Changed) -> Result<Watch, CapabilityError> {
        match topic {
            Topic::Audio => audio::watch(changed),
            Topic::Battery => power::watch(changed),
            Topic::Network => network::watch(changed),
            Topic::Clock | Topic::Workspaces | Topic::Brightness => Err(no_provider(topic)),
        }
    }
}

fn no_provider(topic: Topic) -> CapabilityError {
    failure(
        CapabilityErrorCode::UnknownCapability,
        format!("this build has no Windows provider for {topic:?}"),
    )
}

pub(crate) fn failure(code: CapabilityErrorCode, message: impl Into<String>) -> CapabilityError {
    CapabilityError::new(code, None, message)
}

/// What a failed call means. `what` completes "Windows offers no ...".
pub(crate) fn refused(what: &str, error: &Error) -> CapabilityError {
    match error.code() {
        E_ACCESSDENIED => failure(
            CapabilityErrorCode::PermissionRequired,
            format!("Windows did not allow Glint to use the {what}"),
        ),
        REGDB_E_CLASSNOTREG => failure(
            CapabilityErrorCode::UnsupportedPlatform,
            format!("this Windows has no {what}"),
        ),
        code => failure(
            CapabilityErrorCode::TemporaryUnavailable,
            format!("Windows offers no {what} right now (0x{:08X})", code.0),
        ),
    }
}

/// Runs `call` with COM on this thread. A thread that already has another kind
/// of apartment keeps it; the interfaces used here work in both.
pub(crate) fn with_com<T>(call: impl FnOnce() -> T) -> T {
    struct Com(bool);
    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: balances the successful CoInitializeEx below, on the
                // same thread and after everything `call` had was dropped.
                unsafe { CoUninitialize() };
            }
        }
    }
    // SAFETY: balanced by the guard.
    let _com = Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok());
    call()
}

/// The bell's number where Windows wants a pointer that it hands back.
fn context(bell: &Bell) -> *mut c_void {
    std::ptr::without_provenance_mut(bell.number())
}

/// The other way round.
fn ring(context: *const c_void) {
    Bell::ring(context.addr());
}
