//! Repository-owned synthetic readings; no hardware, threads or timers.
use glint_events::*;
use std::{cell::RefCell, collections::BTreeMap, num::NonZeroUsize, rc::Rc};

type Log = Rc<RefCell<Vec<(Topic, bool)>>>;
type Starts = Rc<RefCell<BTreeMap<Topic, Activation>>>;
struct Probe {
    starts: Starts,
    log: Log,
    fail: Option<ProviderError>,
}
struct Lease(Topic, Log);
impl Drop for Lease {
    fn drop(&mut self) {
        self.1.borrow_mut().push((self.0, false));
    }
}
impl Provider for Probe {
    type Lease = Lease;
    fn start(&mut self, activation: Activation) -> Result<Self::Lease, ProviderError> {
        let topic = activation.topic();
        self.starts.borrow_mut().insert(topic, activation);
        if topic == Topic::Network
            && let Some(err) = self.fail
        {
            return Err(err);
        }
        self.log.borrow_mut().push((topic, true));
        Ok(Lease(topic, self.log.clone()))
    }
}
fn bus(cap: usize) -> (EventBus<Probe>, Log, Starts) {
    let starts = Starts::default();
    let log = Log::default();
    (
        EventBus::new(
            Probe {
                log: log.clone(),
                starts: starts.clone(),
                fail: None,
            },
            NonZeroUsize::new(cap).unwrap(),
        ),
        log,
        starts,
    )
}
fn emit(bus: &mut EventBus<Probe>, starts: &Starts, event: SystemEvent) -> Result<u64, BusError> {
    bus.publish(&starts.borrow()[&event.topic()], event)
}
fn volume(percent: u8) -> SystemEvent {
    SystemEvent::Volume(Volume::new(percent, false).unwrap())
}
fn net(online: bool) -> SystemEvent {
    SystemEvent::Network { online }
}
fn update(s: u64, event: SystemEvent) -> Option<Delivery> {
    Some(Delivery::Update(Update { sequence: s, event }))
}

#[test]
fn burst_keeps_latest_and_other_transitions_in_sequence_order() {
    let (mut b, _, starts) = bus(3);
    let (_, mut sub) = b.subscribe([Topic::Audio, Topic::Network]).unwrap();
    for i in 0..1000 {
        emit(&mut b, &starts, volume((i % 100) as u8)).unwrap();
    }
    emit(&mut b, &starts, net(false)).unwrap();
    emit(&mut b, &starts, volume(10)).unwrap();
    emit(&mut b, &starts, net(true)).unwrap();
    emit(&mut b, &starts, volume(93)).unwrap();
    assert_eq!(sub.try_next(), update(1001, net(false)));
    assert_eq!(sub.try_next(), update(1003, net(true)));
    assert_eq!(sub.try_next(), update(1004, volume(93)));
    assert_eq!(sub.try_next(), None);
}

#[test]
fn late_subscription_gets_filtered_snapshot_then_only_new_updates() {
    let (mut b, _, starts) = bus(4);
    let (first, _both) = b.subscribe([Topic::Audio, Topic::Network]).unwrap();
    assert_eq!(first.sequence, 0);
    assert!(first.values.is_empty());
    emit(&mut b, &starts, volume(12)).unwrap();
    emit(&mut b, &starts, net(true)).unwrap();
    let (late, mut audio) = b.subscribe([Topic::Audio]).unwrap();
    assert_eq!(late.sequence, 2);
    assert_eq!(late.values, vec![volume(12)]);
    emit(&mut b, &starts, net(false)).unwrap();
    emit(&mut b, &starts, volume(73)).unwrap();
    assert_eq!(audio.try_next(), update(4, volume(73)));
    assert_eq!(audio.try_next(), None);
}

#[test]
fn overflow_recovers_current_state_once_without_disturbing_fast_reader() {
    let (mut b, _, starts) = bus(1);
    let (_, mut slow) = b.subscribe([Topic::Network]).unwrap();
    let (_, mut fast) = b.subscribe([Topic::Network]).unwrap();
    for i in 1..=1000 {
        let event = net(i % 2 == 1);
        emit(&mut b, &starts, event).unwrap();
        assert_eq!(fast.try_next(), update(i, event));
    }
    assert_eq!(
        slow.try_next(),
        Some(Delivery::Resync(Snapshot {
            sequence: 1000,
            values: vec![net(false)]
        }))
    );
    assert_eq!(slow.try_next(), None);
    emit(&mut b, &starts, net(true)).unwrap();
    assert_eq!(slow.try_next(), update(1001, net(true)));
}

