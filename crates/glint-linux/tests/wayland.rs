//! The registry probe behind `glint doctor` (CLI-003), against a small server
//! that speaks the Wayland wire format, and against a real compositor when
//! `GLINT_TEST_WAYLAND_DISPLAY` names one (CI starts a headless Weston).
#![cfg(target_os = "linux")]

use std::ffi::OsStr;
use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::thread;

use glint_linux::wayland::{AdvertisedGlobal, registry_globals};
use glint_platform::CapabilityErrorCode as Code;

fn message(object: u32, opcode: u32, body: &[u8]) -> Vec<u8> {
    let size = u32::try_from(8 + body.len()).unwrap();
    [
        &object.to_ne_bytes(),
        &((size << 16) | opcode).to_ne_bytes(),
        body,
    ]
    .concat()
}

fn global(name: u32, interface: &str, version: u32) -> Vec<u8> {
    let mut text = interface.as_bytes().to_vec();
    text.push(0);
    let length = u32::try_from(text.len()).unwrap();
    text.resize(text.len().next_multiple_of(4), 0);
    let body = [
        &name.to_ne_bytes()[..],
        &length.to_ne_bytes(),
        &text,
        &version.to_ne_bytes(),
    ]
    .concat();
    message(2, 0, &body)
}

fn done() -> Vec<u8> {
    message(3, 0, &7_u32.to_ne_bytes())
}

/// What the probe makes of a compositor that answers with `answer`.
fn probe(answer: Vec<u8>) -> Result<Vec<AdvertisedGlobal>, Code> {
    let dir = tempfile::tempdir().unwrap();
    let listener = UnixListener::bind(dir.path().join("wayland-7")).unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 24];
        stream.read_exact(&mut request).unwrap();
        let words: Vec<u32> = request
            .chunks(4)
            .map(|word| u32::from_ne_bytes(word.try_into().unwrap()))
            .collect();
        // get_registry(2), sync(3): nothing is bound.
        assert_eq!(words, [1, (12 << 16) | 1, 2, 1, 12 << 16, 3]);
        let _ = stream.write_all(&answer);
        let mut rest = Vec::new();
        let _ = stream.read_to_end(&mut rest);
        assert!(rest.is_empty(), "the probe asks for nothing else");
    });
    let globals =
        registry_globals(Some(OsStr::new("wayland-7")), Some(dir.path().as_os_str())).unwrap();
    server.join().unwrap();
    globals.map_err(|error| error.code())
}

#[test]
fn every_advertised_global_is_read() {
    let answer = [
        global(1, "zwlr_layer_shell_v1", 4),
        message(1, 1, &9_u32.to_ne_bytes()),
        global(2, "wl_compositor", 6),
        done(),
    ]
    .concat();
    let globals = probe(answer).unwrap();
    let globals: Vec<(&str, u32)> = globals
        .iter()
        .map(|global| (global.interface.as_str(), global.version))
        .collect();
    assert_eq!(globals, [("wl_compositor", 6), ("zwlr_layer_shell_v1", 4)]);
    assert_eq!(probe(done()).unwrap(), []);
}

#[test]
fn an_answer_that_breaks_the_protocol_is_an_error() {
    let mut endless = global(1, "wl_compositor", 6);
    // A string longer than its message.
    endless[12..16].copy_from_slice(&u32::MAX.to_ne_bytes());
    for (answer, code) in [
        (endless, Code::AdapterFailure),
        (message(2, 0, &[0; 4]), Code::AdapterFailure),
        (vec![0; 8], Code::AdapterFailure),
        (message(1, 0, &[0; 16]), Code::AdapterFailure),
        (
            global(1, "wl_compositor", 6).repeat(8000),
            Code::AdapterFailure,
        ),
    ] {
        assert_eq!(probe(answer), Err(code));
    }
}

#[test]
fn a_compositor_that_is_not_there_or_silent_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Some(dir.path().as_os_str());
    let name = Some(OsStr::new("wayland-secret"));
    let absent = registry_globals(name, runtime).unwrap().unwrap_err();
    assert_eq!(absent.code(), Code::TemporaryUnavailable);
    assert!(!absent.to_string().contains("wayland-secret"));
    for runtime in [None, Some(OsStr::new("relative"))] {
        let unusable = registry_globals(name, runtime).unwrap().unwrap_err();
        assert_eq!(unusable.code(), Code::InvalidState);
    }
    // It accepts and never answers.
    let _listener = UnixListener::bind(dir.path().join("wayland-secret")).unwrap();
    let silent = registry_globals(name, runtime).unwrap().unwrap_err();
    assert_eq!(silent.code(), Code::Timeout);
    // No display, nothing to look at.
    assert!(registry_globals(None, runtime).is_none());
}

/// A real compositor's registry. Ignored unless one runs.
#[test]
#[ignore = "needs a running compositor named by GLINT_TEST_WAYLAND_DISPLAY"]
fn a_real_compositor_answers() {
    let socket = std::env::var_os("GLINT_TEST_WAYLAND_DISPLAY").expect("the socket's path");
    assert!(Path::new(&socket).is_absolute());
    let globals = registry_globals(Some(&socket), None).unwrap().unwrap();
    for global in &globals {
        println!("{} {}", global.interface, global.version);
    }
    assert!(
        globals
            .iter()
            .any(|global| global.interface == "wl_compositor")
    );
}
