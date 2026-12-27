//! The macOS adapter: what the Mac offers, the surface host, the controls that
//! need the user's permission, and Glint's own status item.
//!
//! `MacosSystem` reads audio, power and applications, `SystemEvents` controls
//! power and other applications' windows once the user allowed it, and
//! `MacosWallpaper` is the wallpaper in the apply journal. The surfaces of
//! themes are offered while [`surface_host`] shows them in this process. Nobody
//! has used any of it on a real Mac yet; hosted virtual ones run the tests.

// The host calls AppKit and WebKit, whose bindings cannot check everything.
#![deny(unsafe_code)]
#![warn(missing_docs)]

mod capabilities;
mod credentials;
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod host;
mod login_item;
pub mod permission;
pub mod power;
#[cfg(any(target_os = "macos", test))]
mod status_bar;
mod stop;
#[cfg(target_os = "macos")]
mod system;
mod system_events;
#[cfg(target_os = "macos")]
mod wallpaper;

pub use capabilities::{MacosCapabilityFamily, MacosCapabilityMap};
pub use credentials::git_credentials;
#[cfg(target_os = "macos")]
pub use host::MacosSurfaces;
pub use login_item::login_item;
#[cfg(target_os = "macos")]
pub use status_bar::StatusItemBackend;
pub use stop::watch_session_end;
#[cfg(target_os = "macos")]
pub use system::{Application, MacosSystem};
pub use system_events::{AppWindows, SystemEvents};
#[cfg(target_os = "macos")]
pub use wallpaper::MacosWallpaper;

use std::sync::Arc;

use glint_installer::NativeAdapter;
#[cfg(target_os = "macos")]
use glint_platform::Accessibility;
use glint_platform::{
    Capability, CapabilityAdapter, CapabilityError, PlatformAdapter, PlatformSession,
};
use glint_surfaces::{BackendError, SurfaceBackend};
use glint_system::native::SystemBackend;

/// ID of the wallpaper adapter.
pub const WALLPAPER_ADAPTER: &str = "macos.wallpaper";

/// The adapter for a macOS session, for a
/// [`PlatformRegistry`](glint_platform::PlatformRegistry).
pub fn platform_adapter(session: &PlatformSession) -> Option<Arc<dyn PlatformAdapter>> {
    (session.os() == "macos").then(|| -> Arc<dyn PlatformAdapter> { Arc::new(MacosAdapter::new()) })
}

/// The preferences of a Mac that the core can change and put back. Empty for
/// another system's session.
pub fn native_adapters(session: &PlatformSession) -> Vec<Box<dyn NativeAdapter>> {
    #[cfg(target_os = "macos")]
    if session.os() == "macos" {
        return vec![Box::new(glint_system::wallpaper::WallpaperAdapter::new(
            WALLPAPER_ADAPTER,
            MacosWallpaper,
        ))];
    }
    #[cfg(not(target_os = "macos"))]
    let _ = session;
    Vec::new()
}

/// Runs `core` and returns what it returns. On macOS, windows belong to the main
/// thread of a process, so there `core` gets a thread of its own and has to be
/// called through this for [`surface_host`] to work. On other systems, and
/// outside a login session, `core` simply runs.
pub fn with_application<T: Send + 'static>(core: impl FnOnce() -> T + Send + 'static) -> T {
    #[cfg(target_os = "macos")]
    {
        host::with_application(core)
    }
    #[cfg(not(target_os = "macos"))]
    {
        core()
    }
}

