//! The default output through `pactl`. PulseAudio and PipeWire both answer it;
//! neither has a D-Bus interface for the volume that a normal setup offers.

use std::io::{BufRead, BufReader};
use std::process::Child;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use glint_events::Volume;
use glint_platform::{CapabilityError, CapabilityErrorCode};
use glint_system::native::{Changed, Watch, check_percent, join};

use super::failure;
use glint_system::tool::Tool;

const OUTPUT: &str = "@DEFAULT_SINK@";
/// What both servers can put in place of an output device when there is none.
const NO_DEVICE: &str = "auto_null";

/// How soon a stopped server is asked for again.
const RESTART: Duration = Duration::from_secs(2);

/// `pactl` says "failure" when no server answers it.
fn no_server(error: CapabilityError) -> CapabilityError {
    if error.code() == CapabilityErrorCode::AdapterFailure {
        failure(
            CapabilityErrorCode::TemporaryUnavailable,
            "no PulseAudio or PipeWire server answers",
        )
    } else {
        error
    }
}

/// Whether there is an output device.
pub(super) fn output(pactl: &Tool) -> Result<(), CapabilityError> {
    let output = pactl.run(&["get-default-sink"]).map_err(no_server)?;
    if matches!(output.trim(), "" | "(null)" | NO_DEVICE) {
        return Err(failure(
            CapabilityErrorCode::HardwareUnavailable,
            "this computer has no audio output device",
        ));
    }
    Ok(())
}

pub(super) fn volume(pactl: &Tool) -> Result<Volume, CapabilityError> {
    output(pactl)?;
    let level = pactl.run(&["get-sink-volume", OUTPUT]).map_err(no_server)?;
    let mute = pactl.run(&["get-sink-mute", OUTPUT]).map_err(no_server)?;
    parse(&level, &mute).ok_or_else(|| {
        failure(
            CapabilityErrorCode::AdapterFailure,
            "pactl reports no volume",
        )
    })
}

/// The loudest channel. Levels above 100 % (amplified) count as 100.
fn parse(level: &str, mute: &str) -> Option<Volume> {
    let percent = level
        .split_whitespace()
        .filter_map(|word| word.strip_suffix('%')?.parse::<u32>().ok())
        .max()?;
    let muted = match mute.trim().strip_prefix("Mute:")?.trim() {
        "yes" => true,
        "no" => false,
        _ => return None,
    };
    Volume::new(u8::try_from(percent.min(100)).ok()?, muted)
}

pub(super) fn set_volume(
    pactl: &Tool,
    percent: Option<u8>,
    muted: Option<bool>,
) -> Result<Volume, CapabilityError> {
    check_percent(percent)?;
    // Without a device this is where it ends.
    volume(pactl)?;
    if let Some(percent) = percent {
        pactl
            .run(&["set-sink-volume", OUTPUT, &format!("{percent}%")])
            .map_err(no_server)?;
    }
    if let Some(muted) = muted {
        let muted = if muted { "1" } else { "0" };
        pactl
            .run(&["set-sink-mute", OUTPUT, muted])
            .map_err(no_server)?;
    }
    volume(pactl)
}

struct AudioWatch {
    listener: Arc<Mutex<Listener>>,
    worker: Option<JoinHandle<()>>,
}

struct Listener {
    child: Child,
    stopped: bool,
}

/// `pactl subscribe` prints a line per event and ends with the server.
pub(super) fn watch(pactl: &Tool, changed: Changed) -> Result<Watch, CapabilityError> {
    let start = |pactl: &Tool| {
        pactl
            .command(&["subscribe"])
            .spawn()
            .map_err(|error| pactl.start_error(&error))
    };
    let mut child = start(pactl)?;
    let output = child.stdout.take().expect("the output is piped");
    let listener = Arc::new(Mutex::new(Listener {
        child,
        stopped: false,
    }));
    let worker = {
        let (listener, pactl) = (listener.clone(), pactl.clone());
        thread::Builder::new()
            .name("glint-audio-watch".to_owned())
            .spawn(move || {
                let mut output = output;
                loop {
                    let started = Instant::now();
                    for line in BufReader::new(output).lines().map_while(Result::ok) {
                        // "server" is a new default output.
                        if line.contains(" on sink #") || line.contains(" on server #") {
                            changed();
                        }
                    }
                    // The server ended. A new one starts by itself when it is
                    // asked, or with the session.
                    let mut now = lock(&listener);
                    let _ = now.child.wait();
                    if now.stopped {
                        return;
                    }
                    drop(now);
                    // Not again for each try while there is no server.
                    if started.elapsed() > RESTART {
                        changed();
                    }
                    thread::sleep(RESTART);
                    let mut now = lock(&listener);
                    if now.stopped {
                        return;
                    }
                    let Ok(mut child) = start(&pactl) else {
                        return;
                    };
                    output = child.stdout.take().expect("the output is piped");
                    now.child = child;
                    drop(now);
                    changed();
                }
            })
            .map_err(|error| failure(CapabilityErrorCode::AdapterFailure, error.to_string()))?
    };
    Ok(Box::new(AudioWatch {
        listener,
        worker: Some(worker),
    }))
}

fn lock(listener: &Mutex<Listener>) -> std::sync::MutexGuard<'_, Listener> {
    listener.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Drop for AudioWatch {
    fn drop(&mut self) {
        let mut listener = lock(&self.listener);
        listener.stopped = true;
        let _ = listener.child.kill();
        drop(listener);
        join(&mut self.worker);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answers_of_pactl_become_a_volume() {
        let level = "Volume: front-left: 26214 /  40% / -23.88 dB,   front-right: 29491 /  45% / -20.81 dB\n        balance 0.11\n";
        let volume = parse(level, "Mute: yes\n").unwrap();
        assert_eq!((volume.percent(), volume.muted()), (45, true));
        let loud = parse("Volume: mono: 98304 / 150% / 10.57 dB", "Mute: no").unwrap();
        assert_eq!((loud.percent(), loud.muted()), (100, false));
        assert!(parse("Lautstärke: ?", "Mute: no").is_none());
        assert!(parse("Volume: mono: 1 / 1% / -120 dB", "Stumm: ja").is_none());
    }
}
