//! Golden JSON fixtures: the typed values serialize to exactly the
//! committed wire format, and the committed files decode back to them.

use std::path::Path;

use glint_ipc::codec::{decode_client_frame, decode_server_frame};
use glint_ipc::{
    ActiveInfo, CapabilitySummary, ClientFrame, ConfigSummary, CoreSnapshot, Delta, ErrorCode,
    GlintRequest, Hello, IpcError, OperationErrorKind, OperationFailure, PackageInfo,
    RequestEnvelope, ResponseBody, ResponseEnvelope, ServerFrame, SnapshotReply, StateSummary,
    StatusReply, StreamEvent, SurfaceFallback, SurfacePermission, SurfaceResolution,
    ThemeActivationReply, ThemeSummary, VersionRange, WarningInfo, Welcome,
};
use serde_json::Value;

fn fixture(name: &str) -> (Vec<u8>, Value) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(format!("{name}.json"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let value = serde_json::from_slice(&bytes).unwrap();
    (bytes, value)
}

fn client(name: &str, frame: &ClientFrame) {
    let (bytes, expected) = fixture(name);
    assert_eq!(serde_json::to_value(frame).unwrap(), expected, "{name}");
    assert_eq!(&decode_client_frame(&bytes).unwrap(), frame, "{name}");
}

fn server(name: &str, frame: &ServerFrame) {
    let (bytes, expected) = fixture(name);
    assert_eq!(serde_json::to_value(frame).unwrap(), expected, "{name}");
    assert_eq!(&decode_server_frame(&bytes).unwrap(), frame, "{name}");
}

fn ready_snapshot() -> CoreSnapshot {
    let mut snapshot = CoreSnapshot::new(4242);
    snapshot.apply(&Delta::Lifecycle {
        state: "ready".into(),
    });
    snapshot.apply(&Delta::Daemon {
        status: "serving".into(),
    });
    snapshot.apply(&Delta::Booted {
        state: StateSummary::new(4, 1, false),
        config: ConfigSummary::new("absent", 0, true),
        capabilities: CapabilitySummary::new("headless", 1, 0, 0, None),
        theme: Box::new(
            ThemeSummary::bundled("official.default", "1.0.0", "no-active-theme")
                .with_surfaces(vec!["panel".into()], Vec::new()),
        ),
    });
    snapshot.apply(&Delta::Warning {
        warning: WarningInfo::new(
            "select-theme",
            "GLINT_CORE_WARN_THEME_FALLBACK",
            "no-active-theme: no profile is active",
        ),
    });
    snapshot
}

#[test]
fn client_frames_match_their_fixtures() {
    client(
        "hello",
        &ClientFrame::Hello(Hello::new(VersionRange::new(1, 1), "glint-cli/0.0.0")),
    );
    client(
        "request-get-status",
        &ClientFrame::Request(RequestEnvelope::new("r1", 1, GlintRequest::GetStatus)),
    );
    client("goodbye", &ClientFrame::Goodbye);
    client(
        "request-theme-use",
        &ClientFrame::Request(RequestEnvelope::new(
            "r4",
            1,
            GlintRequest::ThemeUse {
                theme: "dev.example.midnight".into(),
            },
        )),
    );
}

const DIGEST: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const PREVIOUS: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

#[test]
fn theme_operation_frames_match_their_fixtures() {
    let package = PackageInfo::new(
        "dev.example.midnight",
        "1.2.0",
        DIGEST,
        "local",
        "local-archive",
        "/fixtures/midnight.glint",
        2048,
        1_790_000_000,
        false,
    );
    server(
        "response-theme-activated",
        &ServerFrame::Response(ResponseEnvelope::ok(
            "r4",
            1,
            ResponseBody::ThemeActivated(Box::new(ThemeActivationReply::new(
                package,
                ActiveInfo::new("default", DIGEST, 3),
                Some(ActiveInfo::new("default", PREVIOUS, 2)),
                false,
            ))),
        )),
    );
    server(
        "response-operation-failed",
        &ServerFrame::Response(ResponseEnvelope::error(
            Some("r5".into()),
            1,
            IpcError::operation_failed(
                OperationFailure::new("GLINT_INSTALL_NOT_INSTALLED", OperationErrorKind::NotFound)
                    .with_detail("installCode", "GLINT_INSTALL_NOT_INSTALLED"),
                "no installed theme matches \"dev.example.missing\"",
            ),
        )),
    );
    server(
        "event-delta-theme",
        &ServerFrame::Event {
            event: StreamEvent::Delta {
                sequence: 20,
                delta: Delta::Theme {
                    theme: Box::new(ThemeSummary::bundled(
                        "official.default",
                        "1.0.0",
                        "no-active-theme",
                    )),
                },
            },
        },
    );
}

#[test]
fn operation_failures_keep_permission_and_unsupported_categories() {
    let denied = IpcError::operation_failed(
        OperationFailure::new("GLINT_INSTALL_IO", OperationErrorKind::PermissionDenied),
        "denied",
    );
    assert_eq!(denied.code(), ErrorCode::OperationFailed);
    assert_eq!(
        denied.category(),
        glint_ipc::ErrorCategory::PermissionDenied
    );
    let missing = IpcError::operation_failed(
        OperationFailure::new("GLINT_INSTALL_NOT_INSTALLED", OperationErrorKind::NotFound),
        "missing",
    );
    assert_eq!(missing.category(), glint_ipc::ErrorCategory::Failure);
    // Errors without an operation omit the field on the wire.
    let plain = serde_json::to_value(IpcError::new(ErrorCode::Timeout, "slow")).unwrap();
    assert!(plain.get("operation").is_none());
}

#[test]
fn server_frames_match_their_fixtures() {
    server(
        "welcome",
        &ServerFrame::Welcome(Welcome::new(1, "glint-daemon/0.0.0")),
    );
    server(
        "response-status",
        &ServerFrame::Response(ResponseEnvelope::ok(
            "r1",
            1,
            ResponseBody::Status(StatusReply::new("ready", "serving", 4242, 17)),
        )),
    );
    let counts = serde_json::from_value(serde_json::json!({
        "refused_busy": 1, "refused_client_limit": 2, "refused_user": 3, "timed_out": 4,
    }))
    .unwrap();
    server(
        "response-status-connections",
        &ServerFrame::Response(ResponseEnvelope::ok(
            "r1",
            1,
            ResponseBody::Status(
                StatusReply::new("ready", "serving", 4242, 17).with_connections(counts),
            ),
        )),
    );
    server(
        "response-unknown-request",
        &ServerFrame::Response(ResponseEnvelope::error(
            Some("r2".into()),
            1,
            IpcError::new(
                ErrorCode::UnknownRequest,
                "unknown request type \"run-command\"",
            ),
        )),
    );
    server(
        "response-version-unsupported",
        &ServerFrame::Response(ResponseEnvelope::error(
            None,
            1,
            IpcError::new(
                ErrorCode::VersionUnsupported,
                "client speaks API 2..=3, server speaks 1..=1",
            ),
        )),
    );
    server(
        "response-subscribed",
        &ServerFrame::Response(ResponseEnvelope::ok(
            "r3",
            1,
            ResponseBody::Subscribed(Box::new(SnapshotReply::new(17, ready_snapshot()))),
        )),
    );
    server(
        "event-delta-lifecycle",
        &ServerFrame::Event {
            event: StreamEvent::Delta {
                sequence: 18,
                delta: Delta::Lifecycle {
                    state: "stopping".into(),
                },
            },
        },
    );
    server(
        "event-delta-shutdown-started",
        &ServerFrame::Event {
            event: StreamEvent::Delta {
                sequence: 19,
                delta: Delta::ShutdownStarted {
                    reason: "requested".into(),
                },
            },
        },
    );
    server(
        "event-heartbeat",
        &ServerFrame::Event {
            event: StreamEvent::Heartbeat { sequence: 19 },
        },
    );
    server(
        "event-closed",
        &ServerFrame::Event {
            event: StreamEvent::Closed {
                sequence: 19,
                reason: "stopped".into(),
            },
        },
    );
}

#[test]
fn every_error_code_has_a_stable_wire_name() {
    for code in ErrorCode::ALL {
        let wire = serde_json::to_value(code).unwrap();
        assert_eq!(wire, Value::String(code.as_str().to_owned()));
        assert!(code.as_str().starts_with("GLINT_IPC_"));
        let back: ErrorCode = serde_json::from_value(wire).unwrap();
        assert_eq!(back, *code);
    }
}

#[test]
fn every_request_type_is_listed_and_round_trips() {
    let all = [
        GlintRequest::Ping,
        GlintRequest::GetStatus,
        GlintRequest::GetSnapshot,
        GlintRequest::GetState,
        GlintRequest::GetConfig,
        GlintRequest::GetCapabilities,
        GlintRequest::GetTheme,
        GlintRequest::Subscribe,
        GlintRequest::Shutdown,
        GlintRequest::ThemeList,
        GlintRequest::ThemeImport {
            path: "/fixtures/midnight.glint".into(),
            reviewed: None,
            origin: None,
        },
        GlintRequest::ThemeReview(glint_ipc::ReviewTarget::Path(
            "/fixtures/midnight.glint".into(),
        )),
        GlintRequest::ThemePin {
            theme: "dev.example.midnight".into(),
            pinned: true,
        },
        GlintRequest::ThemeUse {
            theme: "default".into(),
        },
        GlintRequest::ThemeRemove {
            theme: "dev.example.midnight".into(),
            fallback: false,
        },
        GlintRequest::ThemeExport {
            theme: "dev.example.midnight".into(),
            destination: "/fixtures/out.glint".into(),
        },
        GlintRequest::SafeMode,
        GlintRequest::RecoverApply,
        GlintRequest::ProfileList,
        GlintRequest::ProfileCreate {
            profile: "work".into(),
            theme: None,
        },
        GlintRequest::ProfileSetSurface {
            profile: "work".into(),
            surface: "dock".into(),
            theme: Some("dev.example.midnight".into()),
        },
        GlintRequest::ProfileInspect {
            profile: "work".into(),
            document: None,
        },
        GlintRequest::ProfileSave {
            revision: 3,
            document: serde_json::json!({ "schemaVersion": 1, "id": "work", "name": "Work" }),
        },
        GlintRequest::ProfileUse {
            profile: "work".into(),
        },
        GlintRequest::ManagerOpen,
        GlintRequest::ProfileExport {
            profile: "work".into(),
            embed: Vec::new(),
            destination: None,
        },
        GlintRequest::ThemeRevert,
        GlintRequest::ThemeUpdate {
            theme: "dev.example.midnight".into(),
            package: None,
            approval: None,
        },
        GlintRequest::PermissionList,
        GlintRequest::PermissionRevoke {
            theme: "dev.example.midnight".into(),
            capability: "system.audio.write".into(),
            profile: None,
        },
    ];
    assert_eq!(all.len(), GlintRequest::TYPES.len());
    for request in all {
        let value = serde_json::to_value(&request).unwrap();
        assert_eq!(value["type"], request.type_name());
        assert!(GlintRequest::TYPES.contains(&request.type_name()));
        let back: GlintRequest = serde_json::from_value(value).unwrap();
        assert_eq!(back, request);
        assert_eq!(
            request.is_operation(),
            request.type_name().starts_with("theme-")
                || request.type_name().starts_with("profile-")
                || request.type_name().starts_with("permission-")
                || matches!(
                    request.type_name(),
                    "safe-mode" | "recover-apply" | "manager-open"
                ),
            "{}",
            request.type_name()
        );
    }
}

#[test]
fn capability_advice_is_an_optional_v1_response_extension() {
    use glint_ipc::{
        CapabilityNotice, CapabilityNoticeRole, CapabilityNoticeStatus, ThemeImportReply,
    };
    use serde::{Deserialize, Serialize};

    // Frozen pre-CAP-003 v1 payloads: exact original fields; unknown response
    // fields are ignored as allowed by ADR 0010 §6.
    #[derive(Serialize, Deserialize)]
    struct LegacyActivation {
        package: PackageInfo,
        active: ActiveInfo,
        previous: Option<ActiveInfo>,
        safe_mode: bool,
    }
    #[derive(Serialize, Deserialize)]
    struct LegacyImport {
        package: PackageInfo,
        already_installed: bool,
        active: Option<ActiveInfo>,
    }

    let (_, frame) = fixture("response-theme-activated");
    let old_activation = frame["result"]["ok"]["payload"].clone();
    let old_import = serde_json::json!({"package": old_activation["package"], "already_installed": false, "active": null});
    let mut activation: ThemeActivationReply =
        serde_json::from_value(old_activation.clone()).unwrap();
    let mut import: ThemeImportReply = serde_json::from_value(old_import.clone()).unwrap();
    assert!(activation.capability_notices.is_empty() && import.capability_notices.is_empty());
    let notice = CapabilityNotice {
        id: "surface.panel".into(),
        role: CapabilityNoticeRole::Optional,
        status: CapabilityNoticeStatus::Disabled,
        reason: "permission-required".into(),
    };
    activation.capability_notices.push(notice.clone());
    import.capability_notices.push(notice);
    let a = serde_json::to_vec(&activation).unwrap();
    let i = serde_json::to_vec(&import).unwrap();
    assert_eq!(
        serde_json::to_value(serde_json::from_slice::<LegacyActivation>(&a).unwrap()).unwrap(),
        old_activation
    );
    assert_eq!(
        serde_json::to_value(serde_json::from_slice::<LegacyImport>(&i).unwrap()).unwrap(),
        old_import
    );
    assert_eq!(
        serde_json::from_slice::<ThemeActivationReply>(&a).unwrap(),
        activation
    );
    assert_eq!(
        serde_json::from_slice::<ThemeImportReply>(&i).unwrap(),
        import
    );
}

/// The origin of a downloaded package (SRC-005) is optional: a request of an
/// older client decodes, and one without it looks as before.
#[test]
fn the_origin_of_an_import_is_optional() {
    let old = serde_json::json!({
        "type": "theme-import", "payload": { "path": "/fixtures/midnight.glint" }
    });
    let request: GlintRequest = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(serde_json::to_value(&request).unwrap(), old);

    let request = GlintRequest::ThemeImport {
        path: "/fixtures/midnight.glint".into(),
        reviewed: None,
        origin: Some(glint_ipc::ImportOrigin::Registry {
            name: "official".into(),
            url: "https://library.example/themes.git".into(),
        }),
    };
    let wire = serde_json::to_value(&request).unwrap();
    assert_eq!(
        wire["payload"]["origin"],
        serde_json::json!({
            "kind": "registry", "name": "official", "url": "https://library.example/themes.git"
        })
    );
    assert_eq!(
        serde_json::from_value::<GlintRequest>(wire).unwrap(),
        request
    );
}

/// INS-008: without an approval the request only looks, and says so to whoever
/// asks whether it changes something.
#[test]
fn an_update_changes_something_only_with_an_approval() {
    let look = serde_json::json!({
        "type": "theme-update",
        "payload": {
            "theme": "dev.example.midnight",
            "package": {
                "path": "/fixtures/midnight.glint",
                "origin": { "kind": "artifact-url", "url": "https://example.org/midnight.glint" }
            }
        }
    });
    let request: GlintRequest = serde_json::from_value(look.clone()).unwrap();
    assert!(!request.changes_state());
    assert_eq!(serde_json::to_value(&request).unwrap(), look);

    let mut approved = look;
    approved["payload"]["approval"] =
        serde_json::json!({ "digest": "ab", "permissions": ["system.audio.write"] });
    let request: GlintRequest = serde_json::from_value(approved.clone()).unwrap();
    assert!(request.changes_state());
    assert_eq!(serde_json::to_value(&request).unwrap(), approved);
}

/// The taxonomy class (INS-006) is optional too: older cores omit it, and it
/// is only sent when there is one.
#[test]
fn the_failure_class_is_optional() {
    let old = ThemeSummary::bundled("official.default", "1.0.0", "integrity-failed");
    let wire = serde_json::to_value(&old).unwrap();
    assert!(wire.get("failure").is_none());
    assert_eq!(serde_json::from_value::<ThemeSummary>(wire).unwrap(), old);
    let theme = old.with_failure(Some("hash-mismatch"));
    let wire = serde_json::to_value(&theme).unwrap();
    assert_eq!(wire["failure"], "hash-mismatch");
    assert_eq!(serde_json::from_value::<ThemeSummary>(wire).unwrap(), theme);

    let old = WarningInfo::new("open-state", "GLINT_CORE_WARN_PENDING_APPLY", "x");
    let wire = serde_json::to_value(&old).unwrap();
    assert!(wire.get("failure").is_none());
    assert_eq!(serde_json::from_value::<WarningInfo>(wire).unwrap(), old);
    let warning = old.with_failure(Some("rollback-incomplete"));
    let wire = serde_json::to_value(&warning).unwrap();
    assert_eq!(wire["failure"], "rollback-incomplete");
}

/// Per-surface diagnostics (PRF-003) are an optional field: a frame without
/// them still decodes, and one with them uses the documented names.
#[test]
fn surface_resolution_is_optional_and_uses_the_documented_fields() {
    let old = ThemeSummary::bundled("official.default", "1.0.0", "no-active-theme");
    let wire = serde_json::to_value(&old).unwrap();
    assert!(wire.get("resolution").is_none());
    assert_eq!(serde_json::from_value::<ThemeSummary>(wire).unwrap(), old);

    let theme = old.with_resolution(vec![
        SurfaceResolution::new(
            "dock",
            Some("dev.example.mono@1.0.0".into()),
            Some("dev.example.glassdock@1.1.0".into()),
            "windows.appbar",
            "supported",
        )
        .with_permissions(vec![SurfacePermission {
            id: "system.audio.read".into(),
            granted: false,
        }])
        .with_fallback(Some(SurfaceFallback {
            from: "dev.example.glassdock@1.1.0".into(),
            reason: "digest-mismatch".into(),
            to: Some("dev.example.mono@1.0.0".into()),
        })),
    ]);
    let wire = serde_json::to_value(&theme).unwrap();
    assert_eq!(
        wire["resolution"],
        serde_json::json!([{
            "surface": "dock",
            "source": "dev.example.mono@1.0.0",
            "override": "dev.example.glassdock@1.1.0",
            "host": "windows.appbar",
            "capability": "supported",
            "permissions": [{ "id": "system.audio.read", "granted": false }],
            "fallback": {
                "from": "dev.example.glassdock@1.1.0",
                "reason": "digest-mismatch",
                "to": "dev.example.mono@1.0.0"
            }
        }])
    );
    assert_eq!(serde_json::from_value::<ThemeSummary>(wire).unwrap(), theme);
}
