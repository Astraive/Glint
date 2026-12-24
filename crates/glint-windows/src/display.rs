//! What a monitor says about itself, for its key in a profile (PRF-005).

use glint_surfaces::DisplayIdentity;

/// The identity of the monitor behind a display device such as `\\.\DISPLAY1`.
/// Windows gives these names out anew, so only what the monitor itself says
/// makes a stable key ([`display_keys`](glint_surfaces::display_keys)). `None`
/// when no monitor is there, or on another system.
pub fn display_identity(device: &str) -> Option<DisplayIdentity> {
    #[cfg(windows)]
    {
        read(device)
    }
    #[cfg(not(windows))]
    {
        let _ = device;
        None
    }
}

#[cfg(windows)]
fn read(device: &str) -> Option<DisplayIdentity> {
    use windows::Win32::Graphics::Gdi::{DISPLAY_DEVICEW, EnumDisplayDevicesW};
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_BINARY, RegGetValueW};
    use windows::core::{HSTRING, w};

    /// `EDD_GET_DEVICE_INTERFACE_NAME`.
    const INTERFACE_NAME: u32 = 1;

    let mut monitor = DISPLAY_DEVICEW {
        cb: u32::try_from(size_of::<DISPLAY_DEVICEW>()).ok()?,
        ..DISPLAY_DEVICEW::default()
    };
    // SAFETY: `monitor` is writable and says its size; the name is
    // NUL-terminated.
    let found =
        unsafe { EnumDisplayDevicesW(&HSTRING::from(device), 0, &raw mut monitor, INTERFACE_NAME) };
    if !found.as_bool() {
        return None;
    }
    let end = monitor.DeviceID.iter().position(|unit| *unit == 0);
    let path = String::from_utf16_lossy(&monitor.DeviceID[..end.unwrap_or(128)]);
    // `\\?\DISPLAY#MODEL#INSTANCE#{class}`: where Windows keeps the monitor's EDID.
    let mut parts = path.strip_prefix(r"\\?\")?.split('#');
    let (bus, model, instance) = (parts.next()?, parts.next()?, parts.next()?);
    let key = HSTRING::from(format!(
        r"SYSTEM\CurrentControlSet\Enum\{bus}\{model}\{instance}\Device Parameters"
    ));
    let mut edid = [0_u8; 1024];
    let mut size = u32::try_from(edid.len()).ok()?;
    // SAFETY: `size` is the size of the writable `edid`; both names are
    // NUL-terminated.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &key,
            w!("EDID"),
            RRF_RT_REG_BINARY,
            None,
            Some(edid.as_mut_ptr().cast()),
            Some(&raw mut size),
        )
    };
    let known = read
        .is_ok()
        .then(|| edid.get(..usize::try_from(size).ok()?))
        .flatten()
        .and_then(|edid| DisplayIdentity::from_edid(edid, path.as_str()));
    // A virtual screen has no EDID; its model is all there is.
    Some(known.unwrap_or_else(|| DisplayIdentity {
        model: model.to_owned(),
        connector: path.clone(),
        ..DisplayIdentity::default()
    }))
}
