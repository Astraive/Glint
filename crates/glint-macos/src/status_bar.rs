//! Ownership of one optional, Glint-created item. Not a shell surface.

use glint_platform::{CapabilityError, CapabilityErrorCode, registry};

use crate::capabilities::STATUS_ITEM_CAPABILITY;

#[cfg(target_os = "macos")]
mod appkit;
#[cfg(test)]
mod tests;

#[cfg(target_os = "macos")]
pub use appkit::StatusItemBackend;

trait StatusItemDriver {
    /// Owns the new registration; dropping it removes just that item.
    type Registration;

    fn insert(&self) -> Result<Self::Registration, CapabilityError>;
    fn configure(&self, item: &Self::Registration) -> Result<(), CapabilityError>;
}

struct StatusItemSlot<D: StatusItemDriver> {
    // Drop an active registration before dropping the driver.
    item: Option<D::Registration>,
    driver: D,
}

impl<D: StatusItemDriver> StatusItemSlot<D> {
    fn new(driver: D) -> Self {
        Self { item: None, driver }
    }

    fn create(&mut self) -> Result<(), CapabilityError> {
        if self.item.is_some() {
            return Err(status_error(
                CapabilityErrorCode::Conflict,
                "The Glint status item is already registered",
            ));
        }
        let item = self.driver.insert()?;
        // If setup fails, the still-local registration rolls back on drop.
        self.driver.configure(&item)?;
        self.item = Some(item);
        Ok(())
    }

    fn remove(&mut self) {
        drop(self.item.take());
    }
}

fn status_error(code: CapabilityErrorCode, message: &'static str) -> CapabilityError {
    let id = registry::lookup(STATUS_ITEM_CAPABILITY)
        .expect("status-item creation is a registered capability")
        .capability_id();
    CapabilityError::new(code, Some(id), message)
}
