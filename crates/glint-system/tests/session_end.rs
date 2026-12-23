//! The signals that end a session (COR-010), sent to this process.
//! `apps/daemon/tests/session_end.rs` sends them to the real core.
#![cfg(unix)]

use std::sync::mpsc;
use std::time::Duration;

use glint_system::session_end::SessionEnd;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::low_level::raise;

// One test, because a signal reaches every watch in the process.
#[test]
fn every_signal_is_told_and_a_dropped_watch_hears_nothing() {
    let (told, heard) = mpsc::channel();
    let watch = SessionEnd::watch(move || {
        let _ = told.send(());
    })
    .unwrap();
    for sent in [SIGTERM, SIGINT, SIGHUP, SIGTERM] {
        raise(sent).unwrap();
        heard.recv_timeout(Duration::from_secs(10)).unwrap();
    }
    drop(watch);
    raise(SIGTERM).unwrap();
    // This process is still there, and nobody heard it.
    assert!(heard.recv_timeout(Duration::from_millis(500)).is_err());
}
