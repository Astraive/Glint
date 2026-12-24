//! The manager's bridge against the real IPC transport (named pipe on
//! Windows, Unix socket elsewhere) with an in-process server under a
//! temporary data root. Runs on every OS: the bridge has no Tauri types.

use std::sync::Arc;
use std::time::Duration;

use glint_desktop::bridge::{Bridge, CLIENT_NAME, DaemonStatus, PingResult};
use glint_ipc::{
    CapabilitySummary, ConfigSummary, Control, CoreSnapshot, Delta, GlintRequest, Hub, IpcError,
    OperationErrorKind, OperationFailure, ResponseBody, ServerOptions, StateSummary,
    ThemeListReply, ThemeSummary, WarningInfo, serve,
};
use glint_storage::GlintPaths;

struct NoShutdown;

impl Control for NoShutdown {
    fn shutdown(&self) -> Result<bool, IpcError> {
        panic!("only on the user's word");
    }
}

fn root() -> (tempfile::TempDir, GlintPaths) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = GlintPaths::under_root(tmp.path()).unwrap();
    paths.ensure_dirs().unwrap();
    (tmp, paths)
}

#[test]
fn a_running_core_is_read_over_ipc() {
    let (_tmp, paths) = root();
    let hub = Arc::new(Hub::new(CoreSnapshot::new(4242)));
    hub.publish(Delta::Lifecycle {
        state: "ready".into(),
    });
    hub.publish(Delta::Booted {
        state: StateSummary::new(4, 0, false),
        config: ConfigSummary::new("absent", 0, true),
        capabilities: CapabilitySummary::new("headless", 1, 0, 0, None),
        theme: Box::new(ThemeSummary::bundled(
            "official.default",
            "0.1.0",
            "no-active-theme",
        )),
    });
    hub.publish(Delta::Warning {
        warning: WarningInfo::new("resolve-config", "GLINT_CORE_WARN_TEST", "synthetic"),
    });
    let server = serve(
        &paths,
        Arc::clone(&hub),
        Arc::new(NoShutdown),
        ServerOptions::named("glint-test/0"),
    )
    .unwrap();

    let bridge = Bridge::new(paths.clone());
    match bridge.status() {
        DaemonStatus::Connected {
            api_version,
            server: name,
            status,
            sequence,
            snapshot,
        } => {
            assert_eq!(api_version, 1);
            assert_eq!(name, "glint-test/0");
            assert_eq!(status.lifecycle, "ready");
            assert_eq!(status.pid, 4242);
            assert_eq!(sequence, 3);
            assert_eq!(snapshot.theme.unwrap().theme_id, "official.default");
            assert_eq!(snapshot.warnings.len(), 1);
        }
        other => panic!("expected connected, got {other:?}"),
    }
    assert!(matches!(bridge.ping(), PingResult::Connected { .. }));

    // The JSON the webview receives: tagged, wire field names.
    let json = serde_json::to_value(bridge.status()).unwrap();
    assert_eq!(json["state"], "connected");
    assert_eq!(json["snapshot"]["lifecycle"], "ready");
    assert!(CLIENT_NAME.starts_with("glint-desktop/"));

    server.stop();
    // Once the core stops, the manager says so instead of showing old state.
    match bridge.status() {
        DaemonStatus::Unreachable { problem } => {
            assert_eq!(problem.category, "unavailable", "{problem:?}");
            assert!(problem.code.starts_with("GLINT_IPC_"), "{problem:?}");
        }
        other => panic!("expected unreachable, got {other:?}"),
    }
}

#[test]
fn no_core_is_reported_as_unavailable_not_as_state() {
    let (_tmp, paths) = root();
    let bridge = Bridge::new(paths).with_timeout(Duration::from_millis(500));
    let status = bridge.status();
    let json = serde_json::to_value(&status).unwrap();
    assert_eq!(json["state"], "unreachable");
    assert_eq!(json["problem"]["code"], "GLINT_IPC_UNAVAILABLE");
    assert_eq!(json["problem"]["category"], "unavailable");
    assert!(json.get("snapshot").is_none());

    match bridge.ping() {
        PingResult::Unreachable { problem } => assert_eq!(problem.category, "unavailable"),
        other => panic!("expected unreachable, got {other:?}"),
    }
}

/// A core that refuses to remove a release in use and lists nothing.
struct Refusing;

impl Control for Refusing {
    fn shutdown(&self) -> Result<bool, IpcError> {
        panic!("only on the user's word");
    }

    fn operate(&self, request: &GlintRequest) -> Result<ResponseBody, IpcError> {
        match request {
            GlintRequest::ThemeList => Ok(ResponseBody::ThemeList(ThemeListReply::new(
                Vec::new(),
                None,
            ))),
            GlintRequest::ThemeRemove { fallback, .. } => {
                assert!(!fallback, "only on the user's word");
                Err(IpcError::operation_failed(
                    OperationFailure::new("GLINT_INSTALL_IN_USE", OperationErrorKind::Failure)
                        .with_detail("taxonomy", "dependency-conflict")
                        .with_detail("profiles", vec!["default", "work"]),
                    "used by two profiles",
                ))
            }
            other => panic!("unexpected {}", other.type_name()),
        }
    }
}

