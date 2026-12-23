//! What this Mac reports about itself, and its applications (MAC-008).

mod audio;

use std::path::{Path, PathBuf};
use std::process::Child;
use std::thread::{self, JoinHandle};

use glint_events::{Battery, SystemEvent, Topic, Volume};
use glint_platform::{CapabilityError, CapabilityErrorCode};
use glint_system::native::{AudioBackend, Bell, Changed, SystemBackend, Watch, join};
use glint_system::tool::Tool;

use crate::power::{self, PowerStatus};

/// Applications are looked for this deep: `/Applications/Utilities/x.app`.
const DEPTH: usize = 2;

/// The providers of this Mac.
#[derive(Debug, Clone, Copy, Default)]
pub struct MacosSystem;

/// An installed application.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Application {
    /// The name without `.app`.
    pub name: String,
    /// Where it is.
    pub path: PathBuf,
}

fn failure(code: CapabilityErrorCode, message: impl Into<String>) -> CapabilityError {
    CapabilityError::new(code, None, message)
}

fn pmset() -> Tool {
    Tool::new("/usr/bin/pmset", Vec::new())
}

impl MacosSystem {
    fn power(&self) -> Result<PowerStatus, CapabilityError> {
        power::parse(&pmset().run(&["-g", "batt"])?)
    }

    /// Whether the Mac runs on mains power.
    ///
    /// # Errors
    ///
    /// When `pmset` does not say.
    pub fn on_mains(&self) -> Result<bool, CapabilityError> {
        Ok(self.power()?.on_mains)
    }

    /// The built-in battery.
    ///
    /// # Errors
    ///
    /// `hardware-unavailable` on a Mac without one.
    pub fn battery(&self) -> Result<Battery, CapabilityError> {
        self.power()?.battery.ok_or_else(|| {
            failure(
                CapabilityErrorCode::HardwareUnavailable,
                "this Mac has no battery",
            )
        })
    }

    /// The installed applications, by name.
    pub fn applications(&self) -> Vec<Application> {
        let mut found = Vec::new();
        let home = std::env::var_os("HOME").map(|home| Path::new(&home).join("Applications"));
        let shared = ["/Applications", "/System/Applications"].map(PathBuf::from);
        for directory in shared.into_iter().chain(home) {
            collect(&directory, DEPTH, &mut found);
        }
        found.sort();
        found
    }

    /// Starts an application of [`applications`](Self::applications), or brings
    /// it to the front.
    ///
    /// # Errors
    ///
    /// `invalid-state` when it is not installed, `adapter-failure` when macOS
    /// does not start it.
    pub fn launch(&self, path: &Path) -> Result<(), CapabilityError> {
        let known = self
            .applications()
            .into_iter()
            .find(|application| application.path == path)
            .ok_or_else(|| {
                failure(
                    CapabilityErrorCode::InvalidState,
                    "no such application is installed",
                )
            })?;
        let path = known.path.to_str().ok_or_else(|| {
            failure(
                CapabilityErrorCode::InvalidState,
                "the application's path is not Unicode",
            )
        })?;
        Tool::new("/usr/bin/open", Vec::new())
            .run(&["-a", path])
            .map(drop)
    }
}

fn collect(directory: &Path, depth: usize, found: &mut Vec<Application>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        if path.extension().is_some_and(|extension| extension == "app") {
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            found.push(Application {
                name: name.into_owned(),
                path,
            });
        } else if depth > 1 && path.is_dir() {
            collect(&path, depth - 1, found);
        }
    }
}

impl AudioBackend for MacosSystem {
    fn volume(&self) -> Result<Volume, CapabilityError> {
        audio::volume()
    }

    fn set_volume(
        &self,
        percent: Option<u8>,
        muted: Option<bool>,
    ) -> Result<Volume, CapabilityError> {
        audio::set_volume(percent, muted)
    }
}

impl SystemBackend for MacosSystem {
    fn read(&self, topic: Topic) -> Result<SystemEvent, CapabilityError> {
        match topic {
            Topic::Audio => audio::volume().map(SystemEvent::Volume),
            Topic::Battery => self.battery().map(SystemEvent::Battery),
            Topic::Clock | Topic::Network | Topic::Workspaces => Err(no_provider(topic)),
        }
    }

    fn watch(&self, topic: Topic, changed: Changed) -> Result<Watch, CapabilityError> {
        match topic {
            Topic::Audio => audio::watch(changed),
            Topic::Battery => watch_power(changed),
            Topic::Clock | Topic::Network | Topic::Workspaces => Err(no_provider(topic)),
        }
    }
}

fn no_provider(topic: Topic) -> CapabilityError {
    failure(
        CapabilityErrorCode::UnknownCapability,
        format!("this build has no macOS provider for {topic:?}"),
    )
}

/// `pmset -g pslog` prints whenever the power source or the battery changes.
struct PowerWatch {
    child: Child,
    worker: Option<JoinHandle<()>>,
    _bell: Bell,
}

fn watch_power(changed: Changed) -> Result<Watch, CapabilityError> {
    use std::io::Read;

    let bell = Bell::new(changed)?;
    let number = bell.number();
    let pmset = pmset();
    let mut child = pmset
        .command(&["-g", "pslog"])
        .spawn()
        .map_err(|error| pmset.start_error(&error))?;
    let mut output = child.stdout.take().expect("the output is piped");
    let worker = thread::Builder::new()
        .name("glint-power-watch".to_owned())
        .spawn(move || {
            let mut text = [0; 4096];
            // Ends with the tool.
            while output.read(&mut text).is_ok_and(|count| count > 0) {
                Bell::ring(number);
            }
        })
        .map_err(|error| failure(CapabilityErrorCode::AdapterFailure, error.to_string()))?;
    Ok(Box::new(PowerWatch {
        child,
        worker: Some(worker),
        _bell: bell,
    }))
}

impl Drop for PowerWatch {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        join(&mut self.worker);
    }
}
