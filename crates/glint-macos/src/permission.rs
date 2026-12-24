//! macOS permissions of the controls that need one (MAC-005).
//!
//! A control asks its [`PermissionGate`]. Without the permission it is
//! `permission-required`, which disables it, and the error says where the user
//! can allow it. macOS shows a question at most once per permission while
//! Glint runs, and only when somebody uses the control: looking at what is
//! available never asks.

use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

use glint_platform::{Availability, CapabilityError, CapabilityErrorCode};

#[cfg(target_os = "macos")]
mod native;
#[cfg(target_os = "macos")]
pub(crate) use native::MacosConsent;

/// A permission in System Settings, Privacy & Security.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Permission {
    /// Control System Events, the part of macOS that scripts talk to.
    Automation,
    /// Read and control other applications' windows.
    Accessibility,
}

impl Permission {
    /// The page's name in System Settings.
    pub const fn settings_page(self) -> &'static str {
        match self {
            Self::Automation => "Automation",
            Self::Accessibility => "Accessibility",
        }
    }
}

/// What the user decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Consent {
    /// Allowed.
    Granted,
    /// Refused. macOS does not ask again by itself.
    Denied,
    /// Not decided, or macOS does not tell the difference.
    Open,
}

/// Where decisions come from: macOS, or a test.
pub trait ConsentSource: Send + Sync {
    /// The decision so far. Never shows anything.
    fn state(&self, permission: Permission) -> Consent;
    /// Has macOS ask the user, who may answer later.
    fn ask(&self, permission: Permission) -> Consent;
}

/// Lets a control through when its permissions are granted.
pub struct PermissionGate {
    source: Box<dyn ConsentSource>,
    asked: Mutex<BTreeSet<Permission>>,
}

impl PermissionGate {
    /// A gate that has not asked yet.
    pub fn new(source: impl ConsentSource + 'static) -> Self {
        Self {
            source: Box::new(source),
            asked: Mutex::new(BTreeSet::new()),
        }
    }

    /// Whether a control that needs `permissions` works. Asks nobody.
    pub fn availability(&self, permissions: &[Permission]) -> Availability {
        let granted = permissions
            .iter()
            .all(|permission| self.source.state(*permission) == Consent::Granted);
        if granted {
            Availability::Supported
        } else {
            Availability::PermissionRequired
        }
    }

    /// Lets the control go on. A permission that is still open is asked for,
    /// once.
    ///
    /// # Errors
    ///
    /// `permission-required`, with the way to System Settings.
    pub fn enter(&self, permissions: &[Permission]) -> Result<(), CapabilityError> {
        for permission in permissions {
            let consent = match self.source.state(*permission) {
                Consent::Open if self.first_time(*permission) => self.source.ask(*permission),
                consent => consent,
            };
            if consent != Consent::Granted {
                let page = permission.settings_page();
                return Err(CapabilityError::new(
                    CapabilityErrorCode::PermissionRequired,
                    None,
                    format!(
                        "allow Glint in System Settings > Privacy & Security > {page}, then try again"
                    ),
                ));
            }
        }
        Ok(())
    }

    fn first_time(&self, permission: Permission) -> bool {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(permission)
    }
}
