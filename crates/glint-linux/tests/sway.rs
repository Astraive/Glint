//! Original synthetic fixtures for LNX-011 under Glint's MIT license.

use glint_linux::compositors::{ProtocolObservation, sway};
use glint_linux::{LinuxAdapter, SessionDiscovery, SessionEnvironment, WaylandRegistry};
use glint_platform::{CapabilityError, CapabilityErrorCode};

const VERSION: &[u8] = include_bytes!("fixtures/sway/version.json");
const SNAPSHOT: &[u8] = include_bytes!("fixtures/sway/workspaces.json");
const FOCUS: &[u8] = include_bytes!("fixtures/sway/focus.json");
const RELOAD: &[u8] = include_bytes!("fixtures/sway/reload.json");

fn frame(kind: u32, payload: &[u8]) -> Vec<u8> {
    let mut frame = b"i3-ipc".to_vec();
    frame.extend(u32::try_from(payload.len()).unwrap().to_ne_bytes());
    frame.extend(kind.to_ne_bytes());
    frame.extend_from_slice(payload);
    frame
}

fn session(kind: &str, desktop: &str) -> SessionDiscovery {
    LinuxAdapter::discover_session(
        &SessionEnvironment {
            xdg_session_type: Some(kind),
            xdg_current_desktop: Some(desktop),
            sway_sock: Some("/synthetic/never-opened"),
            ..Default::default()
        },
        WaylandRegistry::NotObserved,
    )
}

fn provider() -> sway::Provider {
    sway::Provider::detect(
        &session("wayland", "sway"),
        ProtocolObservation::Message(&frame(7, VERSION)),
    )
    .unwrap()
}

#[test]
fn sway_version_reply_not_the_shared_i3_magic_selects_the_provider() {
    let sway = provider();
    assert_eq!(sway.version(), (1, 11, 0));

    let session = session("wayland", "sway");
    let i3 = br#"{"variant":"i3","major":4,"minor":24,"patch":0}"#;
    for payload in [i3.as_slice(), br#"{"major":1,"minor":11,"patch":0}"#] {
        let err =
            sway::Provider::detect(&session, ProtocolObservation::Message(&frame(7, payload)))
                .unwrap_err();
        assert_eq!(err.code(), CapabilityErrorCode::UnsupportedSession);
    }
}

#[test]
fn session_hints_are_neither_proof_nor_overridden_by_a_reply_in_x11() {
    let err = sway::Provider::detect(
        &session("wayland", "sway"),
        ProtocolObservation::NotObserved,
    )
    .unwrap_err();
    assert_eq!(err.code(), CapabilityErrorCode::TemporaryUnavailable);
    let err = sway::Provider::detect(
        &session("x11", "sway"),
        ProtocolObservation::Message(&frame(7, VERSION)),
    )
    .unwrap_err();
    assert_eq!(err.code(), CapabilityErrorCode::UnsupportedSession);
}

#[test]
fn snapshot_preserves_workspace_ids_number_and_seat_focus_separate_from_visibility() {
    let adapter = provider();
    let snapshot = adapter
        .workspace_snapshot(ProtocolObservation::Message(&frame(1, SNAPSHOT)))
        .unwrap();
    assert_eq!(snapshot.len(), 2);
    assert_eq!((snapshot[0].id, snapshot[0].number), (37, 3));
    assert_eq!(snapshot[0].name, "3: Focus");
    assert_eq!(snapshot[0].output.as_deref(), Some("MOCK-A"));
    assert!(snapshot[0].focused && snapshot[0].visible && !snapshot[0].urgent);
    assert_eq!((snapshot[1].id, snapshot[1].number), (92, -1));
    assert_eq!(snapshot[1].output.as_deref(), Some("MOCK-B"));
    assert!(!snapshot[1].focused && snapshot[1].visible && snapshot[1].urgent);
    assert!(
        adapter
            .workspace_snapshot(ProtocolObservation::Message(&frame(1, b"[]")))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn parses_focus_and_reload_events_without_guessing_snapshot_state() {
    let adapter = provider();
    let focus = adapter
        .workspace_event(ProtocolObservation::Message(&frame(0x8000_0000, FOCUS)))
        .unwrap()
        .unwrap();
    assert_eq!(focus.change, sway::WorkspaceChange::Focus);
    assert_eq!(focus.old.unwrap().id, 37);
    let current = focus.current.unwrap();
    assert_eq!((current.id, current.name.as_str()), (92, "Reading"));
    assert_eq!(current.output.as_deref(), Some("MOCK-B"));

    let reload = adapter
        .workspace_event(ProtocolObservation::Message(&frame(0x8000_0000, RELOAD)))
        .unwrap()
        .unwrap();
    assert_eq!(reload.change, sway::WorkspaceChange::Reload);
    assert!(reload.old.is_none() && reload.current.is_none());

    let output_event = frame(0x8000_0001, br#"{"change":"unspecified"}"#);
    assert_eq!(
        adapter
            .workspace_event(ProtocolObservation::Message(&output_event))
            .unwrap(),
        None
    );
}

#[test]
fn wrong_record_kind_or_incomplete_fixture_is_a_failure_not_a_snapshot() {
    let adapter = provider();
    let snapshot = frame(1, SNAPSHOT);
    let invalid = frame(1, br#"[{"id":3,"name":"incomplete"}]"#);
    for bytes in [
        &snapshot[..snapshot.len() - 1],
        &frame(7, VERSION),
        &invalid,
    ] {
        let err = adapter
            .workspace_snapshot(ProtocolObservation::Message(bytes))
            .unwrap_err();
        assert_eq!(err.code(), CapabilityErrorCode::AdapterFailure);
    }
    assert_eq!(
        adapter
            .workspace_event(ProtocolObservation::Message(&snapshot))
            .unwrap_err()
            .code(),
        CapabilityErrorCode::AdapterFailure
    );
}

#[test]
fn observation_errors_are_preserved_for_detection_snapshots_and_events() {
    let adapter = provider();
    for code in [
        CapabilityErrorCode::UnsupportedSession,
        CapabilityErrorCode::PermissionDenied,
        CapabilityErrorCode::TemporaryUnavailable,
        CapabilityErrorCode::Timeout,
        CapabilityErrorCode::AdapterFailure,
    ] {
        let failure = CapabilityError::new(code, None, "synthetic observation failed");
        let observation = ProtocolObservation::Failed(&failure);
        assert_eq!(
            sway::Provider::detect(&session("wayland", "sway"), observation).unwrap_err(),
            failure
        );
        assert_eq!(
            adapter.workspace_snapshot(observation).unwrap_err(),
            failure
        );
        assert_eq!(adapter.workspace_event(observation).unwrap_err(), failure);
    }
}
