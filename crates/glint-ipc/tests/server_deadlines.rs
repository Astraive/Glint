//! COR-009: what a client can hold on to. A stalled, silent or unread
//! connection is dropped after a deadline, and one client process gets only
//! part of the slots. Over the real transport of the OS running the tests.

#[path = "support/raw.rs"]
mod raw;
mod support;

use std::io::Write;
use std::process::Command;
use std::time::{Duration, Instant};

use glint_ipc::codec::{MAX_RESPONSE_BYTES, decode_server_frame, read_frame};
use glint_ipc::{
    Client, ClientFrame, ConnectionCounts, Delta, ErrorCategory, ErrorCode, GlintRequest,
    RawConnection, RequestEnvelope, ServerFrame, ServerOptions, WarningInfo,
};
use glint_storage::GlintPaths;
use raw::{parting_error, send, send_hello};
use support::Fixture;

/// The data root for `child_process_is_served`.
const CHILD_ENV: &str = "GLINT_IPC_TEST_ROOT";

/// The deadline under test; every other one is far longer than a test runs.
const SHORT: Duration = Duration::from_secs(1);
const LONG: Duration = Duration::from_secs(600);

fn options() -> ServerOptions {
    let mut options = ServerOptions::named("glint-test/0");
    options.read_timeout = LONG;
    options.idle_timeout = LONG;
    options.write_timeout = LONG;
    options
}

struct Server {
    fixture: Fixture,
    root: tempfile::TempDir,
}

fn server(options: ServerOptions) -> Server {
    slow_server(options, Duration::ZERO)
}

fn slow_server(options: ServerOptions, host_delay: Duration) -> Server {
    let root = tempfile::tempdir().unwrap();
    let paths = GlintPaths::under_root(root.path()).unwrap();
    Server {
        fixture: Fixture::new(paths, options, host_delay),
        root,
    }
}

impl Server {
    fn client(&self) -> Client {
        Client::connect(&self.fixture.paths).unwrap()
    }

    /// A connection that has completed the handshake.
    fn raw(&self) -> RawConnection {
        let mut raw = RawConnection::connect(&self.fixture.endpoint()).unwrap();
        send_hello(&mut raw);
        let welcome = read_frame(&mut raw, MAX_RESPONSE_BYTES).unwrap().unwrap();
        assert!(matches!(
            decode_server_frame(&welcome).unwrap(),
            ServerFrame::Welcome(_)
        ));
        raw
    }

    /// The counts, read by a client that is served normally.
    fn counts(&self) -> ConnectionCounts {
        counts(&mut self.client())
    }
}

fn counts(client: &mut Client) -> ConnectionCounts {
    client.status().unwrap().connections.unwrap()
}

#[test]
fn a_client_that_stalls_inside_a_frame_is_dropped() {
    let mut options = options();
    options.read_timeout = SHORT;
    let server = server(options);
    // Inside the length, and inside the body.
    for partial in [&[0, 0][..], &[0, 0, 0, 9, b'{'][..]] {
        let mut raw = server.raw();
        let stalled = Instant::now();
        raw.write_all(partial).unwrap();
        let error = parting_error(&mut raw);
        assert_eq!(error.code(), ErrorCode::Timeout);
        assert_eq!(error.category(), ErrorCategory::Timeout);
        // Not before the deadline (less a little for coarse timers).
        assert!(stalled.elapsed() >= SHORT * 9 / 10);
    }
    let counts = server.counts();
    assert_eq!(counts.timed_out, 2);
    assert_eq!(counts.refused_busy + counts.refused_client_limit, 0);
}

#[test]
fn a_byte_now_and_then_does_not_extend_the_deadline() {
    let mut options = options();
    options.read_timeout = SHORT;
    let server = server(options);
    let mut raw = server.raw();
    raw.write_all(&1000_u32.to_be_bytes()).unwrap();
    // The whole frame would take 50 s at this rate.
    let dropped = (0..1000).any(|_| {
        std::thread::sleep(Duration::from_millis(50));
        raw.write_all(b" ").is_err()
    });
    assert!(dropped);
    assert_eq!(parting_error(&mut raw).code(), ErrorCode::Timeout);
}

