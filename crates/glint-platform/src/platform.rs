//! Which adapter speaks for the session Glint runs in (CAP-007).
//!
//! The app registers one factory per native adapter crate;
//! [`PlatformRegistry::select`] asks them in order. A session nobody takes gets
//! an adapter that says so for every capability, so there is always an answer
//! and never a silent gap. Hand the selected adapter to a
//! [`CapabilityService`](crate::CapabilityService): its snapshot is the
//! session's capability map, and each refresh updates it.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::capabilities::{Availability, Capability, UnavailableKind, UnavailableReason};
use crate::error::CapabilityError;
use crate::registry::REGISTRY;
use crate::service::CapabilityAdapter;

/// The session as an adapter may judge it: the operating system and the
/// desktop's environment variables. They are hints about identity, never proof
/// that something works.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlatformSession {
    os: String,
    variables: BTreeMap<String, String>,
}

impl PlatformSession {
    /// The only variables [`current`](Self::current) reads.
    pub const VARIABLES: [&'static str; 11] = [
        "DBUS_SESSION_BUS_ADDRESS",
        "DBUS_SYSTEM_BUS_ADDRESS",
        "DISPLAY",
        "HYPRLAND_INSTANCE_SIGNATURE",
        "NIRI_SOCKET",
        "SWAYSOCK",
        "WAYLAND_DISPLAY",
        "XDG_CURRENT_DESKTOP",
        "XDG_RUNTIME_DIR",
        "XDG_SESSION_DESKTOP",
        "XDG_SESSION_TYPE",
    ];

    /// The session of this process.
    pub fn current() -> Self {
        Self::VARIABLES
            .into_iter()
            .fold(
                Self::new(std::env::consts::OS),
                |session, name| match std::env::var(name) {
                    Ok(value) => session.with(name, value),
                    Err(_) => session,
                },
            )
    }

    /// A session on `os`, named as in [`std::env::consts::OS`].
    pub fn new(os: impl Into<String>) -> Self {
        Self {
            os: os.into(),
            variables: BTreeMap::new(),
        }
    }

    /// With one environment variable set.
    #[must_use]
    pub fn with(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.variables.insert(name.into(), value.into());
        self
    }

    /// The operating system, as in [`std::env::consts::OS`].
    pub fn os(&self) -> &str {
        &self.os
    }

    /// An environment variable of the session, if it is set.
    pub fn variable(&self, name: &str) -> Option<&str> {
        self.variables.get(name).map(String::as_str)
    }
}

/// A [`CapabilityAdapter`] that can be shared between threads.
pub trait PlatformAdapter: CapabilityAdapter + Send + Sync {}

impl<T: CapabilityAdapter + Send + Sync> PlatformAdapter for T {}

type Factory = Box<dyn Fn(&PlatformSession) -> Option<Arc<dyn PlatformAdapter>> + Send + Sync>;

/// The adapters Glint was built with.
#[derive(Default)]
pub struct PlatformRegistry {
    factories: Vec<Factory>,
}

impl PlatformRegistry {
    /// A registry without adapters.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an adapter crate. `factory` returns `None` for a session that is
    /// not its own; the first one that takes the session wins.
    #[must_use]
    pub fn with(
        mut self,
        factory: impl Fn(&PlatformSession) -> Option<Arc<dyn PlatformAdapter>> + Send + Sync + 'static,
    ) -> Self {
        self.factories.push(Box::new(factory));
        self
    }

    /// The adapter for `session`. When no factory takes it, an adapter called
    /// [`UNSUPPORTED_ADAPTER`] reports every capability as
    /// `unsupported-platform`.
    pub fn select(&self, session: &PlatformSession) -> Arc<dyn PlatformAdapter> {
        self.factories
            .iter()
            .find_map(|factory| factory(session))
            .unwrap_or_else(|| {
                Arc::new(Unsupported {
                    os: session.os.clone(),
                })
            })
    }
}

/// Name of the adapter for a session that no adapter crate takes.
pub const UNSUPPORTED_ADAPTER: &str = "unsupported";

struct Unsupported {
    os: String,
}

impl CapabilityAdapter for Unsupported {
    fn name(&self) -> &str {
        UNSUPPORTED_ADAPTER
    }

    fn discover(&self) -> Result<Vec<Capability>, CapabilityError> {
        let availability = Availability::Unavailable {
            reason: UnavailableReason::internal(
                UnavailableKind::UnsupportedPlatform,
                format!("Glint has no adapter for {}", self.os),
            ),
        };
        Ok(REGISTRY
            .iter()
            .map(|spec| Capability::new(spec.capability_id(), availability.clone(), spec.effect))
            .collect())
    }
}
