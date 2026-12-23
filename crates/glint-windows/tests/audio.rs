//! WIN-006 on the real session: changes and puts back the volume when there is
//! an output device. A hosted machine has none and proves only that.
#![cfg(windows)]

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use glint_events::{BusError, EventBus, ProviderError, SystemEvent, Topic, Volume};
use glint_platform::CapabilityErrorCode;
use glint_system::native::{AudioBackend, NativeSystem, Reading};
use glint_windows::WindowsSystem;

struct PutBack(Volume);

impl Drop for PutBack {
    fn drop(&mut self) {
        let _ = WindowsSystem.set_volume(Some(self.0.percent()), Some(self.0.muted()));
    }
}

fn wait(readings: &Receiver<Reading>, seconds: u64, wanted: impl Fn(&Reading) -> bool) -> Reading {
    loop {
        let reading = readings
            .recv_timeout(Duration::from_secs(seconds))
            .expect("no such event");
        println!("event: {:?}", reading.result);
        if wanted(&reading) {
            return reading;
        }
    }
}

#[test]
fn a_volume_change_is_an_event_and_no_device_is_unavailable() {
    let (provider, readings) = NativeSystem::new(Arc::new(WindowsSystem));
    let mut bus = EventBus::new(provider, NonZeroUsize::new(16).unwrap());
    let before = match WindowsSystem.volume() {
        Ok(volume) => volume,
        Err(error) => {
            println!("no output device here, so no volume was changed: {error}");
            assert_eq!(error.code(), CapabilityErrorCode::HardwareUnavailable);
            assert_eq!(
                WindowsSystem.set_volume(Some(10), None).unwrap_err().code(),
                CapabilityErrorCode::HardwareUnavailable
            );
            assert_eq!(
                bus.subscribe([Topic::Audio]).err(),
                Some(BusError::Provider(Topic::Audio, ProviderError::Unavailable))
            );
            return;
        }
    };
    println!("volume before: {before:?}");
    let _put_back = PutBack(before);
    let (_, subscription) = bus.subscribe([Topic::Audio]).unwrap();
    let wanted = if before.percent() > 50 { 30 } else { 60 };
    let now = WindowsSystem
        .set_volume(Some(wanted), Some(!before.muted()))
        .unwrap();
    assert_eq!((now.percent(), now.muted()), (wanted, !before.muted()));
    let event = wait(
        &readings,
        10,
        |reading| matches!(reading.result, Ok(SystemEvent::Volume(volume)) if volume == now),
    );
    event.publish(&mut bus).unwrap();
    drop(subscription);
}

#[test]
fn a_level_above_100_is_refused() {
    let error = WindowsSystem.set_volume(Some(101), None).unwrap_err();
    assert_eq!(error.code(), CapabilityErrorCode::InvalidState);
}

/// For a person: `cargo test -p glint-windows --test audio -- --ignored
/// --nocapture`, then disable or unplug every output device within a minute.
#[test]
#[ignore = "needs somebody to remove the output device"]
fn a_removed_device_is_reported() {
    let (provider, readings) = NativeSystem::new(Arc::new(WindowsSystem));
    let mut bus = EventBus::new(provider, NonZeroUsize::new(16).unwrap());
    let (_, subscription) = bus.subscribe([Topic::Audio]).unwrap();
    println!("Remove the output device now.");
    let gone = wait(&readings, 60, |reading| reading.result.is_err());
    assert_eq!(
        gone.result.unwrap_err().code(),
        CapabilityErrorCode::HardwareUnavailable
    );
    drop(subscription);
}
