//! Core Audio: the default output device, its volume and its changes.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use glint_events::Volume;
use glint_platform::{CapabilityError, CapabilityErrorCode};
use glint_system::native::{Bell, Changed, Watch, check_percent};

use super::failure;

/// `AudioObjectPropertyAddress`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

type Listener = unsafe extern "C" fn(u32, u32, *const Address, *mut c_void) -> i32;

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectHasProperty(object: u32, address: *const Address) -> u8;
    fn AudioObjectGetPropertyData(
        object: u32,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
        data: *mut c_void,
    ) -> i32;
    fn AudioObjectSetPropertyData(
        object: u32,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: u32,
        data: *const c_void,
    ) -> i32;
    fn AudioObjectAddPropertyListener(
        object: u32,
        address: *const Address,
        listener: Listener,
        context: *mut c_void,
    ) -> i32;
    fn AudioObjectRemovePropertyListener(
        object: u32,
        address: *const Address,
        listener: Listener,
        context: *mut c_void,
    ) -> i32;
}

/// It adds the main volume of a device to Core Audio.
#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {}

/// `kAudioObjectSystemObject`.
const SYSTEM: u32 = 1;
const OUTPUT: u32 = u32::from_be_bytes(*b"outp");
/// `kAudioHardwarePropertyDefaultOutputDevice`.
const DEFAULT_OUTPUT: Address = Address {
    selector: u32::from_be_bytes(*b"dOut"),
    scope: u32::from_be_bytes(*b"glob"),
    element: 0,
};
/// `kAudioHardwareServiceDeviceProperty_VirtualMainVolume`: the slider of the
/// menu bar, whatever channels the device has.
const LEVEL: Address = Address {
    selector: u32::from_be_bytes(*b"vmvc"),
    scope: OUTPUT,
    element: 0,
};
/// `kAudioDevicePropertyMute`.
const MUTE: Address = Address {
    selector: u32::from_be_bytes(*b"mute"),
    scope: OUTPUT,
    element: 0,
};

/// The types that these properties have.
trait Plain: Copy + Default {}
impl Plain for u32 {}
impl Plain for f32 {}

fn has(object: u32, address: Address) -> bool {
    // SAFETY: a valid address; an unknown object has no property.
    unsafe { AudioObjectHasProperty(object, &address) != 0 }
}

fn get<T: Plain>(object: u32, address: Address) -> Result<T, CapabilityError> {
    let mut value = T::default();
    let mut size = size_of::<T>() as u32;
    // SAFETY: the buffer is one T and `size` is its length; no qualifier.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            &address,
            0,
            std::ptr::null(),
            &mut size,
            (&raw mut value).cast(),
        )
    };
    check(status).map(|()| value)
}

fn set<T: Plain>(object: u32, address: Address, value: T) -> Result<(), CapabilityError> {
    // SAFETY: the data is one T of the given length; no qualifier.
    check(unsafe {
        AudioObjectSetPropertyData(
            object,
            &address,
            0,
            std::ptr::null(),
            size_of::<T>() as u32,
            (&raw const value).cast(),
        )
    })
}

fn check(status: i32) -> Result<(), CapabilityError> {
    /// `kAudioHardwareBadObjectError` and `kAudioHardwareBadDeviceError`.
    const GONE: [i32; 2] = [i32::from_be_bytes(*b"!obj"), i32::from_be_bytes(*b"!dev")];
    /// `kAudioDevicePermissionsError`.
    const REFUSED: i32 = i32::from_be_bytes(*b"!hog");
    match status {
        0 => Ok(()),
        status if GONE.contains(&status) => Err(no_device()),
        REFUSED => Err(failure(
            CapabilityErrorCode::PermissionRequired,
            "another application has the audio device to itself",
        )),
        status => Err(failure(
            CapabilityErrorCode::AdapterFailure,
            format!("Core Audio failed ({status})"),
        )),
    }
}

fn no_device() -> CapabilityError {
    failure(
        CapabilityErrorCode::HardwareUnavailable,
        "this Mac has no audio output device",
    )
}

