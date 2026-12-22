//! Repository-authored synthetic checks, MIT licensed. No native UI is started.

use glint_macos::MacosAdapter;
use glint_platform::{
    Availability, CapabilityErrorCode, CapabilityId, CapabilityService, IntegrationEffect,
    UnavailableKind,
};

#[test]
fn reports_status_item_separately_but_does_not_make_it_usable() {
    let mut service = CapabilityService::new(MacosAdapter::new());
    service.refresh().unwrap();
    let snapshot = service.snapshot();

    let id = CapabilityId::parse("native.status-item.create").unwrap();
    let entry = snapshot.get(&id).unwrap();
    assert_eq!(entry.effect, IntegrationEffect::OsManagedSetting);
    assert!(entry.scope.is_none());
    let Availability::Unavailable { reason } = snapshot.availability(&id) else {
        panic!("the native item host is not wired");
    };
    assert_eq!(reason.kind(), UnavailableKind::NotAdvertised);
    let wallpaper = CapabilityId::parse("native.wallpaper.set").unwrap();
    assert_ne!(
        snapshot.availability(&id),
        snapshot.availability(&wallpaper),
        "the compiled but unwired item must not report a missing implementation"
    );
    assert_eq!(
        snapshot.require_writable(&id).unwrap_err().code(),
        CapabilityErrorCode::UnknownCapability
    );

    for unrelated in [
        "surface.panel",
        "host.transparent-overlay",
        "native.taskbar.modify",
    ] {
        let unrelated = CapabilityId::parse(unrelated).unwrap();
        assert!(snapshot.get(&unrelated).is_none());
    }
}
