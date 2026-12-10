//! Repository-owned synthetic readings, licensed under the repository MIT license.

use std::num::NonZeroUsize;

use glint_events::{
    Battery, BusError, Delivery, ProviderError, Snapshot, SystemEvent, Topic, Update, Volume,
    Workspaces,
};
use glint_system::mock::{Fixture, MockSystem, Step};

const CAPACITY: NonZeroUsize = NonZeroUsize::new(16).unwrap();
const ALL_TOPICS: [Topic; 5] = [
    Topic::Audio,
    Topic::Battery,
    Topic::Clock,
    Topic::Network,
    Topic::Workspaces,
];

fn audio(percent: u8, muted: bool) -> SystemEvent {
    SystemEvent::Volume(Volume::new(percent, muted).unwrap())
}

fn battery(percent: u8, charging: bool) -> SystemEvent {
    SystemEvent::Battery(Battery::new(percent, charging).unwrap())
}

fn clock(unix_seconds: i64) -> SystemEvent {
    SystemEvent::Clock { unix_seconds }
}

fn network(online: bool) -> SystemEvent {
    SystemEvent::Network { online }
}

fn workspaces(active: u32, count: u32) -> SystemEvent {
    SystemEvent::Workspaces(Workspaces::new(active, count).unwrap())
}

fn snapshot(sequence: u64, values: impl Into<Vec<SystemEvent>>) -> Snapshot {
    Snapshot {
        sequence,
        values: values.into(),
    }
}

fn update(sequence: u64, event: SystemEvent) -> Option<Delivery> {
    Some(Delivery::Update(Update { sequence, event }))
}

#[test]
fn demo_emits_ordered_transitions_and_late_join_gets_current_values() {
    let mut mock = MockSystem::new(Fixture::demo(), CAPACITY);
    let (initial, mut all) = mock.subscribe(ALL_TOPICS).unwrap();
    assert_eq!(initial, snapshot(0, []));
    assert_eq!(all.try_next(), None);

    // Drain as we step so the existing audio coalescing policy does not
    // conceal any scripted transition.
    let start = [
        clock(1_700_000_000),
        audio(30, false),
        battery(80, false),
        network(true),
        workspaces(1, 3),
    ];
    for (i, event) in start.into_iter().enumerate() {
        let sequence = i as u64 + 1;
        assert_eq!(mock.step(), Ok(Step::Emitted(sequence)));
        assert_eq!(all.try_next(), update(sequence, event));
        assert_eq!(all.try_next(), None);
    }

    let (at_join, mut late) = mock.subscribe([Topic::Network, Topic::Clock]).unwrap();
    assert_eq!(at_join, snapshot(5, [start[0], start[3]]));
    assert_eq!(late.try_next(), None);
    let end = [
        network(false),
        battery(81, true),
        clock(1_700_000_060),
        workspaces(2, 3),
        audio(30, true),
    ];
    for (i, event) in end.into_iter().enumerate() {
        let sequence = i as u64 + 6;
        assert_eq!(mock.step(), Ok(Step::Emitted(sequence)));
        assert_eq!(all.try_next(), update(sequence, event));
        let filtered = match event.topic() {
            Topic::Clock | Topic::Network => update(sequence, event),
            _ => None,
        };
        assert_eq!(late.try_next(), filtered);
    }
    assert_eq!(
        mock.subscribe(ALL_TOPICS).unwrap().0,
        snapshot(10, [end[4], end[1], end[2], end[0], end[3]])
    );
    assert_eq!(mock.step(), Ok(Step::Finished));
    assert_eq!(mock.step(), Ok(Step::Finished));
    assert_eq!(all.try_next(), None);
    assert_eq!(late.try_next(), None);
}

#[test]
fn every_topic_supports_and_distinguishes_denied_and_unavailable() {
    for event in [
        audio(0, true),
        battery(0, false),
        clock(0),
        network(false),
        workspaces(1, 1),
    ] {
        let topic = event.topic();
        let mut supported = MockSystem::new(Fixture::new([event]), CAPACITY);
        let (initial, mut reader) = supported.subscribe([topic]).unwrap();
        assert_eq!(initial, snapshot(0, []), "{topic:?}");
        assert_eq!(supported.step(), Ok(Step::Emitted(1)), "{topic:?}");
        assert_eq!(reader.try_next(), update(1, event), "{topic:?}");
        assert_eq!(
            supported.subscribe([topic]).unwrap().0,
            snapshot(1, [event]),
            "{topic:?}"
        );

        for error in [ProviderError::PermissionDenied, ProviderError::Unavailable] {
            let fixture = Fixture::new([event]).with_start_error(topic, error);
            let mut blocked = MockSystem::new(fixture, CAPACITY);
            let witness = if topic == Topic::Clock {
                Topic::Network
            } else {
                Topic::Clock
            };
            let (_, mut unaffected) = blocked.subscribe([witness]).unwrap();
            assert_eq!(
                blocked.subscribe([topic]).err(),
                Some(BusError::Provider(topic, error))
            );
            assert_eq!(blocked.step(), Ok(Step::Skipped(topic)));
            assert_eq!(unaffected.try_next(), None);
            assert_eq!(blocked.subscribe([witness]).unwrap().0, snapshot(0, []));
            assert_eq!(blocked.step(), Ok(Step::Finished));
        }
    }
}

