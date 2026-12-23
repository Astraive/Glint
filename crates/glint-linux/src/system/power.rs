//! UPower. Its display device sums up the batteries of the computer itself,
//! not those of a mouse or a headset.

use glint_events::Battery;
use glint_platform::{CapabilityError, CapabilityErrorCode};

use super::{bus_error, failure};
use crate::dbus::{Connection, Value};

pub(super) const SERVICE: &str = "org.freedesktop.UPower";
const PATH: &str = "/org/freedesktop/UPower";
const DEVICE: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
/// `Type` of a device: 2 is a battery.
const BATTERY: u64 = 2;
/// `State` of a device: 1 is charging.
const CHARGING: u64 = 1;

pub(super) fn battery(bus: &mut Connection) -> Result<Battery, CapabilityError> {
    let device = bus
        .properties(SERVICE, DEVICE, "org.freedesktop.UPower.Device")
        .map_err(|error| bus_error("UPower", &error))?;
    let present = device.get("IsPresent").and_then(Value::bool) == Some(true)
        && device.get("Type").and_then(Value::uint) == Some(BATTERY);
    if !present {
        return Err(failure(
            CapabilityErrorCode::HardwareUnavailable,
            "this computer has no battery",
        ));
    }
    let charging = device.get("State").and_then(Value::uint) == Some(CHARGING);
    device
        .get("Percentage")
        .and_then(Value::double)
        .filter(|percent| (0.0..=100.0).contains(percent))
        // In range, so nothing is cut off.
        .and_then(|percent| Battery::new(percent.round() as u8, charging))
        .ok_or_else(|| {
            failure(
                CapabilityErrorCode::AdapterFailure,
                "UPower reports no battery level",
            )
        })
}

pub(super) fn on_mains(bus: &mut Connection) -> Result<bool, CapabilityError> {
    bus.properties(SERVICE, PATH, SERVICE)
        .map_err(|error| bus_error("UPower", &error))?
        .get("OnBattery")
        .and_then(Value::bool)
        .map(|on_battery| !on_battery)
        .ok_or_else(|| {
            failure(
                CapabilityErrorCode::AdapterFailure,
                "UPower reports no power source",
            )
        })
}
