//! The signals with which a session or a user ends a program (COR-010).

use std::io;
use std::thread;

use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::iterator::{Handle, Signals};

/// Watches for the end of the session until it is dropped.
#[derive(Debug)]
pub struct SessionEnd {
    signals: Handle,
}

impl SessionEnd {
    /// Calls `ending` at every SIGTERM, SIGINT and SIGHUP (a terminal that
    /// closes), on a thread and not inside a signal handler. The signals end
    /// nothing by themselves any more, not even after the watch is dropped, so
    /// `ending` has to.
    ///
    /// # Errors
    ///
    /// When the system refuses the handlers or the thread.
    pub fn watch(ending: impl Fn() + Send + 'static) -> io::Result<Self> {
        let mut signals = Signals::new([SIGTERM, SIGINT, SIGHUP])?;
        let handle = signals.handle();
        thread::Builder::new()
            .name("glint-signals".to_owned())
            .spawn(move || signals.forever().for_each(|_| ending()))?;
        Ok(Self { signals: handle })
    }
}

impl Drop for SessionEnd {
    fn drop(&mut self) {
        self.signals.close();
    }
}
