//! The wallpaper per monitor through `IDesktopWallpaper` (WIN-002).

use std::path::Path;

use glint_installer::{NativeError, NativeErrorKind};
use glint_platform::{CapabilityError, ErrorCategory};
use glint_system::wallpaper::WallpaperBackend;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::{DSS_SLIDESHOW, DesktopWallpaper, IDesktopWallpaper};
use windows::core::{Error, HSTRING, PWSTR, Result};

use crate::probe::policy_is_set;
use crate::system::{refused, with_com};

/// Displays are named by their device path, which stays the same while a
/// monitor is attached.
#[derive(Debug, Clone, Copy, Default)]
pub struct WindowsWallpaper;

fn native_error(error: &CapabilityError) -> NativeError {
    let kind = match error.category() {
        ErrorCategory::Unsupported => NativeErrorKind::Unsupported,
        ErrorCategory::Permission => NativeErrorKind::PermissionDenied,
        ErrorCategory::Unavailable => NativeErrorKind::Unavailable,
        ErrorCategory::Timeout => NativeErrorKind::Timeout,
        _ => NativeErrorKind::Failure,
    };
    NativeError::new(kind, error.message())
}

fn failed(error: &Error) -> NativeError {
    native_error(&refused("desktop wallpaper", error))
}

fn desktop() -> Result<IDesktopWallpaper> {
    // SAFETY: plain COM activation.
    unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }
}

/// Takes over a text that Windows allocated.
///
/// # Safety
///
/// `text` is null or a terminated string from `CoTaskMemAlloc` that nobody
/// else frees.
unsafe fn take(text: PWSTR) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: promised by the caller; it is not used after it was freed.
    unsafe {
        let copy = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0.cast_const().cast()));
        copy
    }
}

fn shown(desktop: &IDesktopWallpaper, display: &str) -> Result<String> {
    // SAFETY: a call on a valid interface, whose result is ours to free.
    unsafe { Ok(take(desktop.GetWallpaper(&HSTRING::from(display))?)) }
}

/// Shows the picture at `path`, or the plain background for an empty path, and
/// looks whether Windows took it.
fn show(display: &str, path: &str) -> std::result::Result<(), NativeError> {
    if policy_is_set() {
        return Err(NativeError::new(
            NativeErrorKind::PermissionDenied,
            "an administrator has fixed the wallpaper",
        ));
    }
    let now = with_com(|| {
        let desktop = desktop()?;
        // SAFETY: a call on a valid interface with terminated strings.
        unsafe { desktop.SetWallpaper(&HSTRING::from(display), &HSTRING::from(path)) }?;
        shown(&desktop, display)
    })
    .map_err(|error| failed(&error))?;
    if now.eq_ignore_ascii_case(path) {
        Ok(())
    } else {
        Err(NativeError::new(
            NativeErrorKind::Failure,
            format!("Windows shows {now:?} instead of {path:?}"),
        ))
    }
}

impl WallpaperBackend for WindowsWallpaper {
    fn displays(&self) -> std::result::Result<Vec<String>, NativeError> {
        with_com(|| {
            let desktop = desktop()?;
            let mut displays = Vec::new();
            // SAFETY: calls on a valid interface; the path is ours to free.
            unsafe {
                for index in 0..desktop.GetMonitorDevicePathCount()? {
                    let display = take(desktop.GetMonitorDevicePathAt(index)?);
                    // Windows remembers monitors that are gone; they have no
                    // place on the desktop.
                    let place = desktop
                        .GetMonitorRECT(&HSTRING::from(display.as_str()))
                        .unwrap_or_default();
                    if place.right > place.left && place.bottom > place.top {
                        displays.push(display);
                    }
                }
            }
            Ok(displays)
        })
        .map_err(|error| failed(&error))
    }

    /// The path of the picture; empty for a plain background.
    fn get(&self, display: &str) -> std::result::Result<String, NativeError> {
        let (path, slideshow) = with_com(|| {
            let desktop = desktop()?;
            // SAFETY: a call on a valid interface that only reads.
            let status = unsafe { desktop.GetStatus() }?;
            Ok((shown(&desktop, display)?, status.0 & DSS_SLIDESHOW.0 != 0))
        })
        .map_err(|error| failed(&error))?;
        let lost = |why: String| Err(NativeError::new(NativeErrorKind::Unavailable, why));
        if slideshow {
            return lost(
                "Windows runs its own slideshow, which Glint could not bring back".to_owned(),
            );
        }
        if !path.is_empty() && !Path::new(&path).is_file() {
            return lost(format!(
                "the picture shown now, {path}, does not exist any more, so it could not come back"
            ));
        }
        Ok(path)
    }

    fn set(&mut self, display: &str, picture: &Path) -> std::result::Result<(), NativeError> {
        let path = picture.to_str().ok_or_else(|| {
            NativeError::new(
                NativeErrorKind::Failure,
                "the picture's path is not Unicode",
            )
        })?;
        show(display, path)
    }

    fn restore(&mut self, display: &str, state: &str) -> std::result::Result<(), NativeError> {
        show(display, state)
    }

    fn time_of_day(&self) -> Option<u32> {
        // SAFETY: only reads the clock.
        let now = unsafe { GetLocalTime() };
        Some(u32::from(now.wHour) * 3600 + u32::from(now.wMinute) * 60 + u32::from(now.wSecond))
    }
}