/// What shows the surfaces of themes on a Mac. `None` for another system's
/// session.
///
/// # Errors
///
/// Why this session cannot show any.
pub fn surface_host(
    session: &PlatformSession,
) -> Option<Result<Box<dyn SurfaceBackend>, BackendError>> {
    #[cfg(target_os = "macos")]
    if session.os() == "macos" {
        let host = MacosSurfaces::start();
        return Some(host.map(|host| -> Box<dyn SurfaceBackend> { Box::new(host) }));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = session;
    None
}

/// What the pages of themes read and change of a Mac. `None` for another
/// system's session.
pub fn system_backend(session: &PlatformSession) -> Option<Arc<dyn SystemBackend>> {
    #[cfg(target_os = "macos")]
    if session.os() == "macos" {
        return Some(Arc::new(MacosSystem));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = session;
    None
}

/// The macOS discovery adapter.
#[derive(Default)]
pub struct MacosAdapter {
    #[cfg(target_os = "macos")]
    system: MacosSystem,
}

impl MacosAdapter {
    /// Creates an adapter without probing the operating system.
    pub const fn new() -> Self {
        Self {
            #[cfg(target_os = "macos")]
            system: MacosSystem,
        }
    }

    /// Reports the availability of every adapter-local family, asked now. It
    /// changes nothing and shows no question about a permission.
    ///
    /// Glint's own windows are available while [`surface_host`] shows them in this
    /// process. On other systems no family has a provider. This inventory can be
    /// serialized for internal diagnostics; it is not an SDK or IPC contract.
    pub fn discover(&self) -> MacosCapabilityMap {
        #[cfg(target_os = "macos")]
        {
            // One answer for the battery and the source.
            let power = self.system.power();
            let map = MacosCapabilityMap::collect(|family| self.probe(family, &power));
            if host::is_started() {
                map.with_host()
            } else {
                map
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            MacosCapabilityMap::collect(|_| None)
        }
    }

    #[cfg(target_os = "macos")]
    fn probe(
        &self,
        family: MacosCapabilityFamily,
        power: &Result<power::PowerStatus, CapabilityError>,
    ) -> Option<glint_platform::Availability> {
        use glint_platform::Availability;
        use glint_system::native::AudioBackend;
        use glint_system::wallpaper::WallpaperBackend;

        let state = |usable: Availability, result: Result<(), CapabilityError>| match result {
            Ok(()) => usable,
            Err(error) => unavailable(&error),
        };
        Some(match family {
            MacosCapabilityFamily::Audio => {
                state(Availability::Supported, self.system.volume().map(drop))
            }
            MacosCapabilityFamily::Battery => {
                let battery = power.clone().and_then(system::battery);
                state(Availability::ReadOnly, battery.map(drop))
            }
            MacosCapabilityFamily::PowerSource => {
                state(Availability::ReadOnly, power.clone().map(drop))
            }
            MacosCapabilityFamily::Apps => Availability::Supported,
            MacosCapabilityFamily::PowerActions => system_events().power_availability(),
            MacosCapabilityFamily::AppWindows => system_events().windows_availability(),
            MacosCapabilityFamily::Wallpaper => match MacosWallpaper.displays() {
                Ok(displays) if !displays.is_empty() => Availability::Supported,
                Ok(_) => no_wallpaper("no display is attached"),
                Err(error) => no_wallpaper(&error.message),
            },
            MacosCapabilityFamily::OwnedWindows
            | MacosCapabilityFamily::StatusItems
            | MacosCapabilityFamily::Displays
            | MacosCapabilityFamily::SystemToggles => return None,
        })
    }
}

/// The controls of this Mac that go through System Events. One for the
/// process, so that macOS asks the user at most once about each permission.
#[cfg(target_os = "macos")]
pub fn system_events() -> &'static SystemEvents {
    static EVENTS: std::sync::OnceLock<SystemEvents> = std::sync::OnceLock::new();
    EVENTS.get_or_init(|| {
        SystemEvents::new(
            permission::MacosConsent,
            glint_system::tool::Tool::new("/usr/bin/osascript", Vec::new()),
        )
    })
}

#[cfg(target_os = "macos")]
fn no_wallpaper(why: &str) -> glint_platform::Availability {
    unavailable(&CapabilityError::new(
        glint_platform::CapabilityErrorCode::TemporaryUnavailable,
        None,
        why,
    ))
}

/// A provider's error as the state of its capability.
#[cfg(target_os = "macos")]
fn unavailable(error: &CapabilityError) -> glint_platform::Availability {
    use glint_platform::{Availability, CapabilityErrorCode, UnavailableKind};
    let kind = match error.code() {
        CapabilityErrorCode::PermissionRequired => return Availability::PermissionRequired,
        CapabilityErrorCode::HardwareUnavailable => UnavailableKind::HardwareUnavailable,
        _ => UnavailableKind::TemporaryUnavailable,
    };
    Availability::unavailable(kind, error.message()).expect("every error here has a text")
}

impl CapabilityAdapter for MacosAdapter {
    fn name(&self) -> &str {
        "macos"
    }

    fn discover(&self) -> Result<Vec<Capability>, CapabilityError> {
        Ok(MacosAdapter::discover(self).registered_capabilities())
    }

    /// Under Accessibility, Display. macOS has no setting for the size of text that
    /// a program could read.
    #[cfg(target_os = "macos")]
    fn accessibility(&self) -> Accessibility {
        let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
        Accessibility {
            reduced_motion: workspace.accessibilityDisplayShouldReduceMotion(),
            more_contrast: workspace.accessibilityDisplayShouldIncreaseContrast(),
            ..Accessibility::default()
        }
    }
}