#[test]
fn a_client_that_never_sends_a_frame_is_dropped() {
    let mut before_handshake = options();
    before_handshake.read_timeout = SHORT;
    let server_a = server(before_handshake);
    let mut raw = RawConnection::connect(&server_a.fixture.endpoint()).unwrap();
    assert_eq!(parting_error(&mut raw).code(), ErrorCode::Timeout);
    assert_eq!(server_a.counts().timed_out, 1);

    let mut after_handshake = options();
    after_handshake.idle_timeout = SHORT;
    let server_b = server(after_handshake);
    let mut raw = server_b.raw();
    assert_eq!(parting_error(&mut raw).code(), ErrorCode::Timeout);
    assert_eq!(server_b.counts().timed_out, 1);
}

/// The handshake has one deadline from the connection on, whenever its first
/// byte arrives.
#[test]
fn a_late_first_byte_does_not_extend_the_handshake() {
    let mut options = options();
    options.read_timeout = SHORT * 4;
    let server = server(options);
    let connected = Instant::now();
    let mut raw = RawConnection::connect(&server.fixture.endpoint()).unwrap();
    std::thread::sleep(SHORT * 3);
    // Fails only when this machine overslept the deadline.
    let _ = raw.write_all(&[0]);
    assert_eq!(parting_error(&mut raw).code(), ErrorCode::Timeout);
    // A new deadline would have ended after 7 s.
    assert!(connected.elapsed() < SHORT * 13 / 2);
}

/// A subscriber whose stream nobody reads, not even to notice that it
/// lags, gives its slot back.
#[test]
fn a_subscriber_that_stops_reading_is_dropped() {
    let mut options = options();
    options.write_timeout = SHORT;
    options.max_connections = 2;
    let server = server(options);
    let mut raw = server.raw();
    send(
        &mut raw,
        &ClientFrame::Request(RequestEnvelope::new("r1", 1, GlintRequest::Subscribe)),
    );
    let mut watcher = server.client();
    let started = Instant::now();
    while counts(&mut watcher).timed_out == 0 {
        assert!(started.elapsed() < Duration::from_secs(60));
        server.fixture.hub.publish(Delta::Warning {
            warning: WarningInfo::new("test", "GLINT_TEST", "x".repeat(8 * 1024)),
        });
        std::thread::sleep(Duration::from_millis(5));
    }
    // Its slot is free a moment later, while its end is still open.
    let freed = (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(20));
        Client::connect(&server.fixture.paths).is_ok()
    });
    assert!(freed);
    drop(raw);
}

/// The deadlines are about the client: an operation may take longer.
#[test]
fn time_the_host_takes_is_not_held_against_the_client() {
    let mut options = options();
    options.idle_timeout = SHORT;
    options.write_timeout = SHORT;
    let server = slow_server(options, SHORT * 2);
    assert!(server.client().shutdown().unwrap());
    assert_eq!(server.counts().timed_out, 0);
}

#[test]
fn one_client_process_cannot_take_every_slot() {
    let mut options = options();
    options.max_connections = 3;
    options.max_connections_per_client = 2;
    let server = server(options);
    let mut first = server.client();
    let _second = server.client();
    let error = Client::connect(&server.fixture.paths).unwrap_err();
    assert_eq!(error.code(), ErrorCode::Busy);
    let refused = counts(&mut first);
    assert_eq!(refused.refused_client_limit, 1);
    assert_eq!(refused.refused_busy, 0);

    // Another process still gets the slot that is left.
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_process_is_served", "--nocapture"])
        .env(CHILD_ENV, server.root.path())
        .output()
        .unwrap();
    let output = String::from_utf8_lossy(&child.stdout);
    assert!(child.status.success(), "{output}");
    assert!(output.contains("child served"), "{output}");
}

/// The other process of `one_client_process_cannot_take_every_slot`; does
/// nothing when run on its own.
#[test]
fn child_process_is_served() {
    let Some(root) = std::env::var_os(CHILD_ENV) else {
        return;
    };
    let paths = GlintPaths::under_root(root).unwrap();
    Client::connect(&paths).unwrap().ping().unwrap();
    println!("child served");
}

#[test]
fn a_full_server_counts_whom_it_turns_away() {
    let mut options = options();
    options.max_connections = 1;
    let server = server(options);
    let mut only = server.client();
    let error = Client::connect(&server.fixture.paths).unwrap_err();
    assert_eq!(error.code(), ErrorCode::Busy);
    let counts = counts(&mut only);
    assert_eq!(counts.refused_busy, 1);
    assert_eq!(counts.refused_client_limit, 0);
}
