//! COR-010 with injected signals: each one asks for the same stop, and the
//! process lives on to do it. Hosted machine only; nobody has ended a real
//! desktop session with it.
#![cfg(target_os = "linux")]

use std::sync::mpsc;
use std::time::Duration;

use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::low_level::raise;

#[test]
fn every_stop_signal_is_forwarded_and_none_ends_the_process() {
    let (sender, asked) = mpsc::channel();
    glint_linux::watch_session_end(move || sender.send(()).unwrap()).unwrap();
    for signal in [SIGTERM, SIGINT, SIGHUP, SIGTERM] {
        raise(signal).unwrap();
        asked
            .recv_timeout(Duration::from_secs(10))
            .unwrap_or_else(|_| panic!("signal {signal} was lost"));
    }
}
