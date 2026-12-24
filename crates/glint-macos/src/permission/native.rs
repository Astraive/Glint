//! What macOS says about its permissions.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::process::{Command, Stdio};

use objc2::rc::Retained;
use objc2_foundation::{NSDictionary, NSNumber, NSString};

use super::{Consent, ConsentSource, Permission};

const SYSTEM_EVENTS: &[u8] = b"com.apple.systemevents";
/// `typeApplicationBundleID`.
const BUNDLE_ID: u32 = u32::from_be_bytes(*b"bund");
/// `typeWildCard`: any event.
const ANY: u32 = u32::from_be_bytes(*b"****");
/// `errAEEventNotPermitted`.
const NOT_PERMITTED: i32 = -1743;

/// `AEDesc`, which its header packs to two bytes.
#[repr(C, packed(2))]
struct Descriptor {
    kind: u32,
    data: *mut c_void,
}

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn AECreateDesc(kind: u32, data: *const c_void, size: isize, result: *mut Descriptor) -> i16;
    fn AEDisposeDesc(descriptor: *mut Descriptor) -> i16;
    fn AEDeterminePermissionToAutomateTarget(
        target: *const Descriptor,
        class: u32,
        id: u32,
        ask: u8,
    ) -> i32;
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> u8;
}

/// The permissions of this process.
pub(crate) struct MacosConsent;

fn automation(ask: bool) -> Consent {
    let mut target = Descriptor {
        kind: 0,
        data: std::ptr::null_mut(),
    };
    // SAFETY: the bytes are copied; the descriptor is filled before it is used
    // and disposed of once. Its fields are never borrowed.
    let status = unsafe {
        let size = SYSTEM_EVENTS.len() as isize;
        if AECreateDesc(
            BUNDLE_ID,
            SYSTEM_EVENTS.as_ptr().cast(),
            size,
            &raw mut target,
        ) != 0
        {
            return Consent::Open;
        }
        let status =
            AEDeterminePermissionToAutomateTarget(&raw const target, ANY, ANY, u8::from(ask));
        AEDisposeDesc(&raw mut target);
        status
    };
    match status {
        0 => Consent::Granted,
        NOT_PERMITTED => Consent::Denied,
        // Would have to ask, or System Events is not running.
        _ => Consent::Open,
    }
}

fn accessibility(ask: bool) -> Consent {
    let trusted = if ask {
        // `kAXTrustedCheckOptionPrompt`.
        let key = NSString::from_str("AXTrustedCheckOptionPrompt");
        let options: Retained<NSDictionary<NSString, NSNumber>> =
            NSDictionary::from_slices(&[&*key], &[&*NSNumber::new_bool(true)]);
        // SAFETY: an NSDictionary is a CFDictionary; it lives over the call.
        unsafe { AXIsProcessTrustedWithOptions(Retained::as_ptr(&options).cast()) }
    } else {
        // SAFETY: takes nothing and only reads.
        unsafe { AXIsProcessTrusted() }
    };
    if trusted != 0 {
        Consent::Granted
    } else {
        Consent::Open
    }
}

impl ConsentSource for MacosConsent {
    fn state(&self, permission: Permission) -> Consent {
        match permission {
            Permission::Automation => automation(false),
            Permission::Accessibility => accessibility(false),
        }
    }

    fn ask(&self, permission: Permission) -> Consent {
        match permission {
            Permission::Automation => {
                // macOS can only ask about a program that runs.
                let _ = Command::new("/usr/bin/open")
                    .args(["-gb", "com.apple.systemevents"])
                    .stdin(Stdio::null())
                    .status();
                automation(true)
            }
            Permission::Accessibility => accessibility(true),
        }
    }
}
