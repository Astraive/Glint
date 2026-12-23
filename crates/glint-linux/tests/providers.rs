//! LNX-004: the providers against stand-in services on a private, real
//! `dbus-daemon`, and against a real PulseAudio server with a synthetic
//! device. No service of the machine is asked. This is no evidence for a Linux
//! desktop: that is LNX-006.
#![cfg(target_os = "linux")]

mod support;

use std::collections::HashMap;
use std::fs;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use glint_events::{Delivery, EventBus, SystemEvent, Topic};
use glint_linux::{
    Environment, LinuxAdapter, LinuxSystem, MediaControl, Playback, SessionAdapter,
    SessionEnvironment, WaylandRegistry,
};
use glint_platform::{Availability, CapabilityAdapter, CapabilityErrorCode, UnavailableKind};
use glint_system::native::{AudioBackend, NativeSystem, Reading, SystemBackend};
use support::{Bus, Objects, Service, V, eventually, no_methods, object, own};

const UPOWER: &str = "org.freedesktop.UPower";
const UPOWER_PATH: &str = "/org/freedesktop/UPower";
const BATTERY_PATH: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
const BATTERY: &str = "org.freedesktop.UPower.Device";
const NETWORK: &str = "org.freedesktop.NetworkManager";
const NETWORK_PATH: &str = "/org/freedesktop/NetworkManager";
const PLAYER_PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

fn environment(bus: &Bus) -> Environment {
    Environment {
        system_bus: Some(bus.address.clone()),
        session_bus: Some(bus.address.clone()),
        // No tool of the machine either.
        tools: Some("/nonexistent".into()),
        ..Environment::default()
    }
}

fn system(bus: &Bus) -> LinuxSystem {
    LinuxSystem::new(&environment(bus))
}

fn upower(present: bool, percent: f64, state: u32) -> Objects {
    let mut objects = object(
        BATTERY_PATH,
        BATTERY,
        &[
            ("IsPresent", V::B(present)),
            ("Type", V::U(if present { 2 } else { 0 })),
            ("Percentage", V::D(percent)),
            ("State", V::U(state)),
        ],
    );
    let state = object(UPOWER_PATH, UPOWER, &[("OnBattery", V::B(state == 2))]);
    objects.extend(state);
    objects
}

fn network(state: u32) -> Objects {
    object(NETWORK_PATH, NETWORK, &[("State", V::U(state))])
}

fn player(status: &str, title: &str) -> Objects {
    let track = V::Map(vec![
        ("xesam:title".into(), title.into()),
        (
            "xesam:artist".into(),
            V::Strings(vec!["Synthetic Artist".into()]),
        ),
    ]);
    object(
        PLAYER_PATH,
        PLAYER,
        &[("PlaybackStatus", status.into()), ("Metadata", track)],
    )
}

#[test]
fn mock_services_produce_states() {
    let bus = Bus::start();
    let system = system(&bus);
    let start = |name: &str, objects| Service::start(&bus, name, objects, no_methods());

    let power = start(UPOWER, upower(true, 79.6, 1));
    let SystemEvent::Battery(battery) = system.read(Topic::Battery).unwrap() else {
        panic!("another reading");
    };
    assert_eq!((battery.percent(), battery.charging()), (80, true));
    assert!(system.on_mains().unwrap());
    power.set(UPOWER_PATH, UPOWER, "OnBattery", V::B(true));
    eventually("on battery", || !system.on_mains().unwrap());

    let manager = start(NETWORK, network(70));
    assert_eq!(
        system.read(Topic::Network),
        Ok(SystemEvent::Network { online: true })
    );
    // Connected, but the internet is not reachable.
    manager.set(NETWORK_PATH, NETWORK, "State", V::U(60));
    assert_eq!(
        system.read(Topic::Network),
        Ok(SystemEvent::Network { online: false })
    );

    let mut objects = object(
        "/org/bluez/hci0",
        "org.bluez.Adapter1",
        &[("Powered", V::B(true))],
    );
    for (path, name, connected) in [
        ("b", "Zoe's mouse", true),
        ("a", "Headset", true),
        ("c", "Old phone", false),
    ] {
        objects.extend(object(
            &format!("/org/bluez/hci0/{path}"),
            "org.bluez.Device1",
            &[("Alias", name.into()), ("Connected", V::B(connected))],
        ));
    }
    let _radio = start("org.bluez", objects);
    let bluetooth = system.bluetooth().unwrap();
    assert!(bluetooth.powered);
    assert_eq!(bluetooth.connected, ["Headset", "Zoe's mouse"]);

    // Of two players, the one that plays.
    let _paused = start("org.mpris.MediaPlayer2.first", player("Paused", "Not this"));
    let playing = start(
        "org.mpris.MediaPlayer2.second",
        player("Playing", "Synthetic"),
    );
    let media = system.media().unwrap();
    assert_eq!(media.playback, Playback::Playing);
    assert_eq!(media.title.as_deref(), Some("Synthetic"));
    assert_eq!(media.artists, ["Synthetic Artist"]);
    system.control_media(MediaControl::Next).unwrap();
    assert_eq!(*playing.calls.lock().unwrap(), [format!("{PLAYER}.Next")]);

    let states = system.availability();
    let state = |id: &str| {
        states
            .iter()
            .find(|(known, _)| *known == id)
            .unwrap()
            .1
            .clone()
    };
    for id in [
        "system.battery.read",
        "system.power.source.read",
        "system.network.read",
        "system.bluetooth.read",
        "system.media.read",
    ] {
        assert_eq!(state(id), Availability::ReadOnly, "{id}");
    }
    assert_eq!(state("system.media.control"), Availability::Supported);
}

