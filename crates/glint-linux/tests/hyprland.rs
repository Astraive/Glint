//! Repository-authored MIT synthetic fixtures; no live compositor, environment,
//! or user/session observations. Shapes model the published Hyprland 0.51.0
//! wire contract; this is not a native compatibility test.

#![cfg(target_os = "linux")]

use std::{
    io::{Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use glint_linux::hyprland::{HyprlandChange, HyprlandProvider, HyprlandUpdate};
use glint_platform::CapabilityErrorCode;

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let path = PathBuf::from(format!(
                "/tmp/glint-hypr-fixture-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let mut dir = std::fs::DirBuilder::new();
            std::os::unix::fs::DirBuilderExt::mode(&mut dir, 0o700);
            match dir.create(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("fixture directory: {error}"),
            }
        }
    }

    fn provider(&self) -> HyprlandProvider {
        HyprlandProvider::new(&self.0).unwrap()
    }

    fn listen(&self, socket: &str) -> UnixListener {
        UnixListener::bind(self.0.join(socket)).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn expect_request(stream: &mut UnixStream, expected: &[u8]) {
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut received = vec![0; expected.len()];
    stream.read_exact(&mut received).unwrap();
    assert_eq!(received, expected);
}

fn command_server(
    listener: UnixListener,
    replies: Vec<(&'static [u8], &'static [u8])>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        for (expected, reply) in replies {
            let (mut stream, _) = listener.accept().unwrap();
            expect_request(&mut stream, expected);
            // A response need not be one read or end with a newline.
            let mid = reply.len() / 2;
            stream.write_all(&reply[..mid]).unwrap();
            stream.write_all(&reply[mid..]).unwrap();
        }
    })
}

const MONITORS: &[u8] =
    br#"[{"id":7,"name":"TEST-1","activeWorkspace":{"id":3},"focused":true,"serial":"discard"}]"#;
const WORKSPACES: &[u8] =
    br#"[{"id":3,"name":"fixture","monitorID":7,"lastwindowtitle":"discard"}]"#;
const WINDOWS: &[u8] =
    br#"[{"address":"0xa1","workspace":{"id":3},"monitor":7,"title":"discard","pid":123}]"#;
const NEW_WINDOWS: &[u8] = br#"[{"address":"0xb2","workspace":{"id":3},"monitor":7}]"#;
const CMDS: [&[u8]; 3] = [b"j/monitors", b"j/workspaces", b"j/clients"];

fn replies(windows: &'static [u8]) -> Vec<(&'static [u8], &'static [u8])> {
    CMDS.into_iter()
        .zip([MONITORS, WORKSPACES, windows])
        .collect()
}

#[test]
fn snapshot_uses_fixed_json_queries_and_maps_only_the_read_model() {
    let fixture = Fixture::new();
    let command = command_server(fixture.listen(".socket.sock"), replies(WINDOWS));
    let snapshot = fixture.provider().snapshot().unwrap();
    assert_eq!(snapshot.monitors[0].name, "TEST-1");
    assert!(snapshot.monitors[0].focused);
    assert_eq!(snapshot.monitors[0].active_workspace_id, 3);
    assert_eq!(snapshot.workspaces[0].monitor_id, Some(7));
    assert_eq!(snapshot.windows[0].address, "0xa1");
    assert_eq!(snapshot.windows[0].workspace_id, 3);
    assert!(!format!("{snapshot:?}").contains("discard"));
    command.join().unwrap();
}

#[test]
fn reconnect_resnapshots_before_any_event_on_the_replacement_stream() {
    let fixture = Fixture::new();
    let mut all_replies = replies(WINDOWS);
    all_replies.extend(replies(NEW_WINDOWS));
    let command = command_server(fixture.listen(".socket.sock"), all_replies);
    let events = fixture.listen(".socket2.sock");
    let (first_chunk, wait_for_chunk) = mpsc::channel();
    let write_events = thread::spawn(move || {
        let (mut stream, _) = events.accept().unwrap();
        stream.write_all(b"focused").unwrap();
        first_chunk.send(()).unwrap();
        stream
            .write_all(b"mon>>TEST-1,fixture\nexamplefuture>>ignored\nopenwindow>>a1,fixture,Test,a,b>>c\nwork")
            .unwrap();
        drop(stream); // Retired stream's partial frame must not prefix the next stream.
        let (mut stream, _) = events.accept().unwrap();
        stream.write_all(b"workspacev2>>3,fixture\n").unwrap();
    });

    let provider = fixture.provider();
    let mut subscription = provider.subscribe().unwrap();
    wait_for_chunk.recv_timeout(Duration::from_secs(2)).unwrap();
    match subscription.next_update().unwrap() {
        Some(HyprlandUpdate::Snapshot(s)) => assert_eq!(s.windows[0].address, "0xa1"),
        other => panic!("expected first snapshot, got {other:?}"),
    }
    assert_eq!(
        subscription.next_update().unwrap(),
        Some(HyprlandUpdate::Changed(HyprlandChange::Monitors))
    );
    assert_eq!(
        subscription.next_update().unwrap(),
        Some(HyprlandUpdate::Changed(HyprlandChange::Windows))
    );
    assert_eq!(
        subscription.next_update().unwrap_err().code(),
        CapabilityErrorCode::TemporaryUnavailable
    );
    match subscription.next_update().unwrap() {
        Some(HyprlandUpdate::Snapshot(s)) => assert_eq!(s.windows[0].address, "0xb2"),
        other => panic!("expected replacement snapshot before event, got {other:?}"),
    }
    assert_eq!(
        subscription.next_update().unwrap(),
        Some(HyprlandUpdate::Changed(HyprlandChange::Workspaces))
    );
    command.join().unwrap();
    write_events.join().unwrap();
}

#[test]
fn failed_resnapshot_does_not_publish_the_replacement_streams_events() {
    let fixture = Fixture::new();
    let mut all_replies = replies(WINDOWS);
    all_replies.push((CMDS[0], b"not a JSON response"));
    let command = command_server(fixture.listen(".socket.sock"), all_replies);
    let events = fixture.listen(".socket2.sock");
    let write_events = thread::spawn(move || {
        let (stream, _) = events.accept().unwrap();
        drop(stream);
        let (mut stream, _) = events.accept().unwrap();
        let _ = stream.write_all(b"workspace>>3\n");
    });
    let mut subscription = fixture.provider().subscribe().unwrap();
    assert!(matches!(
        subscription.next_update().unwrap(),
        Some(HyprlandUpdate::Snapshot(_))
    ));
    assert_eq!(
        subscription.next_update().unwrap_err().code(),
        CapabilityErrorCode::TemporaryUnavailable
    );
    assert_eq!(
        subscription.next_update().unwrap_err().code(),
        CapabilityErrorCode::AdapterFailure
    );
    command.join().unwrap();
    write_events.join().unwrap();
}

#[test]
fn maps_absent_transport_and_invalid_explicit_directory_without_fallback() {
    let fixture = Fixture::new();
    assert_eq!(
        fixture.provider().snapshot().unwrap_err().code(),
        CapabilityErrorCode::TemporaryUnavailable
    );
    for path in [Path::new("relative"), Path::new("/tmp/../other")] {
        let Err(error) = HyprlandProvider::new(path) else {
            panic!("accepted an invalid endpoint selection")
        };
        assert_eq!(error.code(), CapabilityErrorCode::InvalidState);
    }
}

#[test]
fn stalled_command_is_a_timeout_not_an_empty_snapshot() {
    let fixture = Fixture::new();
    let listener = fixture.listen(".socket.sock");
    let (done, wait) = mpsc::channel();
    let command = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        expect_request(&mut stream, CMDS[0]);
        stream.write_all(b"[").unwrap();
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
    });
    let result = fixture.provider().snapshot();
    done.send(()).unwrap();
    command.join().unwrap();
    assert_eq!(result.unwrap_err().code(), CapabilityErrorCode::Timeout);
}

#[test]
fn oversized_event_fails_instead_of_becoming_an_invalidation() {
    let fixture = Fixture::new();
    let command = command_server(fixture.listen(".socket.sock"), replies(WINDOWS));
    let events = fixture.listen(".socket2.sock");
    let write_events = thread::spawn(move || {
        let (mut stream, _) = events.accept().unwrap();
        let _ = stream.write_all(b"workspace>>");
        let _ = stream.write_all(&vec![b'a'; 64 * 1024]);
    });
    let mut subscription = fixture.provider().subscribe().unwrap();
    assert!(matches!(
        subscription.next_update().unwrap(),
        Some(HyprlandUpdate::Snapshot(_))
    ));
    assert_eq!(
        subscription.next_update().unwrap_err().code(),
        CapabilityErrorCode::AdapterFailure
    );
    command.join().unwrap();
    write_events.join().unwrap();
}
