//! MIT repository-authored in-memory fixtures modeled on Hyprland 0.51.0.
//! They substitute only connection I/O; no sockets, environment or compositor.

use super::{
    native::{Endpoint, Wire},
    *,
};
use glint_platform::CapabilityErrorCode as Code;
use std::{
    collections::VecDeque,
    io::{Cursor, Read},
    sync::{Arc, Mutex},
    time::Instant,
};

const MONITORS: &[u8] = br#"[{"id":7,"name":"TEST-1","activeWorkspace":{"id":3},"focused":true}]"#;
const WORKSPACES: &[u8] = br#"[{"id":3,"name":"fixture","monitorID":null}]"#;
const WINDOWS: &[u8] =
    br#"[{"address":"0xa1","workspace":{"id":3},"monitor":7,"title":"discard","pid":17}]"#;
const REPLACEMENT: &[u8] = br#"[{"address":"0xb2","workspace":{"id":3},"monitor":7}]"#;

enum Packet {
    Bytes(Cursor<Vec<u8>>),
    Idle,
}

struct Stream {
    expected_write: Option<&'static [u8]>,
    packets: VecDeque<Packet>,
}

impl Wire for Stream {
    fn send(&mut self, bytes: &[u8], _until: Instant) -> Result<(), CapabilityError> {
        // The event byte stream must never be written to.
        assert_eq!(Some(bytes), self.expected_write.take());
        Ok(())
    }

    fn receive(&mut self, bytes: &mut [u8], _until: Instant) -> Result<usize, CapabilityError> {
        assert!(
            self.expected_write.is_none(),
            "read before the fixed command"
        );
        match self.packets.pop_front() {
            Some(Packet::Bytes(mut packet)) => {
                let copied = packet.read(bytes).unwrap();
                if packet.position() < packet.get_ref().len() as u64 {
                    self.packets.push_front(Packet::Bytes(packet));
                }
                Ok(copied)
            }
            Some(Packet::Idle) => Err(failure(Code::Timeout)),
            None => Ok(0),
        }
    }
}

type Step = (Endpoint, Result<Stream, CapabilityError>);

fn failure(code: Code) -> CapabilityError {
    CapabilityError::new(code, None, "fixture outcome")
}

fn data(bytes: &[u8]) -> Packet {
    Packet::Bytes(Cursor::new(bytes.to_vec()))
}

fn command(request: &'static [u8], packets: Vec<Packet>) -> Step {
    (
        Endpoint::Command,
        Ok(Stream {
            expected_write: Some(request),
            packets: packets.into(),
        }),
    )
}

fn events(packets: Vec<Packet>) -> Step {
    (
        Endpoint::Events,
        Ok(Stream {
            expected_write: None,
            packets: packets.into(),
        }),
    )
}

fn snapshot(windows: &[u8]) -> [Step; 3] {
    [
        command(
            b"j/monitors",
            vec![data(&MONITORS[..8]), data(&MONITORS[8..])],
        ),
        command(b"j/workspaces", vec![data(WORKSPACES)]),
        command(b"j/clients", vec![data(windows)]),
    ]
}

fn provider(steps: impl IntoIterator<Item = Step>) -> (HyprlandProvider, impl FnOnce()) {
    let queued = Arc::new(Mutex::new(steps.into_iter().collect::<VecDeque<_>>()));
    let wire = queued.clone();
    // Synthetic constructor input; the test connector exclusively owns I/O.
    let mut provider = HyprlandProvider::new("/fictional-hypr-fixture").unwrap();
    provider.fixture = Some(Arc::new(move |endpoint| {
        let (expected, outcome) = wire.lock().unwrap().pop_front().expect("unexpected I/O");
        assert_eq!(endpoint, expected);
        outcome.map(|stream| Box::new(stream) as Box<dyn Wire>)
    }));
    (provider, move || assert!(queued.lock().unwrap().is_empty()))
}

#[test]
fn snapshot_executes_only_three_known_reads_and_exposes_minimal_state() {
    let (provider, consumed) = provider(snapshot(WINDOWS));
    let state = provider.snapshot().unwrap();
    assert_eq!(state.monitors[0].name, "TEST-1");
    assert!(state.monitors[0].focused);
    assert_eq!(state.monitors[0].active_workspace_id, 3);
    assert_eq!(state.workspaces[0].monitor_id, None);
    assert_eq!(state.windows[0].workspace_id, 3);
    assert_eq!(state.windows[0].address, "0xa1");
    assert!(!format!("{state:?}").contains("discard"));
    consumed();
}