#[test]
fn leases_follow_only_relevant_subscriptions_and_restart_without_stale_values() {
    use Topic::*;
    let (mut b, log, starts) = bus(1);
    assert!(log.borrow().is_empty());
    let (_, a) = b.subscribe([Audio, Audio]).unwrap();
    let (_, both) = b.subscribe([Audio, Network]).unwrap();
    emit(&mut b, &starts, volume(90)).unwrap();
    drop(a);
    assert_eq!(*log.borrow(), vec![(Audio, true), (Network, true)]);
    let (_, n) = b.subscribe([Network]).unwrap();
    drop(both);
    assert_eq!(
        *log.borrow(),
        vec![(Audio, true), (Network, true), (Audio, false)]
    );
    assert_eq!(
        emit(&mut b, &starts, volume(1)),
        Err(BusError::Inactive(Audio))
    );
    let (restarted, a) = b.subscribe([Audio]).unwrap();
    assert!(restarted.values.is_empty());
    assert_eq!(restarted.sequence, 1);
    drop(n);
    drop(a);
    assert_eq!(
        *log.borrow(),
        vec![
            (Audio, true),
            (Network, true),
            (Audio, false),
            (Audio, true),
            (Network, false),
            (Audio, false)
        ]
    );
}

#[test]
fn partial_subscription_failure_rolls_back_and_preserves_error_kind() {
    use Topic::*;
    for kind in [
        ProviderError::Unsupported,
        ProviderError::PermissionDenied,
        ProviderError::Unavailable,
        ProviderError::Timeout,
        ProviderError::Failure,
    ] {
        let log = Log::default();
        let starts = Starts::default();
        let mut b = EventBus::new(
            Probe {
                log: log.clone(),
                starts: starts.clone(),
                fail: Some(kind),
            },
            NonZeroUsize::MIN,
        );
        assert!(
            matches!(b.subscribe([Audio,Network]), Err(BusError::Provider(Network,e)) if e==kind)
        );
        assert_eq!(*log.borrow(), vec![(Audio, true), (Audio, false)]);
        assert_eq!(
            emit(&mut b, &starts, volume(2)),
            Err(BusError::Inactive(Audio))
        );
        assert!(matches!(b.subscribe([]), Err(BusError::NoTopics)));
    }
    assert!(Volume::new(101, true).is_none());
    assert_eq!(Volume::new(100, true).unwrap().percent(), 100);
    assert!(Volume::new(0, true).unwrap().muted());
}

#[test]
fn delayed_observation_from_retired_lease_must_not_reach_new_subscriber() {
    let (mut bus, _, starts) = bus(1);
    let (_, first) = bus.subscribe([Topic::Audio]).unwrap();
    let retired = starts.borrow()[&Topic::Audio].clone();
    let delayed = |bus: &mut EventBus<Probe>| bus.publish(&retired, volume(88));
    drop(first);
    let (_, mut next) = bus.subscribe([Topic::Audio]).unwrap();
    assert_eq!(emit(&mut bus, &starts, volume(20)), Ok(1));
    assert_eq!(
        delayed(&mut bus),
        Err(BusError::InvalidActivation(Topic::Audio))
    );
    assert_eq!(next.try_next(), update(1, volume(20)));
    assert_eq!(next.try_next(), None);
    assert_eq!(
        bus.subscribe([Topic::Audio]).unwrap().0,
        Snapshot {
            sequence: 1,
            values: vec![volume(20)]
        }
    );
}

#[test]
fn active_token_is_rejected_by_other_bus_and_other_topic() {
    let (mut first, _, first_starts) = bus(2);
    let (mut other, _, other_starts) = bus(2);
    let (_, mut a) = first.subscribe([Topic::Audio, Topic::Network]).unwrap();
    let (_, mut b) = other.subscribe([Topic::Audio]).unwrap();
    let token = first_starts.borrow()[&Topic::Audio].clone();
    assert_eq!(
        first.publish(&token, net(true)),
        Err(BusError::InvalidActivation(Topic::Network))
    );
    assert_eq!(
        other.publish(&token, volume(34)),
        Err(BusError::InvalidActivation(Topic::Audio))
    );
    assert_eq!(a.try_next(), None);
    assert_eq!(b.try_next(), None);
    let snapshot = other.subscribe([Topic::Audio]).unwrap().0;
    assert_eq!(
        snapshot,
        Snapshot {
            sequence: 0,
            values: vec![]
        }
    );
    assert_eq!(first.publish(&token, volume(34)), Ok(1));
    assert_eq!(emit(&mut other, &other_starts, volume(90)), Ok(1));
}

#[test]
fn added_reading_types_have_topic_and_validate_bounds() {
    use glint_events::{Battery, Workspaces};

    assert_eq!(Battery::new(101, false), None);
    for (percent, charging) in [(0, false), (100, true)] {
        let battery = Battery::new(percent, charging).unwrap();
        assert_eq!(battery.percent(), percent);
        assert_eq!(battery.charging(), charging);
        assert_eq!(SystemEvent::Battery(battery).topic(), Topic::Battery);
    }

    assert_eq!(Workspaces::new(0, 0), None);
    assert_eq!(Workspaces::new(0, 3), None);
    assert_eq!(Workspaces::new(4, 3), None);
    for (active, count) in [(1, 1), (3, 3)] {
        let workspaces = Workspaces::new(active, count).unwrap();
        assert_eq!(workspaces.active(), active);
        assert_eq!(workspaces.count(), count);
        assert_eq!(
            SystemEvent::Workspaces(workspaces).topic(),
            Topic::Workspaces
        );
    }
    assert_eq!(
        SystemEvent::Clock { unix_seconds: -1 }.topic(),
        Topic::Clock
    );
}
