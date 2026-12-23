//! SEC-002: no webview but the manager's own window, showing its own
//! embedded pages, may ask for anything of the core. A webview that shows a
//! theme would have another label or another origin, so it gets no command
//! (and its sandboxed processes cannot open the core's endpoint, see
//! `crates/glint-ipc/tests/access_control.rs`).

use std::path::Path;

use serde_json::{Value, json};

fn read(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(name);
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn only_the_managers_own_window_and_pages_may_use_the_core() {
    // One grant file; Tauri would add up several.
    let grants: Vec<_> =
        std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
    assert_eq!(grants, ["main.json"]);
    let grant = read("capabilities/main.json");
    assert_eq!(grant["windows"], json!(["main"]));
    assert_eq!(grant["webviews"], Value::Null);
    assert_eq!(grant["local"], true);
    assert_eq!(grant["remote"], Value::Null);
    // What it may ask for: tests/security_allowlist.rs.
}

#[test]
fn the_managers_pages_cannot_embed_foreign_content() {
    let config = read("tauri.conf.json");
    let app = &config["app"];
    assert_eq!(app["withGlobalTauri"], false);
    assert_eq!(app["windows"], json!([]));
    let security = &app["security"];
    assert_eq!(security["capabilities"], json!(["main"]));
    assert_eq!(security["assetProtocol"]["enable"], false);
    let csp = &security["csp"];
    assert_eq!(csp["default-src"], "'none'");
    assert_eq!(csp["script-src"], "'self'");
    // `blob:` is a picture the page made from bytes a command gave it; no
    // address on the network is allowed (MGR-005).
    assert_eq!(csp["img-src"], "'self' blob:");
    for blocked in ["frame-src", "object-src", "worker-src"] {
        assert_eq!(csp[blocked], "'none'", "{blocked}");
    }
}
