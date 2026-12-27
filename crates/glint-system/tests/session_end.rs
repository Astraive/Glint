//! The signals that end a session (COR-010), sent to this process.
//! `apps/daemon/tests/session_end.rs` sends them to the real core.
#![cfg(unix)]

use std::sync::mpsc;
use std::time::Duration;

use glint_system::session_end;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::low_level::raise;

#[test]
fn every_signal_is_told_and_ends_nothing_by_itself() {
    let (told, heard) = mpsc::channel();
    session_end::watch(move || {
        let _ = told.send(());
    })
    .unwrap();
    for sent in [SIGTERM, SIGINT, SIGHUP, SIGTERM] {
        raise(sent).unwrap();
        heard.recv_timeout(Duration::from_secs(10)).unwrap();
    }
}
