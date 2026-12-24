//! What macOS only does for scripts that the user allowed: sleep, shut down
//! and other applications' windows, through System Events. The scripts are
//! fixed; what varies is passed beside them.

use glint_platform::{Availability, CapabilityError, CapabilityErrorCode};
use glint_system::tool::Tool;
use serde::Deserialize;

use crate::permission::{ConsentSource, Permission, PermissionGate};

const POWER: &[Permission] = &[Permission::Automation];
const WINDOWS: &[Permission] = &[Permission::Automation, Permission::Accessibility];

const LIST: &str = "function run() {
  const found = Application('System Events').processes.whose({ backgroundOnly: false })();
  return JSON.stringify(found.map((process) => ({
    process: process.unixId(), application: process.name(), titles: process.windows.name(),
  })));
}";
const FOCUS: &str = "function run([id]) {
  const found = Application('System Events').processes.whose({ unixId: Number(id) });
  if (found.length === 0) throw new Error('gone');
  found[0].frontmost = true;
}";
const SLEEP: &str = "function run() { Application('System Events').sleep(); }";
const SHUT_DOWN: &str = "function run() { Application('System Events').shutDown(); }";

/// An application with its windows.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AppWindows {
    /// Its process.
    pub process: u32,
    /// Its name.
    pub application: String,
    /// The titles of its windows, front to back. A window can have none.
    pub titles: Vec<Option<String>>,
}

/// The controls that go through System Events.
pub struct SystemEvents {
    gate: PermissionGate,
    osascript: Tool,
}

impl SystemEvents {
    /// The controls, with the permissions of `consent` and `osascript` as the
    /// tool that runs scripts.
    pub fn new(consent: impl ConsentSource + 'static, osascript: Tool) -> Self {
        Self {
            gate: PermissionGate::new(consent),
            osascript,
        }
    }

    fn run(
        &self,
        permissions: &[Permission],
        script: &str,
        args: &[&str],
    ) -> Result<String, CapabilityError> {
        self.gate.enter(permissions)?;
        let mut line = vec!["-l", "JavaScript", "-e", script];
        line.extend(args);
        self.osascript.run(&line)
    }

    /// Whether [`sleep`](Self::sleep) and [`shut_down`](Self::shut_down) work.
    pub fn power_availability(&self) -> Availability {
        self.gate.availability(POWER)
    }

    /// Whether [`windows`](Self::windows) and [`focus`](Self::focus) work.
    pub fn windows_availability(&self) -> Availability {
        self.gate.availability(WINDOWS)
    }

    /// Puts the Mac to sleep.
    ///
    /// # Errors
    ///
    /// `permission-required` without Automation.
    pub fn sleep(&self) -> Result<(), CapabilityError> {
        self.run(POWER, SLEEP, &[]).map(drop)
    }

    /// Shuts the Mac down. Applications may still ask about unsaved work.
    ///
    /// # Errors
    ///
    /// `permission-required` without Automation.
    pub fn shut_down(&self) -> Result<(), CapabilityError> {
        self.run(POWER, SHUT_DOWN, &[]).map(drop)
    }

    /// The applications with windows.
    ///
    /// # Errors
    ///
    /// `permission-required` without Automation and Accessibility.
    pub fn windows(&self) -> Result<Vec<AppWindows>, CapabilityError> {
        let output = self.run(WINDOWS, LIST, &[])?;
        serde_json::from_str(output.trim()).map_err(|error| {
            CapabilityError::new(
                CapabilityErrorCode::AdapterFailure,
                None,
                format!("System Events gave no list: {error}"),
            )
        })
    }

    /// Brings an application to the front.
    ///
    /// # Errors
    ///
    /// `permission-required` without Automation and Accessibility, or
    /// `adapter-failure` when the application is gone.
    pub fn focus(&self, process: u32) -> Result<(), CapabilityError> {
        self.run(WINDOWS, FOCUS, &[&process.to_string()]).map(drop)
    }
}
