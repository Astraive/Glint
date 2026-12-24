//! MAC-008: audio, power and applications. The texts of `pmset` are synthetic;
//! on macOS the providers also ask the Mac that runs the test, changes of the
//! volume are put back, and one application is started and ended. A hosted
//! virtual Mac is no evidence for a real one.

use glint_macos::power;
use glint_platform::CapabilityErrorCode;

#[test]
fn the_answers_of_pmset_become_states() {
    let on_battery = "Now drawing from 'Battery Power'\n \
         -InternalBattery-0 (id=1)\t85%; discharging; 4:12 remaining present: true\n";
    let status = power::parse(on_battery).unwrap();
    let battery = status.battery.unwrap();
    assert!(!status.on_mains);
    assert_eq!((battery.percent(), battery.charging()), (85, false));

    let charging = "Now drawing from 'AC Power'\n \
         -InternalBattery-0 (id=1)\t9%; charging; (no estimate) present: true\n";
    let status = power::parse(charging).unwrap();
    let battery = status.battery.unwrap();
    assert!(status.on_mains);
    assert_eq!((battery.percent(), battery.charging()), (9, true));

    // A desktop Mac, and one with a backup power supply beside it.
    let desk = power::parse("Now drawing from 'AC Power'\n").unwrap();
    assert_eq!((desk.on_mains, desk.battery), (true, None));
    let backup = "Now drawing from 'AC Power'\n -Backup UPS (id=2)\t100%; charged;\n";
    assert_eq!(power::parse(backup).unwrap().battery, None);

    for text in [
        "",
        "pmset: usage",
        "Now drawing from 'AC Power'\n -InternalBattery-0 (id=1)\t?;",
    ] {
        let error = power::parse(text).unwrap_err();
        assert_eq!(error.code(), CapabilityErrorCode::AdapterFailure, "{text}");
    }
}

#[cfg(target_os = "macos")]
mod on_this_mac {
    use std::path::Path;
    use std::process::Command;
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    use glint_events::Topic;
    use glint_macos::MacosSystem;
    use glint_platform::CapabilityErrorCode;
    use glint_system::native::{AudioBackend, SystemBackend};

    fn text(program: &str, args: &[&str]) -> String {
        let output = Command::new(program).args(args).output().unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    #[test]
    fn the_volume_is_read_changed_and_watched_or_the_device_is_missing() {
        let before = match MacosSystem.volume() {
            Ok(volume) => volume,
            Err(error) => {
                println!("no volume here, so none was changed: {error}");
                assert_eq!(error.code(), CapabilityErrorCode::HardwareUnavailable);
                return;
            }
        };
        println!("volume before: {before:?}");
        let (sender, woken) = mpsc::channel();
        let changed = Arc::new(move || {
            let _ = sender.send(());
        });
        let watch = MacosSystem.watch(Topic::Audio, changed).unwrap();
        let wanted = if before.percent() > 50 { 30 } else { 60 };
        let now = MacosSystem.set_volume(Some(wanted), None).unwrap();
        println!("volume set to {wanted}: {now:?}");
        let event = woken.recv_timeout(Duration::from_secs(20));
        MacosSystem
            .set_volume(Some(before.percent()), None)
            .unwrap();
        assert!(now.percent().abs_diff(wanted) <= 1, "{now:?}");
        assert!(event.is_ok(), "the change was no event");
        drop(watch);
    }

    #[test]
    fn power_matches_the_system_profiler() {
        println!("{}", text("/usr/bin/pmset", &["-g", "batt"]));
        let hardware = text("/usr/sbin/system_profiler", &["SPPowerDataType"]);
        let battery = MacosSystem.battery();
        println!("battery: {battery:?}, mains: {:?}", MacosSystem.on_mains());
        assert_eq!(battery.is_ok(), hardware.contains("State of Charge"));
        if let Err(error) = battery {
            assert_eq!(error.code(), CapabilityErrorCode::HardwareUnavailable);
        }
        assert!(MacosSystem.on_mains().is_ok());
    }

    #[test]
    fn a_power_log_that_ends_is_opened_again() {
        let logs = || -> Vec<String> {
            let parent = std::process::id().to_string();
            text("/usr/bin/pgrep", &["-P", &parent, "-f", "pmset -g pslog"])
                .lines()
                .map(str::to_owned)
                .collect()
        };
        let (sender, woken) = mpsc::channel();
        let changed = Arc::new(move || {
            let _ = sender.send(());
        });
        let watch = MacosSystem.watch(Topic::Battery, changed).unwrap();
        let first = logs();
        assert_eq!(first.len(), 1, "{first:?}");
        text("/bin/kill", &[&first[0]]);
        // The first one may print late, so an event alone proves no restart.
        let restarted = (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(200));
            let now = logs();
            now.len() == 1 && now != first
        });
        assert!(restarted, "{:?}", logs());
        assert!(woken.recv_timeout(Duration::from_secs(20)).is_ok());
        drop(watch);
        assert!(logs().is_empty());
    }

    #[test]
    fn an_installed_application_starts_and_nothing_else_does() {
        let applications = MacosSystem.applications();
        println!("{} applications", applications.len());
        let calculator = applications
            .iter()
            .find(|application| application.name == "Calculator")
            .expect("macOS comes with a calculator");
        for path in ["/bin/ls", "/Applications/Missing.app", "-h"] {
            let error = MacosSystem.launch(Path::new(path)).unwrap_err();
            assert_eq!(error.code(), CapabilityErrorCode::InvalidState, "{path}");
        }
        MacosSystem.launch(&calculator.path).unwrap();
        let running = (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(200));
            !text("/usr/bin/pgrep", &["-x", "Calculator"]).is_empty()
        });
        text("/usr/bin/pkill", &["-x", "Calculator"]);
        assert!(running, "it did not start");
    }
}
