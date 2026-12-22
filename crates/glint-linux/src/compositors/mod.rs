//! Read-only workspace protocol interpretation over supplied IPC records.
//!
//! These providers do not open sockets, subscribe, or identify the owner of a
//! connection. The caller must supply complete records from the same observed
//! session. Recognized wire evidence does not establish usable host support.

use glint_platform::{CapabilityError, CapabilityErrorCode};

use crate::{Compositor, SessionDiscovery, SessionKind};

pub mod niri;
pub mod sway;

/// A complete IPC record, or the outcome of trying to observe one.
#[derive(Debug, Clone, Copy)]
pub enum ProtocolObservation<'a> {
    /// This operation was not observed. This is not an empty reply.
    NotObserved,
    /// One complete frame (Sway) or line (Niri) from the caller.
    Message(&'a [u8]),
    /// The caller's actual typed observation failure.
    Failed(&'a CapabilityError),
}

impl<'a> ProtocolObservation<'a> {
    fn message(self) -> Result<&'a [u8], CapabilityError> {
        match self {
            Self::Message(bytes) => Ok(bytes),
            Self::NotObserved => Err(CapabilityError::new(
                CapabilityErrorCode::TemporaryUnavailable,
                None,
                "No compositor IPC record was observed.",
            )),
            Self::Failed(error) => Err(error.clone()),
        }
    }
}

fn check_session(
    session: &SessionDiscovery,
    compositor: Compositor,
) -> Result<(), CapabilityError> {
    let conflicting_compositor =
        session.compositor != Compositor::Unknown && session.compositor != compositor;
    if matches!(session.kind, SessionKind::X11 | SessionKind::Unsupported) || conflicting_compositor
    {
        return Err(unsupported(
            "The observed session does not match this compositor.",
        ));
    }
    Ok(())
}

fn unsupported(message: &'static str) -> CapabilityError {
    CapabilityError::new(CapabilityErrorCode::UnsupportedSession, None, message)
}

fn failure(message: &'static str) -> CapabilityError {
    CapabilityError::new(CapabilityErrorCode::AdapterFailure, None, message)
}
