//! Live system readings from a native adapter.
//!
//! An adapter implements [`SystemBackend`]. [`NativeSystem`] turns it into the
//! provider behind an [`EventBus`]: a subscribed topic is watched, everything
//! else is left alone. Watches wait for the system to report a change; nothing
//! polls.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use glint_events::{
    Activation, BusError, EventBus, Provider, ProviderError, SystemEvent, Topic, Volume,
    Workspaces,
};
use glint_platform::{CapabilityError, CapabilityErrorCode, ErrorCategory};

/// Called after a change, on a thread of the watch and never inside a callback
/// of the operating system, so it may read the new state at once.
pub type Changed = Arc<dyn Fn() + Send + Sync>;

/// An observation. Dropping it ends it.
pub type Watch = Box<dyn Send>;

/// Volume and mute state of the default output device.
pub trait AudioBackend {
    /// The state now.
    ///
    /// # Errors
    ///
    /// `hardware-unavailable` without an output device, `permission-required`
    /// when the system refuses, otherwise why it could not be read.
    fn volume(&self) -> Result<Volume, CapabilityError>;

    /// Changes what is given and returns what the system reports then.
    ///
    /// # Errors
    ///
    /// As [`volume`](Self::volume). A level above 100 is `invalid-state`.
    fn set_volume(
        &self,
        percent: Option<u8>,
        muted: Option<bool>,
    ) -> Result<Volume, CapabilityError>;
}

/// What one operating system reports about itself.
pub trait SystemBackend: AudioBackend + Send + Sync {
    /// The current reading of `topic`.
    ///
    /// # Errors
    ///
    /// Why there is none: a machine without a battery is
    /// `hardware-unavailable`, a stopped service `temporary-unavailable`.
    fn read(&self, topic: Topic) -> Result<SystemEvent, CapabilityError>;

    /// Calls `changed` whenever `topic` may have a new reading, including when
    /// its device or service goes away or comes back.
    ///
    /// # Errors
    ///
    /// Why it cannot be observed.
    fn watch(&self, topic: Topic, changed: Changed) -> Result<Watch, CapabilityError>;

    /// Goes to the workspace `index`, counted from 1, and returns what the
    /// system reports then.
    ///
    /// # Errors
    ///
    /// `unsupported-session` where Glint cannot switch workspaces, otherwise
    /// why it did not work.
    fn switch_workspace(&self, index: u32) -> Result<Workspaces, CapabilityError> {
        let _ = index;
        Err(CapabilityError::new(
            CapabilityErrorCode::UnsupportedSession,
            None,
            "Glint cannot switch workspaces in this session",
        ))
    }
}

/// One reading for the event loop that owns the bus.
#[derive(Debug)]
pub struct Reading {
    /// The start of the provider it belongs to.
    pub activation: Activation,
    /// The new state, or why there is none any more.
    pub result: Result<SystemEvent, CapabilityError>,
}

impl Reading {
    /// Publishes it. A reading of an observation that has ended meanwhile is
    /// dropped.
    ///
    /// # Errors
    ///
    /// The adapter's error when the topic has no reading any more. The bus has
    /// no event for that, so the host has to show it.
    pub fn publish<P: Provider>(self, bus: &mut EventBus<P>) -> Result<(), CapabilityError> {
        let event = self.result?;
        match bus.publish(&self.activation, event) {
            Ok(_) | Err(BusError::Inactive(_) | BusError::InvalidActivation(_)) => Ok(()),
            Err(error) => Err(CapabilityError::new(
                CapabilityErrorCode::AdapterFailure,
                None,
                format!("the reading could not be published: {error:?}"),
            )),
        }
    }
}

/// The provider of an [`EventBus`] over a native adapter.
pub struct NativeSystem {
    backend: Arc<dyn SystemBackend>,
    readings: Sender<Reading>,
}

impl NativeSystem {
    /// The provider, and the readings that the owner of the bus has to
    /// [publish](Reading::publish).
    pub fn new(backend: Arc<dyn SystemBackend>) -> (Self, Receiver<Reading>) {
        let (readings, receiver) = mpsc::channel();
        (Self { backend, readings }, receiver)
    }
}

impl Provider for NativeSystem {
    type Lease = Watch;

