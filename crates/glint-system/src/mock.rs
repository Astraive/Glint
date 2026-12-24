//! Set up an offline fixture, subscribe, then advance observations explicitly.
//! Each fixture can be cloned and reused to start a new simulation at sequence 0.
//! No part of the fixture is read from the host or a theme package.
//!
//! ```
//! use std::num::NonZeroUsize;
//! use glint_events::{BusError, Delivery, ProviderError, SystemEvent, Topic, Update};
//! use glint_system::mock::{Fixture, MockSystem, Step};
//!
//! let fixture = Fixture::demo().with_start_error(Topic::Audio, ProviderError::PermissionDenied);
//! let mut mock = MockSystem::new(fixture, NonZeroUsize::MIN);
//! assert_eq!(mock.subscribe([Topic::Audio]).err(),
//!     Some(BusError::Provider(Topic::Audio, ProviderError::PermissionDenied)));
//! let (snapshot, mut clock) = mock.subscribe([Topic::Clock]).unwrap();
//! assert!(snapshot.values.is_empty());
//! assert_eq!(mock.step(), Ok(Step::Emitted(1)));
//! assert_eq!(clock.try_next(), Some(Delivery::Update(Update {
//!     sequence: 1, event: SystemEvent::Clock { unix_seconds: 1_700_000_000 },
//! })));
//! assert_eq!(mock.step(), Ok(Step::Skipped(Topic::Audio)));
//! ```

use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    num::NonZeroUsize,
    rc::{Rc, Weak},
};

use glint_events::{
    Activation, Battery, BusError, EventBus, Provider, ProviderError, Snapshot, Subscription,
    SystemEvent, Topic, Volume, Workspaces,
};

/// A script of normalized synthetic readings and optional provider start errors.
/// Topics without a configured error can start, even if the script has no reading
/// for them yet. Starting does not seed a sample.
#[derive(Clone, Debug)]
pub struct Fixture {
    readings: VecDeque<SystemEvent>,
    start_errors: BTreeMap<Topic, ProviderError>,
}

impl Fixture {
    pub fn new(readings: impl IntoIterator<Item = SystemEvent>) -> Self {
        Self {
            readings: readings.into_iter().collect(),
            start_errors: BTreeMap::new(),
        }
    }

    /// Two readings per topic but brightness, in a fixed order suitable for an offline demo.
    /// Fixture data is repository-authored and covered by the repository's MIT license.
    pub fn demo() -> Self {
        Self::new([
            SystemEvent::Clock {
                unix_seconds: 1_700_000_000,
            },
            SystemEvent::Volume(Volume::new(30, false).expect("valid fixture volume")),
            SystemEvent::Battery(Battery::new(80, false).expect("valid fixture battery level")),
            SystemEvent::Network { online: true },
            SystemEvent::Workspaces(Workspaces::new(1, 3).expect("valid fixture workspace")),
            SystemEvent::Network { online: false },
            SystemEvent::Battery(Battery::new(81, true).expect("valid fixture battery level")),
            SystemEvent::Clock {
                unix_seconds: 1_700_000_060,
            },
            SystemEvent::Workspaces(Workspaces::new(2, 3).expect("valid fixture workspace")),
            SystemEvent::Volume(Volume::new(30, true).expect("valid fixture volume")),
        ])
    }

    /// The readings, in order.
    pub fn readings(&self) -> impl Iterator<Item = SystemEvent> + '_ {
        self.readings.iter().copied()
    }

    /// Simulate a failed provider start (for example, denied or unavailable).
    /// The error applies to this topic only and replaces its previous setting.
    #[must_use]
    pub fn with_start_error(mut self, topic: Topic, error: ProviderError) -> Self {
        self.start_errors.insert(topic, error);
        self
    }
}

/// Outcome of advancing one scripted observation.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Step {
    /// Published to the bus at this sequence.
    Emitted(u64),
    /// Consumed while there was no live subscription for this topic.
    Skipped(Topic),
    /// No observations remain. The bus and its current snapshot are unchanged.
    Finished,
}

// The mock holds only weak references: the bus owns each lease through its
// readers, including the temporary interests in an in-progress subscription.
type ActiveLeases = Rc<RefCell<BTreeMap<Topic, Weak<Activation>>>>;

struct MockProvider {
    start_errors: BTreeMap<Topic, ProviderError>,
    active: ActiveLeases,
}

impl Provider for MockProvider {
    type Lease = Rc<Activation>;

    fn start(&mut self, activation: Activation) -> Result<Self::Lease, ProviderError> {
        let topic = activation.topic();
        if let Some(error) = self.start_errors.get(&topic) {
            return Err(*error);
        }
        let lease = Rc::new(activation);
        self.active
            .borrow_mut()
            .insert(topic, Rc::downgrade(&lease));
        Ok(lease)
    }
}

/// A real event-bus subscription holding leases for the requested mock topics.
pub type MockSubscription = Subscription<Rc<Activation>>;

/// Single-owner, read-only simulator for dev, preview and tests. Scripts depend
/// only on explicit steps, not on wall time, polling, the network or OS APIs.
pub struct MockSystem {
    bus: EventBus<MockProvider>,
    active: ActiveLeases,
    readings: VecDeque<SystemEvent>,
}

impl MockSystem {
    pub fn new(fixture: Fixture, queue_capacity: NonZeroUsize) -> Self {
        let active = ActiveLeases::default();
        let provider = MockProvider {
            start_errors: fixture.start_errors,
            active: active.clone(),
        };
        Self {
            bus: EventBus::new(provider, queue_capacity),
            active,
            readings: fixture.readings,
        }
    }

    /// Atomically observe these topics and get their last readings from their
    /// current activations. A denied or unavailable topic aborts the subscription,
    /// with no impact on other readers.
    pub fn subscribe(
        &mut self,
        topics: impl IntoIterator<Item = Topic>,
    ) -> Result<(Snapshot, MockSubscription), BusError> {
        self.bus.subscribe(topics)
    }

    /// Consume one observation, unless publication fails with a bus error.
    /// Unobserved steps are skipped without advancing the bus sequence.
    /// Restarting a retired topic clears its snapshot but never rewinds the script.
    pub fn step(&mut self) -> Result<Step, BusError> {
        let Some(&reading) = self.readings.front() else {
            return Ok(Step::Finished);
        };
        let topic = reading.topic();
        let lease = self.active.borrow().get(&topic).and_then(Weak::upgrade);
        let result = match lease {
            Some(lease) => Step::Emitted(self.bus.publish(&lease, reading)?),
            None => Step::Skipped(topic),
        };
        self.readings.pop_front();
        Ok(result)
    }
}