fn kind(availability: &Availability) -> UnavailableKind {
    match availability {
        Availability::Unavailable { reason } => reason.kind(),
        usable => panic!("{usable:?}"),
    }
}

#[test]
fn an_absent_service_is_unavailable_and_an_absent_device_is_another_thing() {
    let bus = Bus::start();
    let system = system(&bus);
    for (id, availability) in system.availability() {
        assert_eq!(
            kind(&availability),
            UnavailableKind::TemporaryUnavailable,
            "{id}"
        );
    }
    assert_eq!(
        system.volume().unwrap_err().message(),
        "no PulseAudio or PipeWire server answers"
    );
    // A server, but not the tool that talks to it.
    let untooled = LinuxSystem::new(&Environment {
        audio_socket: Some("/dev/null".into()),
        tools: Some("/nonexistent".into()),
        ..Environment::default()
    });
    assert_eq!(
        untooled.volume().unwrap_err().message(),
        "pactl is not installed"
    );
    assert_eq!(
        system.read(Topic::Battery).unwrap_err().message(),
        "UPower is not running"
    );

    let _power = Service::start(&bus, UPOWER, upower(false, 0.0, 0), no_methods());
    let error = system.read(Topic::Battery).unwrap_err();
    assert_eq!(error.code(), CapabilityErrorCode::HardwareUnavailable);
    let _radio = Service::start(&bus, "org.bluez", Objects::new(), no_methods());
    let error = system.bluetooth().unwrap_err();
    assert_eq!(error.code(), CapabilityErrorCode::HardwareUnavailable);

    // No bus at all.
    let nowhere = Environment {
        system_bus: Some("unix:path=/nonexistent/bus".into()),
        tools: Some("/nonexistent".into()),
        ..Environment::default()
    };
    for (id, availability) in LinuxSystem::new(&nowhere).availability() {
        assert!(!availability.is_usable(), "{id}");
    }
}

/// What the core asks every 15 seconds.
fn refresher(bus: &Bus) -> impl Fn() -> HashMap<String, Availability> {
    let session = LinuxAdapter::discover_session(
        &SessionEnvironment::default(),
        WaylandRegistry::NotObserved,
    );
    let adapter = SessionAdapter::new(session).with_environment(environment(bus));
    move || {
        let states = adapter.discover().unwrap();
        states
            .into_iter()
            .map(|state| (state.id.to_string(), state.availability))
            .collect()
    }
}

