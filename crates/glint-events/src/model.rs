//! Normalized provider readings; transport and platform types stay outside this crate.

use std::sync::Arc;

/// A group of readings supplied by one shared provider.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub enum Topic {
    Audio,
    Battery,
    Brightness,
    Clock,
    Network,
    Workspaces,
}

/// Identifies one provider start in one bus. Carry a clone with each queued
/// observation; retaining a token does not keep its provider lease alive.
#[derive(Clone, Debug)]
pub struct Activation {
    topic: Topic,
    identity: Arc<()>,
}

impl Activation {
    pub(crate) fn new(topic: Topic) -> Self {
        Self {
            topic,
            identity: Arc::new(()),
        }
    }

    pub fn topic(&self) -> Topic {
        self.topic
    }

    pub(crate) fn matches(&self, other: &Self) -> bool {
        // A queued token keeps its own allocation alive, so its address cannot
        // be recycled while a delayed callback can still present it. No
        // generation counter to wrap, and no registry of expired identities.
        Arc::ptr_eq(&self.identity, &other.identity)
    }
}

/// Normalized volume in whole percent, with mute independent of volume.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Volume {
    percent: u8,
    muted: bool,
}

impl Volume {
    pub fn new(percent: u8, muted: bool) -> Option<Self> {
        (percent <= 100).then_some(Self { percent, muted })
    }

    pub fn percent(self) -> u8 {
        self.percent
    }
    pub fn muted(self) -> bool {
        self.muted
    }
}

/// Battery level in whole percent and whether it is charging.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Battery {
    percent: u8,
    charging: bool,
}

impl Battery {
    pub fn new(percent: u8, charging: bool) -> Option<Self> {
        (percent <= 100).then_some(Self { percent, charging })
    }

    pub fn percent(self) -> u8 {
        self.percent
    }

    pub fn charging(self) -> bool {
        self.charging
    }
}

/// Brightness of the display in whole percent.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Brightness {
    percent: u8,
}

impl Brightness {
    pub fn new(percent: u8) -> Option<Self> {
        (percent <= 100).then_some(Self { percent })
    }

    pub fn percent(self) -> u8 {
        self.percent
    }
}

/// Workspace ordinals are one-based within this snapshot, never native IDs.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Workspaces {
    active: u32,
    count: u32,
}

impl Workspaces {
    pub fn new(active: u32, count: u32) -> Option<Self> {
        (active > 0 && active <= count).then_some(Self { active, count })
    }

    pub fn active(self) -> u32 {
        self.active
    }

    pub fn count(self) -> u32 {
        self.count
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum SystemEvent {
    Volume(Volume),
    Battery(Battery),
    Brightness(Brightness),
    Clock { unix_seconds: i64 },
    Network { online: bool },
    Workspaces(Workspaces),
}

impl SystemEvent {
    pub fn topic(self) -> Topic {
        match self {
            Self::Volume(_) => Topic::Audio,
            Self::Battery(_) => Topic::Battery,
            Self::Brightness(_) => Topic::Brightness,
            Self::Clock { .. } => Topic::Clock,
            Self::Network { .. } => Topic::Network,
            Self::Workspaces(_) => Topic::Workspaces,
        }
    }

    // Only pending volume and brightness readings are replaceable. Other readings remain
    // ordered; they disappear only on an explicitly signalled resync.
    pub(crate) fn coalescing_key(self) -> Option<Topic> {
        match self {
            Self::Volume(_) => Some(Topic::Audio),
            Self::Brightness(_) => Some(Topic::Brightness),
            Self::Battery(_) | Self::Clock { .. } | Self::Network { .. } | Self::Workspaces(_) => {
                None
            }
        }
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Update {
    pub sequence: u64,
    pub event: SystemEvent,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Snapshot {
    /// Global watermark, including changes on topics outside this subscription.
    pub sequence: u64,
    /// Latest observed value per subscribed topic, in topic order. A missing
    /// value means this provider has not supplied a reading since starting.
    pub values: Vec<SystemEvent>,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub enum Delivery {
    Update(Update),
    /// Queue overflow: replace local state rather than applying a partial history.
    Resync(Snapshot),
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum ProviderError {
    Unsupported,
    PermissionDenied,
    Unavailable,
    Timeout,
    Failure,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum BusError {
    NoTopics,
    Provider(Topic, ProviderError),
    Inactive(Topic),
    /// Reading originates from a retired activation, another topic or another bus.
    InvalidActivation(Topic),
    SequenceExhausted,
}

/// Start observation, not control. Dropping a successful lease stops observation;
/// on error implementations must leave no active observation behind. Schedule
/// readings back onto the event loop that owns the bus, tagging each with the
/// activation from this start (not whichever activation is current at delivery).
pub trait Provider {
    type Lease;
    fn start(&mut self, activation: Activation) -> Result<Self::Lease, ProviderError>;
}