/// A refused operation keeps the installer's code, its class and the profiles
/// in the way, so the page can say what to do.
#[test]
fn a_refused_operation_keeps_its_code_class_and_profiles() {
    let (_tmp, paths) = root();
    let hub = Arc::new(Hub::new(CoreSnapshot::new(1)));
    let server = serve(
        &paths,
        Arc::clone(&hub),
        Arc::new(Refusing),
        ServerOptions::named("glint-test/0"),
    )
    .unwrap();
    let bridge = Bridge::new(paths);
    assert!(bridge.themes().unwrap().packages.is_empty());
    let problem = bridge.remove("0".repeat(64), false).unwrap_err();
    assert_eq!(problem.code, "GLINT_INSTALL_IN_USE");
    assert_eq!(problem.failure.as_deref(), Some("dependency-conflict"));
    assert_eq!(*problem.profiles, ["default", "work"]);
    server.stop();
    let gone = bridge.themes().unwrap_err();
    assert_eq!(gone.category, "unavailable");
    let json = serde_json::to_value(&gone).unwrap();
    assert!(json.get("failure").is_none() && json.get("profiles").is_none());
}

/// The report behind the Integrations, Settings and welcome pages is the
/// redacted one of `glint doctor`, also while no core runs.
#[test]
fn the_system_report_is_redacted_and_needs_no_core() {
    let (tmp, paths) = root();
    std::fs::create_dir(paths.cache_dir().join("below")).unwrap();
    std::fs::write(paths.cache_dir().join("below/a"), "12345").unwrap();
    let private = tmp.path().file_name().unwrap().to_str().unwrap().to_owned();
    let bridge = Bridge::new(paths).with_timeout(Duration::from_millis(500));

    let shown = bridge.system_report(None);
    assert_eq!(shown.report["redacted"], true);
    assert_eq!(shown.report["system"]["os"], std::env::consts::OS);
    assert_eq!(shown.report["core"]["state"], "not-running");
    assert_eq!(shown.report["capabilities"], serde_json::Value::Null);
    assert_eq!(shown.report["paths"]["data"]["path"], "<glint-data>");
    assert!(!shown.report.to_string().contains(&private));
    let cache = shown.cache.unwrap();
    assert_eq!((cache.files, cache.bytes), (1, 5));
    assert!(shown.monitors.is_none(), "not known is not none connected");

    let folder = tempfile::tempdir().unwrap();
    for name in ["glint-diagnostics.json", "glint-diagnostics (2).json"] {
        let saved = bridge.save_report(folder.path()).unwrap();
        assert!(saved.path.ends_with(name), "{}", saved.path);
        let bundle = std::fs::read_to_string(&saved.path).unwrap();
        assert!(!bundle.contains(&private), "{bundle}");
        let bundle: serde_json::Value = serde_json::from_str(&bundle).unwrap();
        assert_eq!(bundle["kind"], "glint-support-bundle");
        assert_eq!(bundle["report"]["redacted"], true);
    }
}

struct Stopping;

impl Control for Stopping {
    fn shutdown(&self) -> Result<bool, IpcError> {
        Ok(true)
    }
}

#[test]
fn the_core_is_asked_to_stop_and_nothing_else() {
    let (_tmp, paths) = root();
    let hub = Arc::new(Hub::new(CoreSnapshot::new(1)));
    let server = serve(
        &paths,
        hub,
        Arc::new(Stopping),
        ServerOptions::named("glint-test/0"),
    )
    .unwrap();
    let bridge = Bridge::new(paths);
    assert!(bridge.stop_core().unwrap());
    // This core performs no operations, and the manager says so.
    let problem = bridge.safe_mode().unwrap_err();
    assert_eq!(problem.category, "unsupported");
    server.stop();
    assert_eq!(bridge.stop_core().unwrap_err().category, "unavailable");
}

/// MGR-003: what cannot be previewed is a problem with a code, never an empty
/// desktop.
#[test]
fn a_preview_needs_a_platform_a_core_and_an_installed_theme() {
    let (_tmp, paths) = root();
    let bridge = Bridge::new(paths.clone());
    let digest = "0".repeat(64);
    let code = |themes: &[String], platform: &str| {
        bridge
            .preview(themes, None, platform)
            .err()
            .map(|problem| problem.code)
            .unwrap()
    };
    let one = [digest.clone()];
    assert_eq!(code(&one, "beos"), "GLINT_PREVIEW_FIXTURE");
    assert_eq!(code(&[], "windows"), "GLINT_DESKTOP_BRIDGE_FAILED");
    assert!(code(&one, "windows").starts_with("GLINT_IPC_"));

    let hub = Arc::new(Hub::new(CoreSnapshot::new(4242)));
    let _server = serve(
        &paths,
        hub,
        Arc::new(Refusing),
        ServerOptions::named("glint-test/0"),
    )
    .unwrap();
    assert_eq!(code(&one, "windows"), "GLINT_INSTALL_NOT_INSTALLED");
}
