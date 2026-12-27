//! The signals that end a session (COR-010), sent to this process and to
//! children of it.
#![cfg(unix)]

use std::io::{BufRead, BufReader};
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use glint_system::session_end::SessionEnd;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::low_level::raise;

const PATIENCE: &str = "GLINT_TEST_PATIENCE_MS";

/// A process that is told to end and does not, for the tests below.
#[test]
#[ignore = "runs in the children of the other tests"]
fn one_that_hangs() {
    let patience = std::env::var(PATIENCE).unwrap().parse().unwrap();
    let _watch = SessionEnd::watch(
        || {
            println!("told");
            loop {
                thread::park();
            }
        },
        Duration::from_millis(patience),
    )
    .unwrap();
    println!("ready");
    loop {
        thread::park();
    }
}

fn hanging(patience: Duration) -> (Child, impl FnMut(&str)) {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "one_that_hangs", "--nocapture"])
        .env(PATIENCE, patience.as_millis().to_string())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let wait_for = move |needle: &str| {
        let found = lines.by_ref().map_while(Result::ok);
        let mut found = found.filter(|line| line.contains(needle));
        assert!(found.next().is_some(), "no line with {needle:?}");
    };
    (child, wait_for)
}

fn signal(child: &Child, name: &str) {
    let sent = Command::new("kill")
        .args([&format!("-{name}"), &child.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
}

// One test, because the signals of a process reach every watch in it.
#[test]
fn each_signal_is_told_once_and_a_dropped_watch_hears_nothing() {
    for sent in [SIGTERM, SIGINT, SIGHUP] {
        let (told, heard) = mpsc::channel();
        let watch = SessionEnd::watch(
            move || {
                let _ = told.send(());
            },
            Duration::from_secs(60),
        )
        .unwrap();
        raise(sent).unwrap();
        heard.recv_timeout(Duration::from_secs(10)).unwrap();
        drop(watch);
        // The clean end took less than its time, so nothing forces it.
        assert!(heard.recv_timeout(Duration::from_millis(200)).is_err());
    }
}

#[test]
fn a_second_signal_ends_a_program_that_hangs() {
    let (mut child, mut wait_for) = hanging(Duration::from_secs(600));
    wait_for("ready");
    signal(&child, "TERM");
    wait_for("told");
    signal(&child, "INT");
    assert_eq!(child.wait().unwrap().signal(), Some(SIGINT));
}

#[test]
fn a_program_that_hangs_ends_when_its_time_is_up() {
    let (mut child, mut wait_for) = hanging(Duration::from_millis(500));
    wait_for("ready");
    let start = Instant::now();
    signal(&child, "TERM");
    wait_for("told");
    assert_eq!(child.wait().unwrap().signal(), Some(SIGTERM));
    assert!(start.elapsed() >= Duration::from_millis(500));
}
