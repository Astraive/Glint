//! BlueZ.

use glint_platform::{CapabilityError, CapabilityErrorCode};

use super::{bus_error, failure};
use crate::dbus::{Connection, Value};

pub(super) const SERVICE: &str = "org.bluez";

/// The Bluetooth radio, and who is connected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bluetooth {
    /// A radio is switched on.
    pub powered: bool,
    /// The names of the connected devices, sorted.
    pub connected: Vec<String>,
}

pub(super) fn read(bus: &mut Connection) -> Result<Bluetooth, CapabilityError> {
    let objects = bus
        .call(
            SERVICE,
            "/",
            "org.freedesktop.DBus.ObjectManager",
            "GetManagedObjects",
            &[],
        )
        .map_err(|error| bus_error("BlueZ", &error))?;
    let interfaces = |name: &'static str| {
        objects
            .iter()
            .flat_map(Value::dict)
            .filter_map(move |(_, interfaces)| interfaces.get(name))
    };
    let flag = |object: &Value, name: &str| object.get(name).and_then(Value::bool) == Some(true);
    let mut radios = interfaces("org.bluez.Adapter1").peekable();
    if radios.peek().is_none() {
        return Err(failure(
            CapabilityErrorCode::HardwareUnavailable,
            "this computer has no Bluetooth radio",
        ));
    }
    let mut connected: Vec<String> = interfaces("org.bluez.Device1")
        .filter(|device| flag(device, "Connected"))
        .filter_map(|device| device.get("Alias").and_then(Value::text))
        .map(str::to_owned)
        .collect();
    connected.sort();
    Ok(Bluetooth {
        powered: radios.any(|radio| flag(radio, "Powered")),
        connected,
    })
}
