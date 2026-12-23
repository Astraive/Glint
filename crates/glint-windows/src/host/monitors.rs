//! The connected displays (WIN-008) and what the user set for the whole desktop.

use glint_schema::ColorScheme;
use glint_surfaces::DisplayRotation;
use sha2::{Digest, Sha256};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Globalization::GetUserDefaultLocaleName;
use windows::Win32::Graphics::Gdi::{
    DEVMODEW, DISPLAY_DEVICEW, DMDO_90, DMDO_180, DMDO_270, ENUM_CURRENT_SETTINGS,
    EnumDisplayDevicesW, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, HDC, HMONITOR,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MONITORINFOEXW, MonitorFromWindow,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    EDD_GET_DEVICE_INTERFACE_NAME, MONITORINFOF_PRIMARY, SPI_GETCLIENTAREAANIMATION,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{BOOL, PCWSTR, w};

use super::appbar::from_win;
use crate::displays::Display;

/// Every display that shows a part of the desktop. Empty for a moment while
/// Windows changes them.
pub(super) fn connected() -> Vec<Display> {
    unsafe extern "system" fn found(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        // SAFETY: `connected` passes its own vector and waits for the calls.
        unsafe { (*(list.0 as *mut Vec<HMONITOR>)).push(monitor) };
        true.into()
    }
    let mut monitors: Vec<HMONITOR> = Vec::new();
    // SAFETY: the callback gets the vector that outlives this call.
    let _ =
        unsafe { EnumDisplayMonitors(None, None, Some(found), LPARAM(&raw mut monitors as isize)) };
    let mut displays: Vec<Display> = Vec::new();
    for display in monitors.into_iter().filter_map(describe) {
        // Two outputs that Windows cannot tell apart.
        let twins = displays
            .iter()
            .filter(|known| known.id.starts_with(&display.id))
            .count();
        displays.push(match twins {
            0 => display,
            number => Display {
                id: format!("{}-{number}", display.id),
                ..display
            },
        });
    }
    displays
}

/// The display with the window in front.
pub(super) fn active(foreground: HWND) -> Option<String> {
    // SAFETY: any handle is allowed; the answer is the nearest display.
    describe(unsafe { MonitorFromWindow(foreground, MONITOR_DEFAULTTONEAREST) })
        .map(|display| display.id)
}

fn describe(monitor: HMONITOR) -> Option<Display> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: the structure names its own size, which has room for the name.
    let known = unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>()) };
    if !known.as_bool() {
        return None;
    }
    let (mut dpi, mut same) = (96, 96);
    // SAFETY: two valid out-pointers. Windows gives the same value twice.
    if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same) }.is_err() {
        dpi = 96;
    }
    let device = PCWSTR(info.szDevice.as_ptr());
    Some(Display {
        id: key(device),
        rect: from_win(info.monitorInfo.rcMonitor),
        work: from_win(info.monitorInfo.rcWork),
        dpi,
        rotation: rotation(device),
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
    })
}

/// The interface name of a display holds its maker, model and connector, and
/// stays the same over restarts. A page or a profile gets a digest of it.
fn key(device: PCWSTR) -> String {
    let mut found = DISPLAY_DEVICEW {
        cb: size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    // SAFETY: `device` ends with a zero, and the structure names its size.
    let known =
        unsafe { EnumDisplayDevicesW(device, 0, &mut found, EDD_GET_DEVICE_INTERFACE_NAME) };
    // A remote session has no such name.
    let name: &[u16] = if known.as_bool() && found.DeviceID[0] != 0 {
        &found.DeviceID
    } else {
        // SAFETY: ends with a zero, as above.
        unsafe { device.as_wide() }
    };
    let name = String::from_utf16_lossy(name.split(|unit| *unit == 0).next().unwrap_or_default());
    let digest = Sha256::digest(name.as_bytes());
    let digits: String = digest[..6]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("display-{digits}")
}

fn rotation(device: PCWSTR) -> DisplayRotation {
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: `device` ends with a zero, and the structure names its size.
    if !unsafe { EnumDisplaySettingsW(device, ENUM_CURRENT_SETTINGS, &mut mode) }.as_bool() {
        return DisplayRotation::Deg0;
    }
    // SAFETY: for a display, Windows fills this part of the union.
    match unsafe { mode.Anonymous1.Anonymous2.dmDisplayOrientation } {
        DMDO_90 => DisplayRotation::Deg90,
        DMDO_180 => DisplayRotation::Deg180,
        DMDO_270 => DisplayRotation::Deg270,
        _ => DisplayRotation::Deg0,
    }
}

/// The scheme that the user chose for applications.
pub(super) fn color_scheme() -> ColorScheme {
    let (mut light, mut size) = (0_u32, size_of::<u32>() as u32);
    // SAFETY: a DWORD with its size, and two texts that end with a zero.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut size),
        )
    };
    if read.is_ok() && light == 1 {
        ColorScheme::Light
    } else {
        ColorScheme::Dark
    }
}

/// Whether the user switched off animations.
pub(super) fn reduced_motion() -> bool {
    let mut animated = BOOL(1);
    // SAFETY: this action writes one BOOL.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut animated).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_ok() && !animated.as_bool()
}

/// The user's language as a BCP 47 tag.
pub(super) fn locale() -> String {
    // LOCALE_NAME_MAX_LENGTH
    let mut name = [0_u16; 85];
    // SAFETY: the buffer brings its length.
    let length = unsafe { GetUserDefaultLocaleName(&mut name) };
    let length = usize::try_from(length).unwrap_or(0).saturating_sub(1);
    if length == 0 {
        "en".to_owned()
    } else {
        String::from_utf16_lossy(&name[..length])
    }
}
