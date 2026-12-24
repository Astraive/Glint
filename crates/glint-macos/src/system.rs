//! What Glint reads from macOS for the pages of themes: nothing yet.

use glint_events::{SystemEvent, Topic, Volume};
use glint_platform::{CapabilityError, CapabilityErrorCode};
use glint_system::native::{AudioBackend, Changed, SystemBackend, Watch};

/// The providers of a macOS session. There are none, and every question gets
/// `unknown-capability`, so that pages know what to leave out.
#[derive(Debug, Clone, Copy, Default)]
pub struct MacosSystem;

fn missing<T>() -> Result<T, CapabilityError> {
    Err(CapabilityError::new(
        CapabilityErrorCode::UnknownCapability,
        None,
        "this build has no macOS provider for this",
    ))
}

impl AudioBackend for MacosSystem {
    fn volume(&self) -> Result<Volume, CapabilityError> {
        missing()
    }

    fn set_volume(
        &self,
        _percent: Option<u8>,
        _muted: Option<bool>,
    ) -> Result<Volume, CapabilityError> {
        missing()
    }
}

impl SystemBackend for MacosSystem {
    fn read(&self, _topic: Topic) -> Result<SystemEvent, CapabilityError> {
        missing()
    }

    fn watch(&self, _topic: Topic, _changed: Changed) -> Result<Watch, CapabilityError> {
        missing()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reading_is_unsupported_and_none_is_made_up() {
        for topic in [
            Topic::Audio,
            Topic::Battery,
            Topic::Network,
            Topic::Workspaces,
        ] {
            let error = MacosSystem.read(topic).unwrap_err();
            assert_eq!(error.code(), CapabilityErrorCode::UnknownCapability);
        }
        assert!(MacosSystem.set_volume(Some(50), None).is_err());
        assert!(MacosSystem.switch_workspace(1).is_err());
    }
}
