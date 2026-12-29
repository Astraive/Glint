//! [`ShutdownSignal`]: one place every shutdown trigger converges (COR-002).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use crate::lifecycle::ShutdownReason;

#[derive(Debug, Default)]
struct Inner {
    reason: Mutex<Option<ShutdownReason>>,
    changed: Condvar,
}

/// A cloneable, thread-safe shutdown request. Any trigger (a `shutdown`
/// command, the control channel closing, a native session-end notification
/// forwarded by a host crate) calls [`trigger`](Self::trigger); the first
/// reason wins. [`Runtime::run_until`](crate::Runtime::run_until) waits on
/// it and then shuts down cleanly.
#[derive(Debug, Clone, Default)]
pub struct ShutdownSignal {
    inner: Arc<Inner>,
}

impl ShutdownSignal {
    /// A signal that has not fired.
    pub fn new() -> Self {
        Self::default()
    }

    /// Request shutdown. Returns `true` if this call fired the signal,
    /// `false` if it had already fired (the first reason is kept).
    pub fn trigger(&self, reason: ShutdownReason) -> bool {
        let mut slot = self
            .inner
            .reason
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if slot.is_some() {
            return false;
        }
        *slot = Some(reason);
        self.inner.changed.notify_all();
        true
    }

    /// The reason, if the signal has fired.
    pub fn reason(&self) -> Option<ShutdownReason> {
        self.inner
            .reason
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Block until the signal fires.
    pub fn wait(&self) -> ShutdownReason {
        let mut slot = self
            .inner
            .reason
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(reason) = slot.as_ref() {
                return reason.clone();
            }
            slot = self
                .inner
                .changed
                .wait(slot)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Block until the signal fires or `timeout` passes.
    pub fn wait_timeout(&self, timeout: Duration) -> Option<ShutdownReason> {
        let slot = self
            .inner
            .reason
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (slot, _) = self
            .inner
            .changed
            .wait_timeout_while(slot, timeout, |reason| reason.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        slot.clone()
    }
}

/// The user's emergency switches (SRF-005). A shortcut presses one from any thread;
/// the runtime closes every surface at the first press and opens them again at
/// the next. [`recover`](Self::recover) turns safe mode on instead (WIN-013).
/// Both act between two operations, so one that is running is finished first.
#[derive(Debug, Clone, Default)]
pub struct PanicSwitch {
    pressed: Arc<AtomicBool>,
    recover: Arc<AtomicBool>,
}

impl PanicSwitch {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// The shortcut was pressed.
    pub fn press(&self) {
        // Pressing again before the runtime could act asks for the same thing.
        self.pressed.store(true, Ordering::SeqCst);
    }

    /// The recovery shortcut was pressed: back to the default theme, with
    /// surfaces on.
    pub fn recover(&self) {
        self.recover.store(true, Ordering::SeqCst);
    }

    pub(crate) fn take_recover(&self) -> bool {
        self.recover.swap(false, Ordering::SeqCst)
    }

    pub(crate) fn take(&self) -> bool {
        self.pressed.swap(false, Ordering::SeqCst)
    }
}

/// Where a surface host reports renderers that died (RND-004), from any thread.
/// The runtime restarts the surface or enters safe mode, between two operations.
/// A report names the surface, not its renderer: a native host (WIN-004) must not
/// report a renderer again after its surface was opened anew.
#[derive(Debug, Clone, Default)]
pub struct CrashReports {
    surfaces: Arc<Mutex<Vec<String>>>,
}

impl CrashReports {
    /// The renderer of the surface with this ID ended or stopped answering.
    pub fn report(&self, surface: impl Into<String>) {
        self.lock().push(surface.into());
    }

    pub(crate) fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.lock())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<String>> {
        self.surfaces.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// How long a clean shutdown may take after the system asked for it. Windows
/// ends a console program about five seconds after it closed the console.
pub const SHUTDOWN_LIMIT: Duration = Duration::from_millis(4500);

/// The system's requests to stop (COR-010): Ctrl+C, a closed console, the end of
/// the session, a termination signal. All of them become one clean shutdown
/// with [`ShutdownReason::SessionEnding`], however often and from whichever
/// thread they come. When the shutdown is stuck, `force` runs after a limit; it
/// has to end the process. State is safe then too: every change is a committed
/// transaction, and the system releases the locks.
#[derive(Clone)]
pub struct StopRequests {
    signal: ShutdownSignal,
    /// Fires when the core has stopped.
    finished: ShutdownSignal,
    limit: Duration,
    asked: Arc<AtomicBool>,
    force: Arc<dyn Fn() + Send + Sync>,
}

impl std::fmt::Debug for StopRequests {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StopRequests")
            .field("signal", &self.signal)
            .field("finished", &self.finished)
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

impl StopRequests {
    /// Requests that fire `signal`, and `force` once `limit` has passed without
    /// [`finished`](Self::finished).
    pub fn new(
        signal: ShutdownSignal,
        limit: Duration,
        force: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self {
            signal,
            finished: ShutdownSignal::new(),
            limit,
            asked: Arc::default(),
            force: Arc::new(force),
        }
    }

    /// The system asks to stop. Returns at once; asking again changes nothing.
    pub fn request(&self) {
        if self.asked.swap(true, Ordering::SeqCst) {
            return;
        }
        self.signal.trigger(ShutdownReason::SessionEnding);
        let requests = self.clone();
        let watchdog = std::thread::Builder::new()
            .name("glint-shutdown-limit".to_owned())
            .spawn(move || {
                if !requests.wait_finished() {
                    (requests.force)();
                }
            });
        // Without a thread to spare the shutdown still runs, only unwatched.
        drop(watchdog);
    }

    /// The core has stopped and released everything.
    pub fn finished(&self) {
        self.finished.trigger(ShutdownReason::SessionEnding);
    }

    /// For a handler after whose return the system ends the process: waits until
    /// the core has [`finished`](Self::finished), at most for the limit. Returns
    /// whether it has.
    pub fn wait_finished(&self) -> bool {
        self.finished.wait_timeout(self.limit).is_some()
    }
}