#[test]
fn other_provider_error_families_are_not_collapsed() {
    for error in [
        ProviderError::Unsupported,
        ProviderError::Timeout,
        ProviderError::Failure,
    ] {
        let mut mock = MockSystem::new(
            Fixture::new([clock(1)]).with_start_error(Topic::Clock, error),
            CAPACITY,
        );
        assert_eq!(
            mock.subscribe([Topic::Clock]).err(),
            Some(BusError::Provider(Topic::Clock, error))
        );
        assert_eq!(mock.step(), Ok(Step::Skipped(Topic::Clock)));
    }
}

#[test]
fn failed_mixed_subscription_retires_partial_start_but_keeps_other_interests() {
    let fixture = Fixture::new([audio(20, false), clock(1), network(false)])
        .with_start_error(Topic::Network, ProviderError::PermissionDenied);
    let mut mock = MockSystem::new(fixture, CAPACITY);
    let (_, mut clock_reader) = mock.subscribe([Topic::Clock]).unwrap();
    assert_eq!(
        mock.subscribe([Topic::Network, Topic::Clock, Topic::Audio])
            .err(),
        Some(BusError::Provider(
            Topic::Network,
            ProviderError::PermissionDenied
        ))
    );
    assert_eq!(mock.step(), Ok(Step::Skipped(Topic::Audio)));
    assert_eq!(mock.subscribe([Topic::Audio]).unwrap().0, snapshot(0, []));
    assert_eq!(mock.step(), Ok(Step::Emitted(1)));
    assert_eq!(clock_reader.try_next(), update(1, clock(1)));
    assert_eq!(mock.step(), Ok(Step::Skipped(Topic::Network)));
    assert_eq!(clock_reader.try_next(), None);
}

#[test]
fn last_reader_retires_lease_restart_does_not_replay_and_fresh_fixture_resets() {
    let fixture = Fixture::new([clock(1), clock(2), clock(3), clock(4)]);
    let mut mock = MockSystem::new(fixture.clone(), CAPACITY);
    let (_, one) = mock.subscribe([Topic::Clock]).unwrap();
    let (_, mut two) = mock.subscribe([Topic::Clock]).unwrap();
    assert_eq!(mock.step(), Ok(Step::Emitted(1)));
    assert_eq!(two.try_next(), update(1, clock(1)));
    drop(one);
    assert_eq!(mock.step(), Ok(Step::Emitted(2)));
    assert_eq!(two.try_next(), update(2, clock(2)));
    drop(two);

    assert_eq!(mock.step(), Ok(Step::Skipped(Topic::Clock)));
    let (after_restart, mut restarted) = mock.subscribe([Topic::Clock]).unwrap();
    assert_eq!(after_restart, snapshot(2, []));
    assert_eq!(restarted.try_next(), None);
    assert_eq!(mock.step(), Ok(Step::Emitted(3)));
    assert_eq!(restarted.try_next(), update(3, clock(4)));
    assert_eq!(mock.step(), Ok(Step::Finished));

    let mut reset = MockSystem::new(fixture, CAPACITY);
    let (fresh, mut reader) = reset.subscribe([Topic::Clock]).unwrap();
    assert_eq!(fresh, snapshot(0, []));
    assert_eq!(reset.step(), Ok(Step::Emitted(1)));
    assert_eq!(reader.try_next(), update(1, clock(1)));
    assert_eq!(
        mock.subscribe([Topic::Clock]).unwrap().0,
        snapshot(3, [clock(4)])
    );
    assert_eq!(restarted.try_next(), None);
}

#[test]
fn script_uses_real_queue_coalescing_and_snapshot_resync() {
    let mut mock = MockSystem::new(
        Fixture::new([audio(5, false), audio(6, true), battery(7, false)]),
        NonZeroUsize::MIN,
    );
    let (_, mut slow) = mock.subscribe([Topic::Audio, Topic::Battery]).unwrap();
    let (_, mut audio_only) = mock.subscribe([Topic::Audio]).unwrap();
    assert_eq!(mock.step(), Ok(Step::Emitted(1)));
    assert_eq!(mock.step(), Ok(Step::Emitted(2)));
    assert_eq!(mock.step(), Ok(Step::Emitted(3)));
    assert_eq!(audio_only.try_next(), update(2, audio(6, true)));
    assert_eq!(audio_only.try_next(), None);
    assert_eq!(
        slow.try_next(),
        Some(Delivery::Resync(snapshot(
            3,
            [audio(6, true), battery(7, false)]
        )))
    );
    assert_eq!(slow.try_next(), None);
}
