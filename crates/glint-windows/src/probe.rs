//! The probes. Each asks Windows for the thing itself; none changes a setting.

use std::sync::{Mutex, PoisonError, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use glint_platform::{Accessibility, Availability, UnavailableKind};
use windows::{
    Win32::{
        Foundation::{
            E_ACCESSDENIED, ERROR_HOTKEY_ALREADY_REGISTERED, ERROR_NOT_FOUND, ERROR_SUCCESS,
            HANDLE, REGDB_E_CLASSNOTREG,
        },
        Graphics::Dwm::DwmIsCompositionEnabled,
        Media::Audio::{
            Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole,
            eRender,
        },
        Networking::NetworkListManager::{INetworkListManager, NetworkListManager},
        System::{
            Com::{
                CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
            },
            Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
            StationsAndDesktops::{
                GetProcessWindowStation, GetUserObjectInformationW, UOI_FLAGS, USEROBJECTFLAGS,
            },
        },
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            Input::KeyboardAndMouse::{
                MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey,
                VK_F24,
            },
            Shell::{
                ABM_GETTASKBARPOS, APPBARDATA, BHID_EnumItems, DesktopWallpaper,
                FOLDERID_AppsFolder, IDesktopWallpaper, IEnumShellItems, IShellItem,
                KF_FLAG_DEFAULT, SHAppBarMessage, SHGetKnownFolderItem,
            },
            WindowsAndMessaging::{
                GetSystemMetrics, SM_CMONITORS, SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST,
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW, WSF_VISIBLE,
            },
        },
    },
    core::{BOOL, Error, HRESULT, PCWSTR, w},
};

use crate::capabilities::{
    WindowsCapabilityFamily as Family, WindowsCapabilityMap, battery, power_source, unavailable,
};

/// Longer than any probe took on a working system; a hung shell or audio
/// service must not hang Glint.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// The worker whose call never returned, if there is one.
static STUCK: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

/// What the user set under Accessibility (A11Y-004). WebView2 makes a page larger by
/// itself when text is (`tests/accessibility.rs`).
pub(crate) fn accessibility() -> Accessibility {
    let mut animation = BOOL(1);
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let none = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
    // SAFETY: each call writes one value of the type that its action is documented
    // with, and the structure has its size set. A failed call leaves the default.
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut animation).cast()),
            none,
        );
        let _ = SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            Some((&raw mut contrast).cast()),
            none,
        );
    }
    Accessibility {
        reduced_motion: !animation.as_bool(),
        more_contrast: contrast.dwFlags.contains(HCF_HIGHCONTRASTON),
        text_percent: registry_number(
            w!(r"Software\Microsoft\Accessibility"),
            w!("TextScaleFactor"),
        )
        .and_then(|percent| percent.try_into().ok())
        .unwrap_or(100),
        engine_zooms: true,
    }
}

pub(crate) fn discover() -> WindowsCapabilityMap {
    discover_with(&STUCK, PROBE_TIMEOUT, probe)
}

fn discover_with(
    stuck: &Mutex<Option<JoinHandle<()>>>,
    timeout: Duration,
    probe: impl Fn(Family) -> Availability + Send + 'static,
) -> WindowsCapabilityMap {
    let late = || {
        unavailable(
            UnavailableKind::TemporaryUnavailable,
            "Windows did not answer in time",
        )
    };
    let mut stuck = stuck.lock().unwrap_or_else(PoisonError::into_inner);
    // A second worker would hang on the same call, and each refresh would
    // leave another one behind.
    if stuck.as_ref().is_some_and(|worker| !worker.is_finished()) {
        return WindowsCapabilityMap::collect(|_| late());
    }
    let (sender, results) = mpsc::channel();
    // One worker with its own COM apartment. If a call never returns, the
    // worker is left behind and the families it still owed are reported.
    let worker = thread::Builder::new()
        .name("glint-discover".to_owned())
        .spawn(move || {
            // SAFETY: balanced by CoUninitialize below on the same thread.
            let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            for family in Family::ALL {
                if sender.send(probe(family)).is_err() {
                    break;
                }
            }
            if com.is_ok() {
                // SAFETY: every COM object of the probes was dropped above.
                unsafe { CoUninitialize() };
            }
        });
    let mut answers = worker.is_ok();
    let map = WindowsCapabilityMap::collect(|_| {
        let result = answers
            .then(|| results.recv_timeout(timeout).ok())
            .flatten();
        // Results arrive in order, so after one missing the rest are unknown.
        answers = result.is_some();
        result.unwrap_or_else(late)
    });
    *stuck = worker.ok().filter(|_| !answers);
    map
}

