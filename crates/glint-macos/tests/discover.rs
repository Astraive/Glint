//! Repository-authored synthetic cases; licensed under the repository's MIT
//! license. No operating-system state, personal data or native Mac required.

use glint_macos::{MacosAdapter, MacosCapabilityFamily};
use glint_platform::{
    Availability, CapabilityErrorCode, CapabilityId, CapabilityService, CapabilitySnapshot,
    ErrorCategory, IntegrationEffect, UnavailableKind,
};
use serde_json::{Value, json};

#[test]
fn reports_each_family_as_not_advertised_and_serializes_a_deterministic_map() {
    use MacosCapabilityFamily::{
        Apps, Audio, Displays, OwnedWindows, Power, StatusItems, Wallpaper,
    };

    let report = MacosAdapter::new().discover();
    for family in [
        OwnedWindows,
        StatusItems,
        Wallpaper,
        Displays,
        Audio,
        Power,
        Apps,
    ] {
        let availability = report.availability(family);
        let Availability::Unavailable { reason } = availability else {
            panic!("{family:?} has no provider but was reported as {availability:?}");
        };
        assert_eq!(reason.kind(), UnavailableKind::NotAdvertised, "{family:?}");
        assert!(!reason.detail().is_empty());
    }

    let serialized = serde_json::to_string(&report).unwrap();
    let decoded: Value = serde_json::from_str(&serialized).unwrap();
    let keyed = decoded.as_object().unwrap();
    assert_eq!(keyed.len(), 7);
    for key in [
        "owned-windows",
        "status-items",
        "wallpaper",
        "displays",
        "audio",
        "power",
        "apps",
    ] {
        assert_eq!(keyed[key]["state"], json!("unavailable"), "{key}");
        assert_eq!(
            keyed[key]["reason"]["kind"],
            json!("not-advertised"),
            "{key}"
        );
    }
    assert_eq!(
        serialized,
        serde_json::to_string(&MacosAdapter::new().discover()).unwrap()
    );
}

#[test]
fn shared_service_only_receives_matching_registered_capabilities_with_no_usable_state() {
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
            ("native.status-item.create", OsManagedSetting),
            ("native.wallpaper.set", OsManagedSetting),
            ("system.audio.read", GlintOwnedUi),
            ("system.audio.write", OsManagedSetting),
            ("system.battery.read", GlintOwnedUi),
            ("system.power.shutdown", OsManagedSetting),
            ("system.power.sleep", OsManagedSetting),
            ("system.power.source.read", GlintOwnedUi),
        ]
    );

    for entry in snapshot.iter() {
        assert!(entry.scope.is_none());
        assert_not_advertised(snapshot, &entry.id);
    }

    let encoded = serde_json::to_string(snapshot).unwrap();
    assert_eq!(
        serde_json::from_str::<CapabilitySnapshot>(&encoded)
            .unwrap()
            // Themes do not get the user's accessibility settings with the capabilities.
            .with_accessibility(snapshot.accessibility()),
        *snapshot
    );
    assert!(service.refresh().unwrap().is_empty());
    assert_eq!(serde_json::to_string(service.snapshot()).unwrap(), encoded);
}

#[test]
fn unrelated_registry_ids_and_adapter_local_family_names_are_never_projected() {
    let mut service = CapabilityService::new(MacosAdapter::new());
    service.refresh().unwrap();
    let snapshot = service.snapshot();

    // Desktop windows and overlays are not generic Glint-owned window
    // lifecycle. Brightness isn't display enumeration. Showing a launcher
    // surface is not an app provider. Nor is an OS shell replacement scoped
    // status-item creation. Valid syntax alone does not make an SDK ID.
    for id in [
        "desktop.windows.list",
        "desktop.windows.focus",
        "host.transparent-overlay",
        "system.brightness.read",
        "system.brightness.write",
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
