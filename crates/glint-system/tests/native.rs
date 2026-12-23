//! LNX-004, WIN-006, WIN-007: the provider over a native adapter, with a
//! synthetic backend. The adapters' own tests use the same provider.

use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use glint_events::{BusError, Delivery, EventBus, ProviderError, SystemEvent, Topic, Volume};
use glint_platform::{CapabilityError, CapabilityErrorCode};
use glint_system::native::{AudioBackend, Changed, NativeSystem, SystemBackend, Watch};

/// A volume that a test turns, or a device that it removes.
#[derive(Default)]
struct Machine {
    volume: Mutex<Option<Volume>>,
    watchers: Arc<Mutex<Vec<Changed>>>,
}

impl Machine {
    fn becomes(&self, volume: Option<Volume>) {
        *self.volume.lock().unwrap() = volume;
        for changed in self.watchers.lock().unwrap().iter() {
            changed();
        }
    }
}

struct Leave(Arc<Mutex<Vec<Changed>>>);

impl Drop for Leave {
    fn drop(&mut self) {
        self.0.lock().unwrap().clear();
    }
}

impl AudioBackend for Machine {
    fn volume(&self) -> Result<Volume, CapabilityError> {
        self.volume.lock().unwrap().ok_or_else(|| {
            CapabilityError::new(CapabilityErrorCode::HardwareUnavailable, None, "no device")
        })
    }
    fn set_volume(&self, _: Option<u8>, _: Option<bool>) -> Result<Volume, CapabilityError> {
        self.volume()
    }
}

impl SystemBackend for Machine {
    fn read(&self, topic: Topic) -> Result<SystemEvent, CapabilityError> {
        assert_eq!(topic, Topic::Audio);
        self.volume().map(SystemEvent::Volume)
    }
    fn watch(&self, _: Topic, changed: Changed) -> Result<Watch, CapabilityError> {
        self.watchers.lock().unwrap().push(changed);
        Ok(Box::new(Leave(self.watchers.clone())))
    }
}

#[test]
fn a_subscriber_gets_the_state_each_change_and_the_loss_of_the_device() {
    let machine = Arc::new(Machine::default());
    machine.becomes(Volume::new(30, false));
    let (provider, readings) = NativeSystem::new(machine.clone());
    let mut bus = EventBus::new(provider, NonZeroUsize::new(4).unwrap());

    let (snapshot, mut audio) = bus.subscribe([Topic::Audio]).unwrap();
    assert!(snapshot.values.is_empty());
    machine.becomes(Volume::new(55, true));
    for reading in readings.try_iter() {
        reading.publish(&mut bus).unwrap();
    }
    let Some(Delivery::Update(update)) = audio.try_next() else {
        panic!("no reading");
    };
    assert_eq!(
        update.event,
        SystemEvent::Volume(Volume::new(55, true).unwrap())
    );

    machine.becomes(None);
    let lost = readings.try_recv().unwrap().publish(&mut bus).unwrap_err();
    assert_eq!(lost.code(), CapabilityErrorCode::HardwareUnavailable);
    assert_eq!(audio.try_next(), None);

    // Nobody listens, nothing is watched, and a late reading goes nowhere.
    machine.becomes(Volume::new(10, false));
    let late = readings.try_recv().unwrap();
    drop(audio);
    late.publish(&mut bus).unwrap();
    assert!(machine.watchers.lock().unwrap().is_empty());
}

#[test]
fn a_missing_device_refuses_the_subscription_and_leaves_no_watch() {
    let machine = Arc::new(Machine::default());
    let (provider, readings) = NativeSystem::new(machine.clone());
    let mut bus = EventBus::new(provider, NonZeroUsize::MIN);
    assert_eq!(
        bus.subscribe([Topic::Audio]).err(),
        Some(BusError::Provider(Topic::Audio, ProviderError::Unavailable))
    );
    assert!(readings.try_recv().is_err());
    assert!(machine.watchers.lock().unwrap().is_empty());
}

/// The time needs no adapter, so every system has it; `Machine` would panic.
#[test]
fn a_clock_ticks_while_somebody_watches() {
    let (provider, readings) = NativeSystem::new(Arc::new(Machine::default()));
    let mut bus = EventBus::new(provider, NonZeroUsize::new(8).unwrap());
    let (_, clock) = bus.subscribe([Topic::Clock]).unwrap();
    let mut seconds = || {
        let reading = readings.recv_timeout(Duration::from_secs(30)).unwrap();
        match reading.result.unwrap() {
            SystemEvent::Clock { unix_seconds } => unix_seconds,
            other => panic!("{other:?}"),
        }
    };
    let first = seconds();
    assert!(first > 1_700_000_000, "{first}");
    assert!(seconds() > first);
    drop(clock);
    // What was on its way may still come, then nothing.
    while readings.recv_timeout(Duration::from_millis(1500)).is_ok() {}
}