fn probe(family: Family) -> Availability {
    match family {
        Family::Wallpaper => wallpaper(),
        Family::Appbar => on_desktop(appbar),
        Family::Overlay => on_desktop(overlay),
        Family::Audio => audio(),
        Family::Battery => power(|status| battery(status.BatteryFlag)),
        Family::PowerSource => power(|status| power_source(status.ACLineStatus)),
        Family::Network => network(),
        Family::Apps => apps(),
        Family::Hotkey => on_desktop(hotkey),
        Family::Surfaces => on_desktop(surfaces),
        Family::DesktopLayer => unavailable(
            UnavailableKind::NotAdvertised,
            "Windows documents no way to put a window between the wallpaper and the icons",
        ),
    }
}

fn surfaces() -> Availability {
    match crate::host::runtime_version() {
        // An old one still shows the default theme (RND-010).
        Ok(_) => Availability::Supported,
        Err(error) => unavailable(UnavailableKind::TemporaryUnavailable, error.message),
    }
}

/// Maps a failed call to a state. `what` completes "Windows offers no ...".
fn refused(what: &str, error: &Error) -> Availability {
    match error.code() {
        E_ACCESSDENIED => Availability::PermissionRequired,
        REGDB_E_CLASSNOTREG => unavailable(
            UnavailableKind::UnsupportedPlatform,
            format!("This Windows has no {what}"),
        ),
        code => unavailable(
            UnavailableKind::TemporaryUnavailable,
            format!("Windows offers no {what} right now (0x{:08X})", code.0),
        ),
    }
}

/// Runs `probe` only where windows can be seen: a service or a remote shell
/// has a window station without a screen.
fn on_desktop(probe: fn() -> Availability) -> Availability {
    let mut flags = USEROBJECTFLAGS::default();
    // SAFETY: the buffer is a USEROBJECTFLAGS of the size given, as UOI_FLAGS
    // requires; the station handle is owned by the process.
    let visible = unsafe {
        GetProcessWindowStation().and_then(|station| {
            GetUserObjectInformationW(
                HANDLE(station.0),
                UOI_FLAGS,
                Some((&raw mut flags).cast()),
                size_of::<USEROBJECTFLAGS>() as u32,
                None,
            )
        })
    }
    .is_ok_and(|()| flags.dwFlags & WSF_VISIBLE as u32 != 0);
    if visible {
        probe()
    } else {
        unavailable(
            UnavailableKind::UnsupportedSession,
            "This session has no interactive desktop",
        )
    }
}

fn wallpaper() -> Availability {
    // SAFETY: plain COM activation and a call without arguments.
    let monitors = unsafe {
        CoCreateInstance::<_, IDesktopWallpaper>(&DesktopWallpaper, None, CLSCTX_ALL)
            .and_then(|wallpaper| wallpaper.GetMonitorDevicePathCount())
    };
    match monitors {
        Ok(0) => unavailable(
            UnavailableKind::HardwareUnavailable,
            "No monitor is attached",
        ),
        // An administrator can keep the user from changing it.
        Ok(_) if policy_is_set() => Availability::ReadOnly,
        Ok(_) => Availability::Supported,
        Err(error) => refused("desktop wallpaper service", &error),
    }
}

pub(crate) fn policy_is_set() -> bool {
    registry_number(
        w!(r"Software\Microsoft\Windows\CurrentVersion\Policies\ActiveDesktop"),
        w!("NoChangingWallPaper"),
    )
    .is_some_and(|value| value != 0)
}

/// A number of the user's own part of the registry.
fn registry_number(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: a DWORD buffer with its size, as RRF_RT_REG_DWORD requires.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    (status == ERROR_SUCCESS).then_some(value)
}

fn appbar() -> Availability {
    let mut data = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        ..Default::default()
    };
    // SAFETY: a correctly sized APPBARDATA; this message only reads.
    if unsafe { SHAppBarMessage(ABM_GETTASKBARPOS, &mut data) } != 0 {
        Availability::Supported
    } else {
        unavailable(
            UnavailableKind::TemporaryUnavailable,
            "Explorer's taskbar is not running, so no screen edge can be reserved",
        )
    }
}