#[test]
fn partial_events_survive_an_idle_poll_but_do_not_survive_a_disconnect() {
    let first = events(vec![
        data(b"focused"),
        Packet::Idle,
        data(b"mon>>TEST-1,fixture\nfutureevent>>ignore\nopenwindow>>a1,fixture,Test,a,b>>c\nwork"),
    ]);
    let second = events(vec![data(b"workspacev2>>3,fixture\n")]);
    let (provider, consumed) = provider(
        [first]
            .into_iter()
            .chain(snapshot(WINDOWS))
            .chain([second])
            .chain(snapshot(REPLACEMENT)),
    );
    let mut subscription = provider.subscribe().unwrap();
    match subscription.next_update().unwrap() {
        Some(HyprlandUpdate::Snapshot(s)) => assert_eq!(s.windows[0].address, "0xa1"),
        other => panic!("not an initial snapshot: {other:?}"),
    }
    assert_eq!(subscription.next_update().unwrap(), None);
    for expected in [HyprlandChange::Monitors, HyprlandChange::Windows] {
        assert_eq!(
            subscription.next_update().unwrap(),
            Some(HyprlandUpdate::Changed(expected))
        );
    }
    assert_eq!(
        subscription.next_update().unwrap_err().code(),
        Code::TemporaryUnavailable
    );
    match subscription.next_update().unwrap() {
        Some(HyprlandUpdate::Snapshot(s)) => assert_eq!(s.windows[0].address, "0xb2"),
        other => panic!("not a fresh replacement snapshot: {other:?}"),
    }
    assert_eq!(
        subscription.next_update().unwrap(),
        Some(HyprlandUpdate::Changed(HyprlandChange::Workspaces))
    );
    consumed();
}

#[test]
fn failed_reconnect_refresh_never_releases_that_streams_events() {
    let (provider, consumed) = provider(
        [events(vec![])]
            .into_iter()
            .chain(snapshot(WINDOWS))
            .chain([
                events(vec![data(b"workspace>>unreleased\n")]),
                command(b"j/monitors", vec![data(b"invalid response")]),
                events(vec![]),
            ])
            .chain(snapshot(REPLACEMENT)),
    );
    let mut subscription = provider.subscribe().unwrap();
    assert!(matches!(
        subscription.next_update().unwrap(),
        Some(HyprlandUpdate::Snapshot(_))
    ));
    assert_eq!(
        subscription.next_update().unwrap_err().code(),
        Code::TemporaryUnavailable
    );
    assert_eq!(
        subscription.next_update().unwrap_err().code(),
        Code::AdapterFailure
    );
    match subscription.next_update().unwrap() {
        Some(HyprlandUpdate::Snapshot(s)) => assert_eq!(s.windows[0].address, "0xb2"),
        other => panic!("not a fresh replacement snapshot: {other:?}"),
    }
    consumed();
}

#[test]
fn command_timeout_permission_and_unavailability_are_not_empty_successes() {
    for outcome in [Code::PermissionDenied, Code::TemporaryUnavailable] {
        let (provider, consumed) = provider([(Endpoint::Command, Err(failure(outcome)))]);
        assert_eq!(provider.snapshot().unwrap_err().code(), outcome);
        consumed();
    }
    let (provider, consumed) = provider([command(b"j/monitors", vec![data(b"["), Packet::Idle])]);
    assert_eq!(provider.snapshot().unwrap_err().code(), Code::Timeout);
    consumed();
}

#[test]
fn oversized_response_is_rejected_before_a_complete_snapshot() {
    let surplus = Packet::Bytes(Cursor::new(vec![b' '; 2 * 1024 * 1024 + 1]));
    let (provider, consumed) = provider([command(b"j/monitors", vec![data(b"[]"), surplus])]);
    let err = provider.snapshot().unwrap_err();
    assert_eq!(err.code(), Code::AdapterFailure);
    assert!(err.message().contains("exceeds the limit"));
    consumed();
}

#[test]
fn malformed_and_oversized_event_frames_produce_errors_not_changes() {
    for packet in [
        data(b"not-an-event\n"),
        Packet::Bytes(Cursor::new(vec![b'a'; 64 * 1024])),
    ] {
        let (provider, consumed) =
            provider([events(vec![packet])].into_iter().chain(snapshot(WINDOWS)));
        let mut subscription = provider.subscribe().unwrap();
        assert!(matches!(
            subscription.next_update().unwrap(),
            Some(HyprlandUpdate::Snapshot(_))
        ));
        assert_eq!(
            subscription.next_update().unwrap_err().code(),
            Code::AdapterFailure
        );
        consumed();
    }
}

#[test]
fn endpoint_must_be_an_explicit_absolute_non_traversing_instance_directory() {
    for path in ["", "/", "relative", "/tmp/../other"] {
        let Err(error) = HyprlandProvider::new(path) else {
            panic!("accepted an invalid endpoint selection");
        };
        assert_eq!(error.code(), Code::InvalidState);
    }
}
