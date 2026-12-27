//! The signals with which a session or a user ends a program (COR-010).

use std::io;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::iterator::{Handle, Signals};
use signal_hook::low_level::emulate_default_handler;

/// Watches for the end of the session until it is dropped.
#[derive(Debug)]
pub struct SessionEnd {
    signals: Handle,
}

impl SessionEnd {
    /// Calls `ending` at the first SIGTERM, SIGINT or SIGHUP (a terminal that
    /// closes). The program has `patience` to end by itself. A second signal, or
    /// the end of that time, ends it at once, as the signal would have without
    /// this. Its state survives that: every write is a transaction.
    ///
    /// # Errors
    ///
    /// When the system refuses the handlers or the threads.
    pub fn watch(ending: impl Fn() + Send + 'static, patience: Duration) -> io::Result<Self> {
        let mut signals = Signals::new([SIGTERM, SIGINT, SIGHUP])?;
        let handle = signals.handle();
        let (arrived, next) = mpsc::channel();
        let named = |name: &str| thread::Builder::new().name(name.to_owned());
        named("glint-signals").spawn(move || {
            for signal in signals.forever() {
                if arrived.send(signal).is_err() {
                    return;
                }
            }
        })?;
        named("glint-session-end").spawn(move || {
            // No sender: the watch was dropped.
            let Ok(first) = next.recv() else {
                return;
            };
            // Not on this thread, so that one that hangs cannot stop the rest.
            let told = thread::Builder::new().spawn(ending);
            let last = match next.recv_timeout(patience) {
                Ok(second) => second,
                Err(RecvTimeoutError::Timeout) => first,
                Err(RecvTimeoutError::Disconnected) => return drop(told),
            };
            let _ = emulate_default_handler(last);
        })?;
        Ok(Self { signals: handle })
    }
}

impl Drop for SessionEnd {
    fn drop(&mut self) {
        self.signals.close();
    }
}