fn overlay() -> Availability {
    // SAFETY: both calls only read.
    match unsafe { (GetSystemMetrics(SM_CMONITORS), DwmIsCompositionEnabled()) } {
        (0, _) => unavailable(
            UnavailableKind::HardwareUnavailable,
            "No monitor is attached",
        ),
        (_, Ok(on)) if on.as_bool() => Availability::Supported,
        (_, Ok(_)) => unavailable(
            UnavailableKind::TemporaryUnavailable,
            "Desktop composition is off, so windows cannot be transparent",
        ),
        (_, Err(error)) => refused("desktop composition", &error),
    }
}

fn audio() -> Availability {
    // SAFETY: plain COM activation; the endpoint is only opened, not changed.
    let volume = unsafe {
        CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .and_then(|devices| devices.GetDefaultAudioEndpoint(eRender, eConsole))
            .and_then(|device| device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None))
            .and_then(|volume| volume.GetMasterVolumeLevelScalar())
    };
    match volume {
        Ok(_) => Availability::Supported,
        Err(error) if error.code() == HRESULT::from_win32(ERROR_NOT_FOUND.0) => unavailable(
            UnavailableKind::HardwareUnavailable,
            "This machine has no audio output device",
        ),
        Err(error) => refused("audio output", &error),
    }
}

fn power(read: fn(&SYSTEM_POWER_STATUS) -> Availability) -> Availability {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: a valid out-pointer.
    match unsafe { GetSystemPowerStatus(&mut status) } {
        Ok(()) => read(&status),
        Err(error) => refused("power status", &error),
    }
}

fn network() -> Availability {
    // SAFETY: plain COM activation and a call that only reads. Being offline is
    // a reading, not a missing capability.
    let connectivity = unsafe {
        CoCreateInstance::<_, INetworkListManager>(&NetworkListManager, None, CLSCTX_ALL)
            .and_then(|networks| networks.GetConnectivity())
    };
    match connectivity {
        Ok(_) => Availability::ReadOnly,
        Err(error) => refused("network list", &error),
    }
}

fn apps() -> Availability {
    // SAFETY: documented shell calls; `next` has room for the one item asked
    // for. Nothing is launched and no name is read.
    let first = unsafe {
        SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)
            .and_then(|folder| folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems))
            .and_then(|items| {
                let mut next = [None];
                items.Next(&mut next, None).map(|()| next[0].is_some())
            })
    };
    match first {
        Ok(true) => Availability::Supported,
        Ok(false) => unavailable(
            UnavailableKind::TemporaryUnavailable,
            "The shell lists no application",
        ),
        Err(error) => refused("application list", &error),
    }
}

fn hotkey() -> Availability {
    // Ctrl+Alt+Shift+F24 exists on no common keyboard. It is held for an
    // instant, on this thread, to see whether the session registers shortcuts.
    const ID: i32 = 1;
    // SAFETY: a thread-owned shortcut that is released right away.
    let registered = unsafe {
        RegisterHotKey(
            None,
            ID,
            MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT,
            u32::from(VK_F24.0),
        )
        .map(|()| {
            let _ = UnregisterHotKey(None, ID);
        })
    };
    match registered {
        Ok(()) => Availability::Supported,
        // Someone else has it, so shortcuts do work here.
        Err(error) if error.code() == HRESULT::from_win32(ERROR_HOTKEY_ALREADY_REGISTERED.0) => {
            Availability::Supported
        }
        Err(error) => refused("global shortcut", &error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn a_hung_probe_keeps_one_worker_until_it_returns() {
        let stuck = Mutex::new(None);
        let calls = Arc::new(AtomicUsize::new(0));
        let (release, released) = mpsc::channel::<()>();
        let released = Arc::new(Mutex::new(released));
        let discover = || {
            let (calls, released) = (calls.clone(), released.clone());
            discover_with(&stuck, Duration::from_secs(1), move |_| {
                calls.fetch_add(1, Ordering::SeqCst);
                let _ = released.lock().unwrap().recv();
                Availability::Supported
            })
        };
        for _ in 0..3 {
            assert!(!discover().availability(Family::Audio).is_usable());
        }

        // Once the call returns, the next refresh asks again.
        drop(release);
        let worker = stuck.lock().unwrap().take().unwrap();
        worker.join().unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(discover().availability(Family::Audio).is_usable());
    }
}
