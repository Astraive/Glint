//! MGR-012: which commands the manager's privileged webview gets, tried on
//! the commands, configuration and capability file the app ships with.
//!
//! A command or permission without a case in [`CASES`] fails the first test,
//! so the exposed surface only grows on purpose. The rest runs on Tauri's
//! mock runtime, whose access check is the real one; Tauri is a Windows-only
//! dependency (ADR 0011), so those tests exist on Windows only. The same
//! refusals are tried in the running window by `apps/desktop/e2e/window.mjs`.

use glint_desktop::commands::COMMANDS;
use serde_json::{Value, json};

/// Each allowed command with arguments it accepts, and why it is allowed.
fn cases() -> Vec<(&'static str, Value, &'static str)> {
    let digest = "0".repeat(64);
    vec![
        ("daemon_status", json!({}), "reads the core's state"),
        ("daemon_ping", json!({}), "reads whether the core answers"),
        (
            "watch_files",
            json!({ "events": "__CHANNEL__:1" }),
            "names of files the user dropped or opened, never paths",
        ),
        (
            "offer_file",
            json!({}),
            "content of a file the user chose; kept in a private temporary folder",
        ),
        (
            "forget_file",
            json!({ "offer": 0 }),
            "drops a file the user offered, with its copy",
        ),
        ("theme_list", json!({}), "reads the installed releases"),
        (
            "theme_review",
            json!({ "digest": digest }),
            "reads what a package asks for",
        ),
        (
            "theme_import",
            json!({ "offer": 0, "digest": digest }),
            "installs a file the user offered, if it is the reviewed one",
        ),
        (
            "theme_use",
            json!({ "digest": digest }),
            "activates an installed release",
        ),
        (
            "theme_pin",
            json!({ "digest": digest, "pinned": true }),
            "keeps an installed release",
        ),
        (
            "theme_remove",
            json!({ "digest": digest, "fallback": false }),
            "removes an installed release",
        ),
        (
            "theme_export",
            json!({ "digest": digest }),
            "writes a new file to the downloads folder; the page cannot choose the path",
        ),
        (
            "theme_revert",
            json!({}),
            "activates the theme that was active before",
        ),
        (
            "theme_update_look",
            json!({ "digest": digest }),
            "asks where an installed release came from for a newer one; installs nothing",
        ),
        (
            "theme_update",
            json!({ "digest": digest, "offer": null, "approval": null }),
            "says what an update changes; makes it only for the package and permissions the user approved",
        ),
        (
            "safe_mode",
            json!({}),
            "activates the bundled default theme in its own profile",
        ),
        (
            "recover_apply",
            json!({}),
            "restores the settings an interrupted change may have changed",
        ),
        ("profile_list", json!({}), "reads the stored profiles"),
        (
            "profile_create",
            json!({ "profile": "work", "theme": digest }),
            "stores a new profile; never replaces one",
        ),
        (
            "profile_set_surface",
            json!({ "profile": "work", "surface": "dock", "theme": digest }),
            "changes one surface of a stored profile",
        ),
        (
            "profile_use",
            json!({ "profile": "work" }),
            "activates a stored profile",
        ),
        (
            "profile_inspect",
            json!({ "profile": "work", "document": null }),
            "reads what a stored or edited profile gives; stores nothing",
        ),
        (
            "profile_save",
            json!({ "revision": 1, "document": { "schemaVersion": 1, "id": "work", "name": "Work" } }),
            "replaces a stored profile that nobody else changed",
        ),
        (
            "discover_list",
            json!({ "mode": "cached" }),
            "reads what the configured registries list; the page cannot name an address",
        ),
        (
            "discover_preview",
            json!({ "registry": "none", "id": "a.b", "version": "1.0.0" }),
            "reads the preview image of a listed theme",
        ),
        (
            "discover_get",
            json!({ "registry": "none", "id": "a.b", "version": "1.0.0" }),
            "downloads a listed theme into a private temporary folder; installs nothing",
        ),
        (
            "source_look",
            json!({ "address": "./a.glint" }),
            "reads what is at an https address the user typed; downloads no theme",
        ),
        (
            "source_get",
            json!({ "address": "./a.glint" }),
            "downloads the theme there into a private temporary folder; installs nothing",
        ),
        (
            "registry_add",
            json!({ "name": "friend", "address": "./a.glint" }),
            "adds a registry the user typed to config.toml, after its list was read",
        ),
        (
            "core_stop",
            json!({}),
            "asks the user's own core to stop cleanly",
        ),
        (
            "system_report",
            json!({}),
            "reads the redacted diagnostics, the size of the cache and the monitors",
        ),
        (
            "save_report",
            json!({}),
            "writes the redacted diagnostics as a new file to the downloads folder",
        ),
        (
            "preview_open",
            json!({ "themes": [digest], "platform": "windows" }),
            "shows installed releases, and an update on offer, on a simulated desktop, in a window without commands",
        ),
        ("preview_state", json!({}), "reads what the preview shows"),
        (
            "preview_toggle",
            json!({ "surface": "launcher" }),
            "shows or hides a surface of the simulated desktop",
        ),
        (
            "preview_place",
            json!({ "place": { "x": 0.0, "y": 0.0, "width": 100.0, "height": 50.0 } }),
            "moves the preview's window over the page, or out of sight",
        ),
        (
            "preview_focus",
            json!({}),
            "gives the keyboard to the preview's window",
        ),
        ("preview_close", json!({}), "ends the preview"),
    ]
}