    fn start(&mut self, activation: Activation) -> Result<Watch, ProviderError> {
        let topic = activation.topic();
        if topic == Topic::Clock {
            return clock(activation, self.readings.clone());
        }
        let changed: Changed = {
            let (backend, readings) = (self.backend.clone(), self.readings.clone());
            let activation = activation.clone();
            Arc::new(move || {
                // The bus may be gone; then nobody wants the reading.
                let _ = readings.send(Reading {
                    activation: activation.clone(),
                    result: backend.read(topic),
                });
            })
        };
        // Watched before it is read, so that no change falls in between.
        let watch = self
            .backend
            .watch(topic, changed)
            .map_err(|error| provider_error(&error))?;
        let first = self
            .backend
            .read(topic)
            .map_err(|error| provider_error(&error))?;
        let _ = self.readings.send(Reading {
            activation,
            result: Ok(first),
        });
        Ok(watch)
    }
}

/// The time of day needs no adapter: one reading at the start of each second,
/// while somebody watches.
fn clock(activation: Activation, readings: Sender<Reading>) -> Result<Watch, ProviderError> {
    let read = move || {
        let since = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let _ = readings.send(Reading {
            activation: activation.clone(),
            result: Ok(SystemEvent::Clock {
                unix_seconds: i64::try_from(since.as_secs()).unwrap_or(i64::MAX),
            }),
        });
        Duration::from_secs(1) - Duration::from_nanos(since.subsec_nanos().into())
    };
    // The sender is the watch: dropping it ends the wait and the thread.
    let (watch, ended) = mpsc::channel::<()>();
    thread::Builder::new()
        .name("glint-clock".to_owned())
        .spawn(move || {
            let mut wait = read();
            while ended.recv_timeout(wait) == Err(mpsc::RecvTimeoutError::Timeout) {
                wait = read();
            }
        })
        .map_err(|_| ProviderError::Failure)?;
    Ok(Box::new(watch))
}

fn provider_error(error: &CapabilityError) -> ProviderError {
    match error.category() {
        ErrorCategory::Unsupported => ProviderError::Unsupported,
        ErrorCategory::Permission => ProviderError::PermissionDenied,
        ErrorCategory::Unavailable => ProviderError::Unavailable,
        ErrorCategory::Timeout => ProviderError::Timeout,
        _ => ProviderError::Failure,
    }
}

/// Who gets a callback of the operating system, by the number that the system
/// passes along. A callback that comes too late finds nobody, instead of
/// memory that is gone.
static BELLS: Mutex<BTreeMap<usize, Sender<()>>> = Mutex::new(BTreeMap::new());

/// Turns callbacks into calls of a [`Changed`] on a thread of its own.
pub struct Bell {
    number: usize,
    worker: Option<JoinHandle<()>>,
}

impl Bell {
    /// A bell that calls `changed` when it was rung.
    ///
    /// # Errors
    ///
    /// When its thread cannot start.
    pub fn new(changed: Changed) -> Result<Self, CapabilityError> {
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let (sender, rung) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("glint-system-watch".to_owned())
            .spawn(move || {
                while rung.recv().is_ok() {
                    // Several at once are one change.
                    while rung.try_recv().is_ok() {}
                    changed();
                }
            })
            .map_err(|error| {
                let code = CapabilityErrorCode::AdapterFailure;
                CapabilityError::new(code, None, error.to_string())
            })?;
        BELLS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(number, sender);
        Ok(Self {
            number,
            worker: Some(worker),
        })
    }

    /// The number to [`ring`](Self::ring): what the callback gets as its
    /// context. It is no pointer.
    pub fn number(&self) -> usize {
        self.number
    }

    /// Something changed. Does nothing once the bell is gone.
    pub fn ring(number: usize) {
        let bells = BELLS.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(sender) = bells.get(&number) {
            let _ = sender.send(());
        }
    }
}

impl Drop for Bell {
    fn drop(&mut self) {
        BELLS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.number);
        join(&mut self.worker);
    }
}

/// Waits for the thread of a watch, unless this is that thread: the last
/// reading may be what ends the watch.
pub fn join(worker: &mut Option<JoinHandle<()>>) {
    if let Some(worker) = worker.take()
        && worker.thread().id() != thread::current().id()
    {
        let _ = worker.join();
    }
}

/// The error for a level above 100 %.
///
/// # Errors
///
/// `invalid-state` for such a level.
pub fn check_percent(percent: Option<u8>) -> Result<(), CapabilityError> {
    match percent {
        Some(101..) => Err(CapabilityError::new(
            CapabilityErrorCode::InvalidState,
            None,
            "a volume is between 0 and 100 percent",
        )),
        _ => Ok(()),
    }
}
