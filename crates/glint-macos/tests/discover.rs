//! What the macOS adapter reports: the portable shape everywhere, and on macOS
//! that no family claims more than its provider can do. Repository-authored,
//! MIT licensed; no personal data.

use glint_macos::{MacosAdapter, MacosCapabilityFamily};
use glint_platform::{
    Availability, CapabilityErrorCode, CapabilityId, CapabilityService, CapabilitySnapshot,
    ErrorCategory, IntegrationEffect, UnavailableKind,
};
use serde_json::{Value, json};

fn kind(availability: &Availability) -> Option<UnavailableKind> {
    match availability {
        Availability::Unavailable { reason } => Some(reason.kind()),
        _ => None,
    }
}

#[test]
fn every_family_is_in_the_map_and_what_macos_keeps_to_itself_is_unavailable() {
    use MacosCapabilityFamily::{Displays, OwnedWindows, StatusItems, SystemToggles};

    let report = MacosAdapter::new().discover();
    let serialized: Value = serde_json::to_value(&report).unwrap();
    println!("{serialized:#}");
    assert_eq!(serialized.as_object().unwrap().len(), 11);
    // Control Center's switches have no public interface.
    assert_eq!(
        kind(report.availability(SystemToggles)),
        Some(UnavailableKind::UnsupportedPlatform)
    );
    assert_eq!(serialized["system-toggles"]["state"], json!("unavailable"));
    for family in [OwnedWindows, StatusItems, Displays] {
        assert_eq!(
            kind(report.availability(family)),
            Some(UnavailableKind::NotAdvertised),
            "{family:?}"
        );
    }
    // On another system there is no provider at all.
    #[cfg(not(target_os = "macos"))]
    for family in MacosCapabilityFamily::ALL {
        assert!(!report.availability(family).is_usable(), "{family:?}");
    }
    #[cfg(target_os = "macos")]
    for family in [
        MacosCapabilityFamily::Audio,
        MacosCapabilityFamily::Battery,
        MacosCapabilityFamily::PowerSource,
        MacosCapabilityFamily::PowerActions,
        MacosCapabilityFamily::Apps,
    ] {
        assert_ne!(
            kind(report.availability(family)),
            Some(UnavailableKind::NotAdvertised),
            "{family:?}"
        );
    }
}

#[test]
fn the_shared_service_receives_the_registered_capabilities_of_the_families() {
    use IntegrationEffect::{GlintOwnedUi, OsManagedSetting};

    let mut service = CapabilityService::new(MacosAdapter::new());
    service.refresh().unwrap();
    let snapshot = service.snapshot();
    assert_eq!(snapshot.adapter(), "macos");
    assert!(snapshot.adapter_error().is_none());
    let advertised = snapshot
        .iter()
        .map(|cap| (cap.id.as_str(), cap.effect))
        .collect::<Vec<_>>();
    assert_eq!(
        advertised,
        [
            ("desktop.windows.focus", OsManagedSetting),
            ("desktop.windows.list", GlintOwnedUi),
            ("native.status-item.create", OsManagedSetting),
            ("native.wallpaper.set", OsManagedSetting),
            ("system.audio.read", GlintOwnedUi),
            ("system.audio.write", OsManagedSetting),
            ("system.battery.read", GlintOwnedUi),
            ("system.bluetooth.toggle", OsManagedSetting),
            ("system.brightness.write", OsManagedSetting),
            ("system.network.toggle", OsManagedSetting),
            ("system.power.shutdown", OsManagedSetting),
            ("system.power.sleep", OsManagedSetting),
            ("system.power.source.read", GlintOwnedUi),
        ]
    );

    for entry in snapshot.iter() {
        assert!(entry.scope.is_none());
    }

    let encoded = serde_json::to_string(snapshot).unwrap();
    assert_eq!(
        serde_json::from_str::<CapabilitySnapshot>(&encoded)
            .unwrap()
            // Themes do not get the user's accessibility settings with the capabilities.
            .with_accessibility(snapshot.accessibility()),
        *snapshot
    );
    #[cfg(not(target_os = "macos"))]
    {
        assert!(service.refresh().unwrap().is_empty());
        assert_eq!(serde_json::to_string(service.snapshot()).unwrap(), encoded);
    }
}

#[test]
fn unrelated_registry_ids_and_adapter_local_family_names_are_never_projected() {
    let mut service = CapabilityService::new(MacosAdapter::new());
    service.refresh().unwrap();
    let snapshot = service.snapshot();

    // Overlays are not generic Glint-owned window lifecycle. Brightness isn't
    // display enumeration. Showing a launcher
    // surface is not an app provider. Nor is an OS shell replacement scoped
    // status-item creation. Valid syntax alone does not make an SDK ID.
    for id in [
        "host.transparent-overlay",
        "system.brightness.read",
        "surface.launcher",
        "native.taskbar.modify",
        "host.displays",
        "native.apps.list",
        "host.owned-windows",
    ] {
        let id = CapabilityId::parse(id).unwrap();
        assert!(snapshot.get(&id).is_none(), "{id}");
        assert_not_advertised(snapshot, &id);
    }
}

fn assert_not_advertised(snapshot: &CapabilitySnapshot, id: &CapabilityId) {
    let Availability::Unavailable { reason } = snapshot.availability(id) else {
        panic!("{id} has no provider");
    };
    assert_eq!(reason.kind(), UnavailableKind::NotAdvertised, "{id}");
    for error in [
        snapshot.require(id).unwrap_err(),
        snapshot.require_writable(id).unwrap_err(),
    ] {
        assert_eq!(error.code(), CapabilityErrorCode::UnknownCapability, "{id}");
        assert_eq!(error.category(), ErrorCategory::Unsupported, "{id}");
    }
}

/// A11Y-004: what the user set under Accessibility, Display, beside what the
/// system's own tool says. A setting nobody touched is not in its answer.
#[cfg(target_os = "macos")]
#[test]
fn the_adapter_reads_the_accessibility_settings() {
    use glint_platform::CapabilityAdapter;

    let says = |key: &str| {
        let output = std::process::Command::new("/usr/bin/defaults")
            .args(["read", "com.apple.universalaccess", key])
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).trim() == "1"
    };
    let seen = MacosAdapter::new().accessibility();
    println!("{seen:?}");
    assert_eq!(seen.reduced_motion, says("reduceMotion"));
    assert_eq!(seen.more_contrast, says("increaseContrast"));
    assert_eq!(seen.text_percent, 100);
}
