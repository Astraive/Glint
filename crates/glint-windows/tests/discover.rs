//! WIN-001 on the real session. The expected values come from PowerShell, not
//! from the calls the probes use. On other systems only the refusal is tested.

use glint_platform::{Availability, CapabilityService, UnavailableKind};
use glint_windows::{WindowsAdapter, WindowsCapabilityFamily};

#[test]
fn the_shared_service_gets_only_what_has_a_provider() {
    let mut service = CapabilityService::new(WindowsAdapter::new());
    service.refresh().unwrap();
    let snapshot = service.snapshot();
    assert_eq!(snapshot.adapter(), "windows");
    assert!(snapshot.adapter_error().is_none());
    assert_eq!(snapshot.iter().count(), 25);
    for capability in snapshot.iter() {
        println!("{}: {:?}", capability.id, capability.availability);
        let provided = ["native.", "system.", "surface.", "host."]
            .iter()
            .any(|namespace| capability.id.as_str().starts_with(namespace));
        assert!(
            cfg!(windows) && provided || !capability.availability.is_usable(),
            "{capability:?}"
        );
    }
}

#[cfg(not(windows))]
#[test]
fn other_systems_are_an_unsupported_platform() {
    let map = WindowsAdapter::new().discover();
    for family in WindowsCapabilityFamily::ALL {
        let Availability::Unavailable { reason } = map.availability(family) else {
            panic!("{family:?} cannot exist here");
        };
        assert_eq!(reason.kind(), UnavailableKind::UnsupportedPlatform);
    }
}

#[cfg(windows)]
#[test]
fn the_map_matches_the_host() {
    use WindowsCapabilityFamily::{
        Appbar, Apps, Audio, Battery, DesktopLayer, Hotkey, Network, Overlay, PowerSource,
        Surfaces, Wallpaper,
    };

    /// Runs one PowerShell expression that prints a number.
    fn count(expression: &str) -> u32 {
        let output = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command"])
            .arg(format!("[int]({expression})"))
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        text.trim().parse().unwrap_or_else(|_| {
            panic!(
                "{expression}: {text}{}",
                String::from_utf8_lossy(&output.stderr)
            )
        })
    }

    let map = WindowsAdapter::new().discover();
    println!("{}", serde_json::to_string_pretty(&map).unwrap());
    let kind = |family| match map.availability(family) {
        Availability::Unavailable { reason } => Some(reason.kind()),
        _ => None,
    };

    let batteries = count("@(Get-CimInstance Win32_Battery).Count");
    println!("batteries: {batteries}");
    if batteries == 0 {
        assert_eq!(kind(Battery), Some(UnavailableKind::HardwareUnavailable));
    } else {
        assert_eq!(map.availability(Battery), &Availability::ReadOnly);
    }
    assert_eq!(map.availability(PowerSource), &Availability::ReadOnly);

    // Active (1) render endpoints, as the audio service itself records them.
    let outputs = count(
        "@(Get-ChildItem 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\MMDevices\\Audio\\Render' \
         | Where-Object { $_.GetValue('DeviceState') -eq 1 }).Count",
    );
    let service = count("(Get-Service Audiosrv).Status -eq 'Running'");
    println!("active audio outputs: {outputs}, audio service running: {service}");
    if service == 1 {
        let expected = (outputs == 0).then_some(UnavailableKind::HardwareUnavailable);
        assert_eq!(kind(Audio), expected);
    } else {
        assert!(!map.availability(Audio).is_usable());
    }

    let session = count("(Get-Process -Id $PID).SessionId");
    let explorer = count(
        "@(Get-Process explorer -ErrorAction Ignore | Where-Object SessionId -eq (Get-Process -Id $PID).SessionId).Count",
    );
    println!("session: {session}, explorer processes: {explorer}");
    if session == 0 {
        for family in [Appbar, Overlay, Hotkey, Surfaces] {
            assert_eq!(
                kind(family),
                Some(UnavailableKind::UnsupportedSession),
                "{family:?}"
            );
        }
    } else {
        assert_eq!(kind(Appbar).is_none(), explorer > 0);
        assert_eq!(map.availability(Overlay), &Availability::Supported);
        assert_eq!(map.availability(Hotkey), &Availability::Supported);
        assert_eq!(map.availability(Surfaces), &Availability::Supported);
        assert!(!map.availability(DesktopLayer).is_usable());
        assert!(map.availability(Wallpaper).is_usable());
        let apps = count("@(Get-StartApps).Count");
        println!("applications: {apps}");
        assert_eq!(map.availability(Apps).is_usable(), apps > 0);
    }
    assert_eq!(map.availability(Network), &Availability::ReadOnly);
}
