use glint_platform::{CapabilityError, CapabilityErrorCode};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSApplication, NSStatusBar, NSStatusItem, NSVariableStatusItemLength};
use objc2_foundation::NSString;

use super::{StatusItemDriver, StatusItemSlot, status_error};

/// Owns at most one Glint item in the macOS-managed status bar.
///
/// This is a native host component, not a shell surface, menu API, or theme
/// capability provider. macOS controls the item's placement and visibility.
/// The backend borrows the host application and remains on its main thread.
///
/// ```compile_fail
/// use glint_macos::StatusItemBackend;
/// fn sendable<T: Send>() {}
/// sendable::<StatusItemBackend<'static>>();
/// ```
///
/// ```compile_fail
/// use glint_macos::StatusItemBackend;
/// fn shareable<T: Sync>() {}
/// shareable::<StatusItemBackend<'static>>();
/// ```
pub struct StatusItemBackend<'app> {
    slot: StatusItemSlot<AppKitDriver<'app>>,
}

impl<'app> StatusItemBackend<'app> {
    /// Borrows an application initialized by the caller, without creating UI.
    ///
    /// The host must remove or drop this backend before it shuts down AppKit.
    pub fn new(application: &'app NSApplication, main_thread: MainThreadMarker) -> Self {
        Self {
            slot: StatusItemSlot::new(AppKitDriver {
                application,
                main_thread,
            }),
        }
    }

    /// Registers one item labeled Glint, only while the host app is running.
    ///
    /// Failure leaves the backend unchanged; a duplicate creation is a
    /// conflict. Success does not guarantee the item is visible on the display.
    pub fn create(&mut self) -> Result<(), CapabilityError> {
        self.slot.create()
    }

    /// Removes this backend's item if present. Dropping the backend does the
    /// same; no other item can be selected for removal.
    pub fn remove(&mut self) {
        self.slot.remove();
    }
}

struct AppKitDriver<'app> {
    application: &'app NSApplication,
    main_thread: MainThreadMarker,
}

impl StatusItemDriver for AppKitDriver<'_> {
    type Registration = Registration;

    fn insert(&self) -> Result<Registration, CapabilityError> {
        if !self.application.isRunning() {
            return Err(status_error(
                CapabilityErrorCode::TemporaryUnavailable,
                "The host AppKit application is not running",
            ));
        }
        let bar = NSStatusBar::systemStatusBar();
        let item = bar.statusItemWithLength(NSVariableStatusItemLength);
        Ok(Registration {
            bar,
            item,
            _main_thread: self.main_thread,
        })
    }

    fn configure(&self, registration: &Registration) -> Result<(), CapabilityError> {
        let button = registration.item.button(self.main_thread).ok_or_else(|| {
            status_error(
                CapabilityErrorCode::AdapterFailure,
                "AppKit did not provide a button for the new Glint status item",
            )
        })?;
        button.setTitle(&NSString::from_str("Glint"));
        Ok(())
    }
}

struct Registration {
    bar: Retained<NSStatusBar>,
    item: Retained<NSStatusItem>,
    _main_thread: MainThreadMarker,
}

impl Drop for Registration {
    fn drop(&mut self) {
        self.bar.removeStatusItem(&self.item);
    }
}