/// Any program can take a player's name and then not answer.
#[test]
fn a_service_that_hangs_takes_no_other_one_with_it() {
    let bus = Bus::start();
    let _power = Service::start(&bus, UPOWER, upower(true, 50.0, 1), no_methods());
    let _manager = Service::start(&bus, NETWORK, network(70), no_methods());
    let hung = own(&bus, "org.mpris.MediaPlayer2.hung");
    let refresh = refresher(&bus);

    for round in 0..5 {
        let start = Instant::now();
        let states = refresh();
        let took = start.elapsed();
        println!("refresh {round}: {took:?}");
        for id in [
            "system.network.read",
            "system.battery.read",
            "system.power.source.read",
        ] {
            assert_eq!(states[id], Availability::ReadOnly, "{round}: {id}");
        }
        let Availability::Unavailable { reason } = &states["system.media.read"] else {
            panic!("{round}: a player that hangs is no player");
        };
        assert_eq!(reason.kind(), UnavailableKind::TemporaryUnavailable);
        // The same words each time: another text would be news.
        assert_eq!(reason.detail(), "the media player did not answer in time");
        // Only the first refresh waits for it.
        let limit = if round == 0 { 4 } else { 1 };
        assert!(took < Duration::from_secs(limit), "{round}: {took:?}");
        // The question is still open in the next refresh, and answered in the
        // ones after it.
        std::thread::sleep(Duration::from_secs(if round == 0 { 1 } else { 5 }));
    }

    // It quits, and one that works comes.
    drop(hung);
    let _player = Service::start(
        &bus,
        "org.mpris.MediaPlayer2.works",
        player("Playing", ""),
        no_methods(),
    );
    eventually("a player that answers", || {
        refresh()["system.media.read"] == Availability::ReadOnly
    });
}

/// The first question may start a service, as on a desktop that starts UPower
/// only when somebody asks. The next ones leave it to the user.
#[test]
fn a_refresh_does_not_start_a_service_again() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let (script, log) = (dir.path().join("start"), dir.path().join("log"));
    // It fails at once, so the bus does not wait for it.
    let text = format!("#!/bin/sh\necho started >> '{}'\nexit 1\n", log.display());
    fs::write(&script, text).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
    let service = format!(
        "[D-BUS Service]\nName={UPOWER}\nExec={}\n",
        script.display()
    );
    fs::write(dir.path().join(format!("{UPOWER}.service")), service).unwrap();
    let bus = Bus::with_services(dir.path());

    let refresh = refresher(&bus);
    assert!(!refresh()["system.battery.read"].is_usable());
    let started = fs::read_to_string(&log).expect("the bus started it");
    for _ in 0..3 {
        assert!(!refresh()["system.battery.read"].is_usable());
    }
    assert_eq!(fs::read_to_string(&log).unwrap(), started);
}

/// The next reading that `wanted` accepts.
fn next(readings: &Receiver<Reading>, wanted: impl Fn(&Reading) -> bool) -> Reading {
    loop {
        let reading = readings
            .recv_timeout(Duration::from_secs(20))
            .expect("no such reading");
        if wanted(&reading) {
            return reading;
        }
    }
}

#[test]
fn a_subscription_follows_its_service_over_a_restart() {
    let bus = Bus::start();
    let (provider, readings) = NativeSystem::new(Arc::new(system(&bus)));
    let mut events = EventBus::new(provider, NonZeroUsize::new(16).unwrap());
    let online = |wanted: bool| {
        move |reading: &Reading| reading.result == Ok(SystemEvent::Network { online: wanted })
    };

    assert!(
        events.subscribe([Topic::Network]).is_err(),
        "no service yet"
    );
    let manager = Service::start(&bus, NETWORK, network(70), no_methods());
    let (_, mut subscription) = events.subscribe([Topic::Network]).unwrap();
    next(&readings, online(true)).publish(&mut events).unwrap();
    manager.set(NETWORK_PATH, NETWORK, "State", V::U(20));
    next(&readings, online(false)).publish(&mut events).unwrap();

    drop(manager);
    let gone = next(&readings, |reading| reading.result.is_err());
    let error = gone.publish(&mut events).unwrap_err();
    assert_eq!(error.code(), CapabilityErrorCode::TemporaryUnavailable);

    // The new process has the name, and its signals arrive without a new
    // subscription.
    let manager = Service::start(&bus, NETWORK, network(20), no_methods());
    next(&readings, online(false)).publish(&mut events).unwrap();
    manager.set(NETWORK_PATH, NETWORK, "State", V::U(70));
    next(&readings, online(true)).publish(&mut events).unwrap();

    let mut last = None;
    while let Some(Delivery::Update(update)) = subscription.try_next() {
        last = Some(update.event);
    }
    assert_eq!(last, Some(SystemEvent::Network { online: true }));
    drop(subscription);
}

