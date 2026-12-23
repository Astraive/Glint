//! NetworkManager. Only whether the computer is online: the name of the
//! network is another capability, which is more sensitive.

use glint_platform::{CapabilityError, CapabilityErrorCode};

use super::{bus_error, failure};
use crate::dbus::{Connection, Value};

pub(super) const SERVICE: &str = "org.freedesktop.NetworkManager";
const PATH: &str = "/org/freedesktop/NetworkManager";
/// `NM_STATE_CONNECTED_GLOBAL`: the internet is reachable.
const ONLINE: u64 = 70;

pub(super) fn online(bus: &mut Connection) -> Result<bool, CapabilityError> {
    let properties = bus
        .properties(SERVICE, PATH, SERVICE)
        .map_err(|error| bus_error("NetworkManager", &error))?;
    let state = properties
        .get("State")
        .and_then(Value::uint)
        .ok_or_else(|| {
            failure(
                CapabilityErrorCode::AdapterFailure,
                "NetworkManager reports no state",
            )
        })?;
    // 0 is NM_STATE_UNKNOWN.
    if state == 0 {
        return Err(failure(
            CapabilityErrorCode::TemporaryUnavailable,
            "NetworkManager does not know its state yet",
        ));
    }
    Ok(state == ONLINE)
}
