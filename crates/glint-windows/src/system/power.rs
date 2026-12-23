//! Battery and power source.

use std::ffi::c_void;

use glint_events::Battery;
use glint_platform::{CapabilityError, CapabilityErrorCode};
use glint_system::native::{Bell, Changed, Watch};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Power::{
    DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, GetSystemPowerStatus, HPOWERNOTIFY,
    PowerSettingRegisterNotification, PowerSettingUnregisterNotification, SYSTEM_POWER_STATUS,
};
use windows::Win32::System::SystemServices::{
    GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING,
};
use windows::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_CALLBACK;

use super::{context, failure, refused, ring};
use crate::capabilities;

/// Bit of `BatteryFlag`.
const CHARGING: u8 = 8;

fn status() -> Result<SYSTEM_POWER_STATUS, CapabilityError> {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: a valid out-pointer.
    unsafe { GetSystemPowerStatus(&mut status) }
        .map_err(|error| refused("power status", &error))?;
    Ok(status)
}

pub(super) fn battery() -> Result<Battery, CapabilityError> {
    let status = status()?;
    // The same rule as for the capability, so both say the same.
    if let glint_platform::Availability::Unavailable { reason } =
        capabilities::battery(status.BatteryFlag)
    {
        return Err(failure(reason.kind().code(), reason.detail()));
    }
    // 255 is unknown.
    Battery::new(
        status.BatteryLifePercent,
        status.BatteryFlag & CHARGING != 0,
    )
    .ok_or_else(|| {
        failure(
            CapabilityErrorCode::TemporaryUnavailable,
            "Windows does not know the battery level",
        )
    })
}

pub(super) fn on_mains() -> Result<bool, CapabilityError> {
    match status()?.ACLineStatus {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(failure(
            CapabilityErrorCode::TemporaryUnavailable,
            "Windows does not know the power source",
        )),
    }
}

unsafe extern "system" fn power_changed(context: *const c_void, _: u32, _: *const c_void) -> u32 {
    ring(context);
    0
}

/// One notification of Windows.
struct Registration {
    handle: HPOWERNOTIFY,
    /// Kept for as long as Windows may read it.
    _recipient: Box<DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS>,
}

// SAFETY: the handle may be closed on any thread, and the recipient holds a
// function and a number.
unsafe impl Send for Registration {}

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: registered by `watch` and closed once. A callback that runs
        // now only looks up a number.
        let _ = unsafe { PowerSettingUnregisterNotification(self.handle) };
    }
}

pub(super) fn watch(changed: Changed) -> Result<Watch, CapabilityError> {
    let bell = Bell::new(changed)?;
    let mut registrations = Vec::new();
    for setting in [GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING] {
        let recipient = Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
            Callback: Some(power_changed),
            Context: context(&bell),
        });
        let mut handle = std::ptr::null_mut();
        // SAFETY: with DEVICE_NOTIFY_CALLBACK the recipient is a pointer to
        // these parameters, which outlive the registration.
        unsafe {
            PowerSettingRegisterNotification(
                &setting,
                DEVICE_NOTIFY_CALLBACK,
                HANDLE((&raw const *recipient).cast_mut().cast()),
                &mut handle,
            )
        }
        .ok()
        .map_err(|error| refused("power notification", &error))?;
        registrations.push(Registration {
            handle: HPOWERNOTIFY(handle as isize),
            _recipient: recipient,
        });
    }
    // Dropped in this order: first no more callbacks, then their bell.
    Ok(Box::new((registrations, bell)))
}
