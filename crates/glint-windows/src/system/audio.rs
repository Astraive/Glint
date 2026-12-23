//! Core Audio: the default output endpoint, its volume and its changes.

use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

use glint_events::Volume;
use glint_platform::{CapabilityError, CapabilityErrorCode};
use glint_system::native::{Changed, Watch, check_percent, join};
use windows::Win32::Foundation::{ERROR_NOT_FOUND, PROPERTYKEY};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    AUDCLNT_E_DEVICE_INVALIDATED, AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, EDataFlow, ERole,
    IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator,
    eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::{Error, HRESULT, PCWSTR, Result, implement};

use super::{failure, refused, with_com};

fn audio_error(error: &Error) -> CapabilityError {
    if [
        HRESULT::from_win32(ERROR_NOT_FOUND.0),
        AUDCLNT_E_DEVICE_INVALIDATED,
    ]
    .contains(&error.code())
    {
        return failure(
            CapabilityErrorCode::HardwareUnavailable,
            "this computer has no audio output device",
        );
    }
    refused("audio output", error)
}

fn devices() -> Result<IMMDeviceEnumerator> {
    // SAFETY: plain COM activation.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

fn endpoint(devices: &IMMDeviceEnumerator) -> Result<IAudioEndpointVolume> {
    // SAFETY: calls on valid interfaces; the endpoint is only opened.
    unsafe {
        devices
            .GetDefaultAudioEndpoint(eRender, eConsole)?
            .Activate(CLSCTX_ALL, None)
    }
}

fn read(endpoint: &IAudioEndpointVolume) -> Result<Volume> {
    // SAFETY: calls on a valid interface that only read.
    let (level, muted) = unsafe {
        (
            endpoint.GetMasterVolumeLevelScalar()?,
            endpoint.GetMute()?.as_bool(),
        )
    };
    // In range, so nothing is cut off.
    let percent = (level.clamp(0.0, 1.0) * 100.0).round() as u8;
    Ok(Volume::new(percent, muted).expect("a clamped level is a percentage"))
}

pub(super) fn volume() -> std::result::Result<Volume, CapabilityError> {
    with_com(|| read(&endpoint(&devices()?)?)).map_err(|error| audio_error(&error))
}

pub(super) fn set_volume(
    percent: Option<u8>,
    muted: Option<bool>,
) -> std::result::Result<Volume, CapabilityError> {
    check_percent(percent)?;
    with_com(|| {
        let endpoint = endpoint(&devices()?)?;
        // SAFETY: calls on a valid interface; a null context is allowed.
        unsafe {
            if let Some(percent) = percent {
                let level = f32::from(percent) / 100.0;
                endpoint.SetMasterVolumeLevelScalar(level, std::ptr::null())?;
            }
            if let Some(muted) = muted {
                endpoint.SetMute(muted, std::ptr::null())?;
            }
        }
        read(&endpoint)
    })
    .map_err(|error| audio_error(&error))
}

enum Event {
    /// Level or mute of the endpoint.
    Volume,
    /// Another default output, or none.
    Device,
    Stop,
}

/// Callbacks must not wait or call back into Core Audio, so they only pass the
/// news on.
#[implement(IAudioEndpointVolumeCallback)]
struct VolumeSink(Sender<Event>);

impl IAudioEndpointVolumeCallback_Impl for VolumeSink_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        let _ = self.0.send(Event::Volume);
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct DeviceSink(Sender<Event>);

impl IMMNotificationClient_Impl for DeviceSink_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        let _ = self.0.send(Event::Device);
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        let _ = self.0.send(Event::Device);
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if flow == eRender && role == eConsole {
            let _ = self.0.send(Event::Device);
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

/// The registrations, all on one thread that has COM.
struct AudioWatch {
    events: Sender<Event>,
    worker: Option<JoinHandle<()>>,
}

pub(super) fn watch(changed: Changed) -> std::result::Result<Watch, CapabilityError> {
    let (events, news) = mpsc::channel();
    let (ready, started) = mpsc::channel();
    let sender = events.clone();
    let worker = thread::Builder::new()
        .name("glint-audio-watch".to_owned())
        .spawn(move || {
            with_com(|| {
                let devices = match Devices::listen(&sender) {
                    Ok(devices) => devices,
                    Err(error) => {
                        let _ = ready.send(Err(audio_error(&error)));
                        return;
                    }
                };
                let mut bound = Bound::listen(&devices.devices, &sender);
                let _ = ready.send(Ok(()));
                'watch: while let Ok(event) = news.recv() {
                    // A turned knob gives many of them.
                    let mut device = false;
                    for event in std::iter::once(event).chain(news.try_iter()) {
                        match event {
                            Event::Volume => {}
                            Event::Device => device = true,
                            Event::Stop => break 'watch,
                        }
                    }
                    if device {
                        drop(bound.take());
                        bound = Bound::listen(&devices.devices, &sender);
                    }
                    changed();
                }
            });
        })
        .map_err(|error| failure(CapabilityErrorCode::AdapterFailure, error.to_string()))?;
    let watch = AudioWatch {
        events,
        worker: Some(worker),
    };
    started
        .recv()
        .map_err(|error| failure(CapabilityErrorCode::AdapterFailure, error.to_string()))??;
    Ok(Box::new(watch))
}

/// Tells of new and lost devices until it is dropped, also by a panic.
struct Devices {
    devices: IMMDeviceEnumerator,
    sink: IMMNotificationClient,
}

impl Devices {
    fn listen(events: &Sender<Event>) -> Result<Self> {
        let devices = devices()?;
        let sink: IMMNotificationClient = DeviceSink(events.clone()).into();
        // SAFETY: both interfaces are valid, and `drop` ends the registration
        // before either is released.
        unsafe { devices.RegisterEndpointNotificationCallback(&sink) }?;
        Ok(Self { devices, sink })
    }
}

impl Drop for Devices {
    fn drop(&mut self) {
        // SAFETY: registered by `listen`.
        let _ = unsafe {
            self.devices
                .UnregisterEndpointNotificationCallback(&self.sink)
        };
    }
}

/// Listens to one output until it is dropped, also by a panic.
struct Bound {
    endpoint: IAudioEndpointVolume,
    sink: IAudioEndpointVolumeCallback,
}

impl Bound {
    /// The default output of the moment. Without one [`Devices`] tells when
    /// there is.
    fn listen(devices: &IMMDeviceEnumerator, events: &Sender<Event>) -> Option<Self> {
        let endpoint = endpoint(devices).ok()?;
        let sink: IAudioEndpointVolumeCallback = VolumeSink(events.clone()).into();
        // SAFETY: both interfaces are valid, and `drop` ends the registration
        // before they are released.
        unsafe { endpoint.RegisterControlChangeNotify(&sink) }.ok()?;
        Some(Self { endpoint, sink })
    }
}

impl Drop for Bound {
    fn drop(&mut self) {
        // SAFETY: registered by `listen`. It fails when the device is gone, and
        // the registration with it.
        let _ = unsafe { self.endpoint.UnregisterControlChangeNotify(&self.sink) };
    }
}

impl Drop for AudioWatch {
    fn drop(&mut self) {
        let _ = self.events.send(Event::Stop);
        join(&mut self.worker);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::E_ACCESSDENIED;

    /// The errors of a denied call and a removed device, which no hosted
    /// machine produces.
    #[test]
    fn a_denied_call_and_a_removed_device_are_told_apart() {
        for (code, expected) in [
            (E_ACCESSDENIED, CapabilityErrorCode::PermissionRequired),
            (
                AUDCLNT_E_DEVICE_INVALIDATED,
                CapabilityErrorCode::HardwareUnavailable,
            ),
            (
                HRESULT::from_win32(ERROR_NOT_FOUND.0),
                CapabilityErrorCode::HardwareUnavailable,
            ),
        ] {
            assert_eq!(audio_error(&Error::from_hresult(code)).code(), expected);
        }
    }
}
