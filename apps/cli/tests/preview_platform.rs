//! CRT-006: `glint theme preview --platform`. The tests ask the running command
//! what it shows; `tests/browser/preview.mjs` looks at it in a browser.

mod support;

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::json;
use support::preview::Running;

fn theme(folder: &Path) {
    fs::create_dir_all(folder).unwrap();
    fs::write(
        folder.join("glint.json"),
        r#"{
  "schemaVersion": 1, "kind": "theme", "id": "dev.example.spaces", "name": "Spaces",
  "version": "1.0.0", "author": { "name": "Fixture Author" }, "license": "MIT",
  "compatibility": { "glint": ">=0.0.0", "platforms": ["windows", "linux", "macos"] },
  "renderer": { "kind": "glint-web", "entrypointVersion": 1 },
  "optionalCapabilities": ["surface.panel", "surface.workspace-switcher", "desktop.workspaces.switch"],
  "surfaces": {
    "panel": { "entry": "panel.html" },
    "workspace-switcher": { "entry": "switcher.html" }
  }
}"#,
    )
    .unwrap();
    for page in ["panel", "switcher"] {
        fs::write(
            folder.join(format!("{page}.html")),
            format!("<!doctype html><html lang=\"en\"><title>{page}</title><p>{page}</p></html>"),
        )
        .unwrap();
    }
}

#[test]
fn the_workspace_switcher_is_disabled_on_macos_and_there_with_hyprland() {
    let tmp = tempfile::tempdir().unwrap();
    theme(tmp.path());
    let mac = Running::start(tmp.path(), &["preview", "--platform", "macos"]);
    assert_eq!(mac.data["platform"], "macos");
    assert_eq!(mac.data["surfaces"], json!(["panel"]));
    assert_eq!(mac.data["disabled"][0]["surface"], "workspace-switcher");
    let warnings = mac.data["warnings"].to_string();
    assert!(warnings.contains("desktop.workspaces.switch"), "{warnings}");
    assert_eq!(mac.data["simulated"], true);
    let disclaimer = mac.data["disclaimer"].as_str().unwrap();
    assert!(disclaimer.contains("does not certify"), "{disclaimer}");
    assert_eq!(mac.state()["platform"], "macos");
    mac.stop();

    let linux = Running::start(tmp.path(), &["preview", "--platform=linux:hyprland"]);
    assert_eq!(
        linux.data["surfaces"],
        json!(["panel", "workspace-switcher"])
    );
    assert_eq!(linux.data["disabled"], json!([]));
    assert_eq!(linux.data["warnings"], json!([]));
    linux.stop();
}

#[test]
fn people_are_told_what_is_missing_and_that_it_proves_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    theme(tmp.path());
    // The input is at its end, so the command stops after it said everything.
    let output = Command::new(env!("CARGO_BIN_EXE_glint"))
        .args(["theme", "preview", "--platform", "macos"])
        .current_dir(tmp.path())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    println!("{text}");
    assert!(output.status.success());
    for expected in [
        "showing Spaces 1.0.0 as macos",
        "open      http://127.0.0.1:",
        "disabled  workspace-switcher needs surface.workspace-switcher: macOS has no public way",
        "warning   the theme uses desktop.workspaces.switch, which is missing here",
        "It does not certify that the theme works on a real system.",
    ] {
        assert!(text.contains(expected), "{expected}");
    }
}

#[test]
fn a_wrong_platform_or_theme_is_refused_before_anything_opens() {
    let tmp = tempfile::tempdir().unwrap();
    theme(tmp.path());
    let refused = |args: &[&str], exit: i32| {
        let output = Command::new(env!("CARGO_BIN_EXE_glint"))
            .args(["theme", "preview", "--json"])
            .args(args)
            .current_dir(tmp.path())
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(exit), "{args:?}");
        let envelope: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        envelope["error"]["code"].as_str().unwrap().to_owned()
    };
    assert_eq!(refused(&["--platform", "beos"], 2), "GLINT_PREVIEW_FIXTURE");
    assert_eq!(refused(&["--monitors", "big"], 2), "GLINT_PREVIEW_FIXTURE");
    let page = "<!doctype html><script>alert(1)</script>";
    fs::write(tmp.path().join("panel.html"), page).unwrap();
    assert_eq!(refused(&[], 4), "GLINT_LINT_INLINE_SCRIPT");
}