#[test]
fn bluetooth_and_players_are_watched_too() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let bus = Bus::start();
    let system = system(&bus);
    let counted = || {
        let count = Arc::new(AtomicUsize::new(0));
        let changed = count.clone();
        let changed = Arc::new(move || {
            changed.fetch_add(1, Ordering::SeqCst);
        });
        (count, changed)
    };
    let (radios, changed) = counted();
    let radio_watch = system.watch_bluetooth(changed).unwrap();
    let (tracks, changed) = counted();
    let _media_watch = system.watch_media(changed).unwrap();

    let radio = object(
        "/org/bluez/hci0",
        "org.bluez.Adapter1",
        &[("Powered", V::B(true))],
    );
    let radio = Service::start(&bus, "org.bluez", radio, no_methods());
    eventually("the radio appeared", || radios.load(Ordering::SeqCst) > 0);
    assert_eq!(tracks.load(Ordering::SeqCst), 0, "that was no player");

    let player = Service::start(
        &bus,
        "org.mpris.MediaPlayer2.x",
        player("Paused", ""),
        no_methods(),
    );
    eventually("a player appeared", || tracks.load(Ordering::SeqCst) > 0);
    let before = tracks.load(Ordering::SeqCst);
    player.set(PLAYER_PATH, PLAYER, "PlaybackStatus", "Playing".into());
    eventually("it plays", || tracks.load(Ordering::SeqCst) > before);

    drop(radio_watch);
    let before = radios.load(Ordering::SeqCst);
    radio.set(
        "/org/bluez/hci0",
        "org.bluez.Adapter1",
        "Powered",
        V::B(false),
    );
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(radios.load(Ordering::SeqCst), before);
}

struct Server(std::process::Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Needs `pulseaudio` and `pactl`, so CI runs it in a step of its own. The
/// server is real; its output device is PulseAudio's null sink.
#[test]
#[ignore = "needs PulseAudio"]
fn a_real_pulseaudio_reports_sets_and_loses_its_device() {
    use std::process::{Command, Stdio};

    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("native");
    let home = dir.path().to_str().unwrap().to_owned();
    let server = Server(
        Command::new("pulseaudio")
            .args([
                "-n",
                "--daemonize=no",
                "--exit-idle-time=-1",
                "--use-pid-file=no",
            ])
            .arg(format!(
                "--load=module-native-protocol-unix socket={} auth-anonymous=1",
                socket.display()
            ))
            .arg("--load=module-null-sink sink_name=synthetic")
            .env("HOME", &home)
            .env("XDG_RUNTIME_DIR", &home)
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let environment = Environment {
        audio_socket: Some(socket.clone()),
        variables: vec![
            ("PULSE_SERVER".into(), format!("unix:{}", socket.display())),
            ("HOME".into(), home),
        ],
        ..Environment::default()
    };
    let system = LinuxSystem::new(&environment);
    eventually("the server answers", || system.volume().is_ok());

    let volume = system.set_volume(Some(40), Some(false)).unwrap();
    assert_eq!((volume.percent(), volume.muted()), (40, false));
    assert_eq!(
        system.set_volume(Some(101), None).unwrap_err().code(),
        CapabilityErrorCode::InvalidState
    );

    let (provider, readings) = NativeSystem::new(Arc::new(system.clone()));
    let mut events = EventBus::new(provider, NonZeroUsize::new(16).unwrap());
    let (_, subscription) = events.subscribe([Topic::Audio]).unwrap();
    // Another program changes it.
    let other = |args: &[&str]| {
        let status = Command::new("pactl")
            .args(args)
            .envs(environment.variables.iter().cloned())
            .status()
            .unwrap();
        assert!(status.success(), "{args:?}");
    };
    std::thread::sleep(Duration::from_millis(500));
    other(&["set-sink-volume", "@DEFAULT_SINK@", "65%"]);
    next(
        &readings,
        |reading| matches!(reading.result, Ok(SystemEvent::Volume(volume)) if volume.percent() == 65),
    );

    other(&["unload-module", "module-null-sink"]);
    let gone = next(&readings, |reading| reading.result.is_err());
    println!("without its device: {}", gone.result.unwrap_err());
    let error = system.volume().unwrap_err();
    assert_eq!(error.code(), CapabilityErrorCode::HardwareUnavailable);

    drop(server);
    let error = system.volume().unwrap_err();
    assert_eq!(error.code(), CapabilityErrorCode::TemporaryUnavailable);
    drop(subscription);
}