#[test]
fn every_command_and_permission_has_a_case() {
    let cases: Vec<_> = cases();
    let tried: Vec<_> = cases.iter().map(|(command, ..)| *command).collect();
    assert_eq!(tried, COMMANDS, "add a case for the new command");
    let capability: Value = serde_json::from_slice(
        &std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities/main.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let permissions: Vec<_> = tried
        .iter()
        .map(|command| format!("allow-{}", command.replace('_', "-")))
        .collect();
    assert_eq!(
        capability["permissions"],
        json!(permissions),
        "a permission without a case, or a case without a permission"
    );
    for (command, _, why) in &cases {
        assert!(!why.is_empty(), "{command} needs a reason");
    }
}

#[cfg(all(windows, not(glint_desktop_no_ui)))]
mod window {
    use std::path::PathBuf;
    use std::time::Duration;

    use glint_desktop::bridge::Bridge;
    use glint_desktop::files::FileEvent;
    use glint_desktop::host::{FILE_NAME_HEADER, Files, configure, context, open_window};
    use glint_storage::GlintPaths;
    use serde_json::{Value, json};
    use tauri::ipc::{CallbackFn, Channel, InvokeBody, InvokeResponseBody};
    use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
    use tauri::webview::InvokeRequest;
    use tauri::{App, DragDropEvent, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

    use super::cases;

    const APP: &str = "http://tauri.localhost/index.html";

    /// The shipped app without a core, on the mock runtime.
    fn app(first: Option<PathBuf>) -> (tempfile::TempDir, App<MockRuntime>) {
        let home = tempfile::tempdir().unwrap();
        let paths = GlintPaths::under_root(home.path()).unwrap();
        let bridge = Bridge::new(paths).with_timeout(Duration::from_millis(200));
        let app = configure(mock_builder(), bridge, first)
            .build(context())
            .unwrap();
        (home, app)
    }

    fn call(
        window: &WebviewWindow<MockRuntime>,
        command: &str,
        arguments: &Value,
        url: &str,
    ) -> Result<Value, Value> {
        let mut request = InvokeRequest {
            cmd: command.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: url.parse().unwrap(),
            body: InvokeBody::Json(arguments.clone()),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_owned(),
        };
        if command == "offer_file" {
            request.body = InvokeBody::Raw(b"content".to_vec());
            request
                .headers
                .insert(FILE_NAME_HEADER, "midnight.glint".parse().unwrap());
        }
        get_ipc_response(window, request).map(|body| body.deserialize().unwrap())
    }

    /// Tauri refuses with a text; a command that ran and failed answers with
    /// a `Problem` object. `commandBridge` tells them apart the same way.
    fn is_refused(result: &Result<Value, Value>) -> bool {
        matches!(result, Err(Value::String(text)) if text.contains("not allowed"))
    }

    #[test]
    fn the_managers_own_page_gets_every_listed_command() {
        let (_home, app) = app(None);
        let window = open_window(&app).unwrap();
        for (command, arguments, _) in cases() {
            let result = call(&window, command, &arguments, APP);
            assert!(!is_refused(&result), "{command}: {result:?}");
            if command == "save_report" {
                let saved = result.as_ref().unwrap()["path"].as_str().unwrap();
                std::fs::remove_file(saved).unwrap();
            }
            if let Err(problem) = result {
                assert!(problem["code"].is_string(), "{command}: {problem}");
                assert!(problem["category"].is_string(), "{command}: {problem}");
            }
        }
    }

    #[test]
    fn unlisted_commands_are_refused() {
        let (_home, app) = app(None);
        let window = open_window(&app).unwrap();
        for command in [
            "theme_format_disk",
            "daemon_shutdown",
            "plugin:event|listen",
            "plugin:event|emit",
            "plugin:webview|create_webview_window",
            "plugin:window|close",
            "plugin:path|resolve_directory",
            "plugin:app|version",
            "plugin:opener|open_url",
            "plugin:shell|open",
        ] {
            let result = call(&window, command, &json!({}), APP);
            assert!(is_refused(&result), "{command}: {result:?}");
        }
    }

    #[test]
    fn foreign_origins_get_no_command() {
        let (_home, app) = app(None);
        let window = open_window(&app).unwrap();
        for url in [
            "https://example.com/",
            "http://localhost:1420/",
            "https://tauri.localhost/index.html",
            "file:///C:/themes/panel.html",
        ] {
            for (command, arguments, _) in cases() {
                let result = call(&window, command, &arguments, url);
                assert!(is_refused(&result), "{command} from {url}: {result:?}");
            }
        }
    }

    #[test]
    fn another_window_gets_no_command() {
        let (_home, app) = app(None);
        let other =
            WebviewWindowBuilder::new(&app, "theme-preview", WebviewUrl::App("index.html".into()))
                .build()
                .unwrap();
        for (command, arguments, _) in cases() {
            let result = call(&other, command, &arguments, APP);
            assert!(is_refused(&result), "{command}: {result:?}");
        }
    }

    /// The page hears of files in the order they came, also of those from
    /// before it listened, and never learns their paths.
    #[test]
    fn dropped_and_opened_files_reach_the_page_as_offers() {
        let (_home, app) = app(Some("C:\\themes\\opened.glint".into()));
        open_window(&app).unwrap();
        let files = app.state::<Files>();
        let position = tauri::PhysicalPosition::new(0.0, 0.0);
        let dropped = vec![PathBuf::from("C:\\private\\dropped.glint")];
        files.on_drag(&DragDropEvent::Enter {
            paths: dropped.clone(),
            position,
        });
        let (heard, events) = std::sync::mpsc::channel();
        let page: Channel<FileEvent> = Channel::new(move |body| {
            let InvokeResponseBody::Json(text) = body else {
                panic!("events are JSON");
            };
            heard
                .send(serde_json::from_str::<Value>(&text).unwrap())
                .unwrap();
            Ok(())
        });
        files.watch(page);
        files.on_drag(&DragDropEvent::Leave);
        files.on_drag(&DragDropEvent::Drop {
            paths: dropped,
            position,
        });
        let events: Vec<_> = events.try_iter().collect();
        assert_eq!(
            events,
            [
                json!({ "kind": "offered", "files": [{ "id": 0, "name": "opened.glint" }] }),
                json!({ "kind": "over" }),
                json!({ "kind": "left" }),
                json!({ "kind": "offered", "files": [{ "id": 1, "name": "dropped.glint" }] }),
            ]
        );
    }
}
