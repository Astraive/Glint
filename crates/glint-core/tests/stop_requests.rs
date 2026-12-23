//! COR-010: requests of the system to stop become one clean, bounded shutdown.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use glint_core::{
    RuntimeOptions, ShutdownReason, ShutdownSignal, StopRequests, headless_runtime,
    operation_channel,
};
use glint_storage::GlintPaths;

fn requests(signal: &ShutdownSignal, limit: Duration) -> (StopRequests, Arc<AtomicUsize>) {
    let forced = Arc::new(AtomicUsize::new(0));
    let count = forced.clone();
    let requests = StopRequests::new(signal.clone(), limit, move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    (requests, forced)
}

#[test]
fn many_requests_are_one_clean_session_end() {
    let home = tempfile::tempdir().unwrap();
    let paths = GlintPaths::under_root(home.path()).unwrap();
    let signal = ShutdownSignal::new();
    let limit = Duration::from_secs(20);
    let (requests, forced) = requests(&signal, limit);
    let (_operations, inbox) = operation_channel();

    let mut runtime = headless_runtime(RuntimeOptions::with_paths(paths.clone()));
    runtime.start().unwrap();
    // Ctrl+C, the console and the end of the session at once.
    let askers: Vec<_> = (0..8)
        .map(|_| {
            let requests = requests.clone();
            thread::spawn(move || {
                requests.request();
                requests.request();
                requests.wait_finished()
            })
        })
        .collect();
    let report = runtime.run_serving(&signal, &inbox).unwrap();
    assert_eq!(report.reason, ShutdownReason::SessionEnding);
    assert!(report.is_clean() && report.instance_released && report.flush.state_closed);
    requests.finished();
    for asker in askers {
        assert!(asker.join().unwrap());
    }
    assert_eq!(forced.load(Ordering::SeqCst), 0);

    // Nothing stale: the next core starts.
    let mut next = headless_runtime(RuntimeOptions::with_paths(paths));
    next.start().unwrap();
    next.shutdown(ShutdownReason::Requested).unwrap();
}

#[test]
fn a_stuck_shutdown_is_forced_once_after_the_limit() {
    let signal = ShutdownSignal::new();
    let (requests, forced) = requests(&signal, Duration::from_millis(200));
    let start = Instant::now();
    requests.request();
    requests.request();
    assert!(!requests.wait_finished());
    assert!(start.elapsed() >= Duration::from_millis(200));
    let deadline = start + Duration::from_secs(10);
    while forced.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    requests.request();
    thread::sleep(Duration::from_millis(50));
    assert_eq!(forced.load(Ordering::SeqCst), 1);
}
