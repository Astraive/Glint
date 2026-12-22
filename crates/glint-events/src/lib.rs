//! In-process, single-owner event bus. Native adapters enqueue readings onto
//! the owning event loop; the bus itself never polls, waits or touches an OS
//! API. Its sequence is not the independent IPC wire sequence.
#![forbid(unsafe_code)]

mod model;
pub use model::*;

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, VecDeque},
    num::NonZeroUsize,
    rc::{Rc, Weak},
};

struct Active<L> {
    _lease: L,
    activation: Activation,
    latest: Cell<Option<SystemEvent>>,
}

struct Mailbox {
    topics: BTreeSet<Topic>,
    pending: VecDeque<Update>,
    resync: bool,
}

impl Mailbox {
    fn enqueue(&mut self, update: Update, capacity: usize) {
        if self.resync || !self.topics.contains(&update.event.topic()) {
            return;
        }
        if let Some(key) = update.event.coalescing_key()
            && let Some(i) = self
                .pending
                .iter()
                .position(|old| old.event.coalescing_key() == Some(key))
        {
            // Append the replacement at its new sequence position.
            self.pending.remove(i);
        }
        if self.pending.len() == capacity {
            self.pending.clear();
            self.resync = true;
        } else {
            self.pending.push_back(update);
        }
    }
}

/// One owner serializes sample publication and subscription changes; no locks
/// or callbacks while delivering to readers. Each reader has its own bound.
pub struct EventBus<P: Provider> {
    provider: P,
    capacity: NonZeroUsize,
    sequence: Rc<Cell<u64>>,
    active: BTreeMap<Topic, Weak<Active<P::Lease>>>,
    readers: Vec<Weak<RefCell<Mailbox>>>,
}

impl<P: Provider> EventBus<P> {
    pub fn new(provider: P, capacity: NonZeroUsize) -> Self {
        Self {
            provider,
            capacity,
            sequence: Rc::default(),
            active: BTreeMap::new(),
            readers: Vec::new(),
        }
    }

    /// Atomically registers all requested topics and returns their current
    /// snapshot. Dropping the subscription immediately releases its interests.
    /// If any provider cannot start, new leases acquired here are dropped.
    pub fn subscribe(
        &mut self,
        topics: impl IntoIterator<Item = Topic>,
    ) -> Result<(Snapshot, Subscription<P::Lease>), BusError> {
        let topics: BTreeSet<_> = topics.into_iter().collect();
        if topics.is_empty() {
            return Err(BusError::NoTopics);
        }
        let mut streams = Vec::with_capacity(topics.len());
        for &topic in &topics {
            let stream = match self.active.get(&topic).and_then(Weak::upgrade) {
                Some(stream) => stream,
                None => {
                    let activation = Activation::new(topic);
                    let lease = self
                        .provider
                        .start(activation.clone())
                        .map_err(|e| BusError::Provider(topic, e))?;
                    let stream = Rc::new(Active {
                        _lease: lease,
                        activation,
                        latest: Cell::new(None),
                    });
                    self.active.insert(topic, Rc::downgrade(&stream));
                    stream
                }
            };
            streams.push(stream);
        }
        let mailbox = Rc::new(RefCell::new(Mailbox {
            topics,
            pending: VecDeque::new(),
            resync: false,
        }));
        self.readers.retain(|r| r.strong_count() != 0);
        self.readers.push(Rc::downgrade(&mailbox));
        let sub = Subscription {
            mailbox,
            streams,
            sequence: self.sequence.clone(),
        };
        Ok((sub.snapshot(), sub))
    }

    /// A sequence is consumed exactly once per accepted reading, regardless of
    /// the number of listeners or the number of earlier readings coalesced.
    pub fn publish(
        &mut self,
        activation: &Activation,
        event: SystemEvent,
    ) -> Result<u64, BusError> {
        let topic = event.topic();
        let stream = self
            .active
            .get(&topic)
            .and_then(Weak::upgrade)
            .ok_or(BusError::Inactive(topic))?;
        if !stream.activation.matches(activation) {
            return Err(BusError::InvalidActivation(topic));
        }
        let sequence = self
            .sequence
            .get()
            .checked_add(1)
            .ok_or(BusError::SequenceExhausted)?;
        stream.latest.set(Some(event));
        self.sequence.set(sequence);
        self.readers.retain(|r| {
            if let Some(reader) = r.upgrade() {
                reader
                    .borrow_mut()
                    .enqueue(Update { sequence, event }, self.capacity.get());
                true
            } else {
                false
            }
        });
        Ok(sequence)
    }
}

/// Owns shared provider leases. Dropping the last interested subscription
/// releases the provider and invalidates its last sample on restart.
pub struct Subscription<L> {
    mailbox: Rc<RefCell<Mailbox>>,
    streams: Vec<Rc<Active<L>>>,
    sequence: Rc<Cell<u64>>,
}

impl<L> Subscription<L> {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            sequence: self.sequence.get(),
            values: self.streams.iter().filter_map(|s| s.latest.get()).collect(),
        }
    }

    /// Non-blocking. Sequence gaps are expected for filtered or coalesced
    /// updates. A resync explicitly marks lost queue history.
    pub fn try_next(&mut self) -> Option<Delivery> {
        let mut mailbox = self.mailbox.borrow_mut();
        if std::mem::take(&mut mailbox.resync) {
            return Some(Delivery::Resync(self.snapshot()));
        }
        mailbox.pending.pop_front().map(Delivery::Update)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequence_exhaustion_preserves_last_snapshot_and_queue() {
        struct Synthetic(Option<Activation>);
        impl Provider for Synthetic {
            type Lease = ();
            fn start(&mut self, activation: Activation) -> Result<(), ProviderError> {
                self.0 = Some(activation);
                Ok(())
            }
        }
        let mut bus = EventBus::new(Synthetic(None), NonZeroUsize::MIN);
        bus.sequence.set(u64::MAX - 1);
        let (_, mut sub) = bus.subscribe([Topic::Network]).unwrap();
        let activation = bus.provider.0.clone().unwrap();
        let last = SystemEvent::Network { online: true };
        assert_eq!(bus.publish(&activation, last), Ok(u64::MAX));
        assert_eq!(
            bus.publish(&activation, SystemEvent::Network { online: false }),
            Err(BusError::SequenceExhausted)
        );
        assert_eq!(
            sub.try_next(),
            Some(Delivery::Update(Update {
                sequence: u64::MAX,
                event: last
            }))
        );
        assert_eq!(sub.try_next(), None);
        assert_eq!(
            bus.subscribe([Topic::Network]).unwrap().0,
            Snapshot {
                sequence: u64::MAX,
                values: vec![last]
            }
        );
    }
}