fn device() -> Result<u32, CapabilityError> {
    match get::<u32>(SYSTEM, DEFAULT_OUTPUT)? {
        // `kAudioObjectUnknown`.
        0 => Err(no_device()),
        device if has(device, LEVEL) => Ok(device),
        _ => Err(failure(
            CapabilityErrorCode::HardwareUnavailable,
            "the volume of this output is set on the device itself",
        )),
    }
}

fn read(device: u32) -> Result<Volume, CapabilityError> {
    let level: f32 = get(device, LEVEL)?;
    let muted = has(device, MUTE) && get::<u32>(device, MUTE)? != 0;
    // In range, so nothing is cut off.
    let percent = (level.clamp(0.0, 1.0) * 100.0).round() as u8;
    Ok(Volume::new(percent, muted).expect("a clamped level is a percentage"))
}

pub(super) fn volume() -> Result<Volume, CapabilityError> {
    read(device()?)
}

pub(super) fn set_volume(
    percent: Option<u8>,
    muted: Option<bool>,
) -> Result<Volume, CapabilityError> {
    check_percent(percent)?;
    let device = device()?;
    if muted.is_some() && !has(device, MUTE) {
        return Err(failure(
            CapabilityErrorCode::HardwareUnavailable,
            "this output cannot be muted",
        ));
    }
    if let Some(percent) = percent {
        set(device, LEVEL, f32::from(percent) / 100.0)?;
    }
    if let Some(muted) = muted {
        set(device, MUTE, u32::from(muted))?;
    }
    read(device)
}

unsafe extern "C" fn property_changed(
    _: u32,
    _: u32,
    _: *const Address,
    context: *mut c_void,
) -> i32 {
    Bell::ring(context.addr());
    0
}

/// The listeners on the system and on its default output of the moment.
struct Listeners {
    bell: OnceLock<usize>,
    device: Mutex<Option<u32>>,
}

impl Listeners {
    fn add(&self, object: u32, address: Address) {
        // SAFETY: the listener only looks up the number it gets as its context,
        // so it may even come after `remove`.
        let _ = unsafe {
            AudioObjectAddPropertyListener(object, &address, property_changed, self.context())
        };
    }

    fn remove(&self, object: u32, address: Address) {
        // SAFETY: the same arguments as in `add`. It fails when the device is
        // gone, and the listener with it.
        let _ = unsafe {
            AudioObjectRemovePropertyListener(object, &address, property_changed, self.context())
        };
    }

    fn context(&self) -> *mut c_void {
        let number = self.bell.get().copied().unwrap_or_default();
        std::ptr::without_provenance_mut(number)
    }

    /// Follows the default output to another device.
    fn follow(&self) {
        let now = device().ok();
        let mut bound = self.device.lock().unwrap_or_else(PoisonError::into_inner);
        if *bound == now {
            return;
        }
        for address in [LEVEL, MUTE] {
            if let Some(device) = *bound {
                self.remove(device, address);
            }
            if let Some(device) = now {
                self.add(device, address);
            }
        }
        *bound = now;
    }
}

struct AudioWatch {
    listeners: Arc<Listeners>,
    /// Dropped after the listeners were removed.
    _bell: Bell,
}

pub(super) fn watch(changed: Changed) -> Result<Watch, CapabilityError> {
    let listeners = Arc::new(Listeners {
        bell: OnceLock::new(),
        device: Mutex::new(None),
    });
    let bell = {
        let listeners = listeners.clone();
        Bell::new(Arc::new(move || {
            listeners.follow();
            changed();
        }))?
    };
    let _ = listeners.bell.set(bell.number());
    listeners.add(SYSTEM, DEFAULT_OUTPUT);
    listeners.follow();
    Ok(Box::new(AudioWatch {
        listeners,
        _bell: bell,
    }))
}

impl Drop for AudioWatch {
    fn drop(&mut self) {
        self.listeners.remove(SYSTEM, DEFAULT_OUTPUT);
        let mut bound = self
            .listeners
            .device
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(device) = bound.take() {
            self.listeners.remove(device, LEVEL);
            self.listeners.remove(device, MUTE);
        }
    }
}
