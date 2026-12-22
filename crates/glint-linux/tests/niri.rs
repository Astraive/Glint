//! Original synthetic fixtures for LNX-011 under Glint's MIT license.

use glint_linux::compositors::{ProtocolObservation, niri};
use glint_linux::{LinuxAdapter, SessionDiscovery, SessionEnvironment, WaylandRegistry};
use glint_platform::{CapabilityError, CapabilityErrorCode};

const VERSION: &[u8] = include_bytes!("fixtures/niri/version.jsonl");
const SNAPSHOT: &[u8] = include_bytes!("fixtures/niri/workspaces.jsonl");
const EVENTS: &[u8] = include_bytes!("fixtures/niri/events.jsonl");

fn session(desktop: &str) -> SessionDiscovery {
    LinuxAdapter::discover_session(
        &SessionEnvironment {
            xdg_session_type: Some("wayland"),
            xdg_current_desktop: Some(desktop),
            niri_socket: (desktop == "niri").then_some("/synthetic/never-opened"),
            ..Default::default()
        },
        WaylandRegistry::NotObserved,
    )
}

fn provider() -> niri::Provider {
    niri::Provider::detect(&session("niri"), ProtocolObservation::Message(VERSION)).unwrap()
}

#[test]
fn niri_requires_its_version_reply_not_an_environment_hint_or_a_brand_in_the_string() {
    assert_eq!(provider().version(), "25.11 (fixture build)");
    let niri_session = session("niri");
    assert_eq!(
        niri::Provider::detect(&niri_session, ProtocolObservation::NotObserved)
            .unwrap_err()
            .code(),
        CapabilityErrorCode::TemporaryUnavailable
    );
    assert_eq!(
        niri::Provider::detect(&niri_session, ProtocolObservation::Message(SNAPSHOT))
            .unwrap_err()
            .code(),
        CapabilityErrorCode::AdapterFailure
    );
    assert_eq!(
        niri::Provider::detect(&session("sway"), ProtocolObservation::Message(VERSION),)
            .unwrap_err()
            .code(),
        CapabilityErrorCode::UnsupportedSession
    );
}

#[test]
fn snapshots_preserve_ids_shared_indices_nullable_metadata_and_distinct_focus() {
    let adapter = provider();
    let snapshot = adapter
        .workspace_snapshot(ProtocolObservation::Message(SNAPSHOT))
        .unwrap();
    assert_eq!(snapshot.len(), 2);
    assert_eq!((snapshot[0].id, snapshot[0].index), (37, 1));
    assert_eq!((snapshot[1].id, snapshot[1].index), (92, 1));
    assert_eq!(snapshot[0].name.as_deref(), Some("Focus"));
    assert_eq!(snapshot[1].name, None);
    assert_eq!(snapshot[0].output.as_deref(), Some("MOCK-A"));
    assert_eq!(snapshot[1].output.as_deref(), Some("MOCK-B"));
    assert!(snapshot[0].active && snapshot[0].focused && !snapshot[0].urgent);
    assert!(snapshot[1].active && !snapshot[1].focused && snapshot[1].urgent);

    let headless = b"{\"Ok\":{\"Workspaces\":[{\"id\":7,\"idx\":1,\"name\":null,\"output\":null,\"is_active\":true,\"is_focused\":false,\"is_urgent\":false}]}}\n";
    let headless = adapter
        .workspace_snapshot(ProtocolObservation::Message(headless))
        .unwrap();
    assert_eq!(headless[0].output, None);
    assert!(
        adapter
            .workspace_snapshot(ProtocolObservation::Message(
                b"{\"Ok\":{\"Workspaces\":[]}}\n"
            ))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn stream_preserves_replacement_activation_focus_and_urgency_events() {
    let adapter = provider();
    let events: Vec<_> = EVENTS
        .split_inclusive(|&byte| byte == b'\n')
        .map(|line| {
            adapter
                .workspace_event(ProtocolObservation::Message(line))
                .unwrap()
        })
        .collect();
    let Some(niri::WorkspaceEvent::WorkspacesChanged { workspaces }) = &events[0] else {
        panic!("expected a full workspace replacement");
    };
    assert_eq!(workspaces.len(), 3);
    assert_eq!(
        (workspaces[0].id, workspaces[1].id, workspaces[2].id),
        (37, 92, 107)
    );
    assert_eq!(workspaces[0].index, workspaces[1].index);
    assert!(workspaces[0].active && workspaces[0].focused);
    assert!(workspaces[1].active && !workspaces[1].focused);
    assert_eq!(
        events[1],
        Some(niri::WorkspaceEvent::WorkspaceActivated {
            id: 107,
            focused: false
        })
    );
    assert_eq!(
        events[2],
        Some(niri::WorkspaceEvent::WorkspaceActivated {
            id: 107,
            focused: true
        })
    );
    assert_eq!(
        events[3],
        Some(niri::WorkspaceEvent::WorkspaceUrgencyChanged {
            id: 92,
            urgent: false
        })
    );
    assert_eq!(events[4], None);
}

#[test]
fn failed_reply_or_incomplete_line_cannot_be_used_as_a_snapshot_or_event() {
    let adapter = provider();
    for bytes in [
        &SNAPSHOT[..SNAPSHOT.len() - 1],
        b"{\"Err\":\"synthetic reply failure\"}\n",
        b"{\"Ok\":{\"Workspaces\":[{\"id\":1}]}}\n",
        VERSION,
    ] {
        assert_eq!(
            adapter
                .workspace_snapshot(ProtocolObservation::Message(bytes))
                .unwrap_err()
                .code(),
            CapabilityErrorCode::AdapterFailure
        );
    }
    for bytes in [EVENTS, b"{\"WorkspaceActivated\":{\"id\":107}}\n", SNAPSHOT] {
        assert_eq!(
            adapter
                .workspace_event(ProtocolObservation::Message(bytes))
                .unwrap_err()
                .code(),
            CapabilityErrorCode::AdapterFailure
        );
    }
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
            niri::Provider::detect(&session("niri"), observation).unwrap_err(),
            failure
        );
        assert_eq!(
            adapter.workspace_snapshot(observation).unwrap_err(),
            failure
        );
        assert_eq!(adapter.workspace_event(observation).unwrap_err(), failure);
    }
}

#[test]
fn repeated_identity_is_rejected_but_repeated_indices_are_not() {
    let adapter = provider();
    let workspace = r#"{"id":37,"idx":1,"name":null,"output":null,"is_active":true,"is_focused":true,"is_urgent":false}"#;
    let snapshot = format!("{{\"Ok\":{{\"Workspaces\":[{workspace},{workspace}]}}}}\n");
    let event = format!("{{\"WorkspacesChanged\":{{\"workspaces\":[{workspace},{workspace}]}}}}\n");
    assert_eq!(
        adapter
            .workspace_snapshot(ProtocolObservation::Message(snapshot.as_bytes()))
            .unwrap_err()
            .code(),
        CapabilityErrorCode::AdapterFailure
    );
    assert_eq!(
        adapter
            .workspace_event(ProtocolObservation::Message(event.as_bytes()))
            .unwrap_err()
            .code(),
        CapabilityErrorCode::AdapterFailure
    );
}
