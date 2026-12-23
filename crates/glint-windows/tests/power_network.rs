//! WIN-007 on the real session. The expected values come from PowerShell, not
//! from the calls the providers use.
#![cfg(windows)]

mod support;

use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use glint_events::{SystemEvent, Topic};
use glint_platform::CapabilityErrorCode;
use glint_system::native::SystemBackend;
use glint_windows::{NetworkLabel, WindowsSystem};
use support::powershell;

#[test]
fn battery_and_power_source_match_the_host() {
    let batteries = powershell("@(Get-CimInstance Win32_Battery).Count");
    let battery = WindowsSystem.read(Topic::Battery);
    println!("batteries: {batteries}, reading: {battery:?}");
    if batteries == "0" {
        assert_eq!(
            battery.unwrap_err().code(),
            CapabilityErrorCode::HardwareUnavailable
        );
        assert!(WindowsSystem.on_mains().unwrap());
        return;
    }
    let Ok(SystemEvent::Battery(battery)) = battery else {
        panic!("a battery without a level");
    };
    let charge: i32 = powershell("(Get-CimInstance Win32_Battery | Measure-Object EstimatedChargeRemaining -Average).Average")
        .parse()
        .unwrap();
    assert!(
        (charge - i32::from(battery.percent())).abs() <= 2,
        "{charge}"
    );
}

#[test]
fn connectivity_matches_the_host_and_the_name_needs_its_grant() {
    let online = powershell(
        "@(Get-NetConnectionProfile | Where-Object { $_.IPv4Connectivity -eq 'Internet' \
         -or $_.IPv6Connectivity -eq 'Internet' }).Count -gt 0",
    );
    let state = WindowsSystem.network(NetworkLabel::Withheld).unwrap();
    println!("online: {}", state.online);
    assert_eq!(state.online.to_string(), online.to_lowercase());
    assert_eq!(state.label, None);
    assert_eq!(
        WindowsSystem.read(Topic::Network),
        Ok(SystemEvent::Network {
            online: state.online
        })
    );

    // The name itself is not printed.
    let names = powershell("(Get-NetConnectionProfile).Name");
    let named = WindowsSystem.network(NetworkLabel::Granted).unwrap();
    let label = named.label.expect("a connected network has a name");
    assert!(names.lines().any(|name| name.trim() == label));
}

/// Windows reports the state once to every new listener, which shows that its
/// events arrive. Nothing here changes the power or the network.
#[test]
fn windows_wakes_the_watches() {
    for topic in [Topic::Battery, Topic::Network] {
        let (sender, woken) = mpsc::channel();
        let changed = Arc::new(move || {
            let _ = sender.send(());
        });
        let watch = WindowsSystem.watch(topic, changed).unwrap();
        woken
            .recv_timeout(Duration::from_secs(20))
            .unwrap_or_else(|_| panic!("no event for {topic:?}"));
        drop(watch);
        while woken.try_recv().is_ok() {}
        // The channel is closed: nothing holds the listener any more.
        assert_eq!(woken.recv(), Err(mpsc::RecvError));
    }
}
