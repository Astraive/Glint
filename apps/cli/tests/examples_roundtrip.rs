//! THM-005: the themes in `examples/` are built, checked, packed, and imported
//! and shown where there is neither Node.js nor a network.
//! `cargo test -p glint-cli --test examples_roundtrip -- --ignored`, after
//! `pnpm install`; needs Node.js and a browser. CI runs it on Linux and Windows.

mod support;

use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;
use support::handover::hand_over;
use support::home::Home;
use support::pages::check_pages;

fn example(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
}

/// `glint theme ARGS --json` in the folder of an example, which has to succeed.
fn theme(name: &str, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_glint"))
        .arg("theme")
        .args(args)
        .arg("--json")
        .current_dir(example(name))
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{name} {args:?}\n{text}");
    serde_json::from_str(&text).unwrap()
}

/// From the folder in this repository to a page on somebody else's screen.
fn round_trip(name: &str, built: bool, pages: &[(&str, &[&str])]) {
    if built {
        theme(name, &["build"]);
    }
    let checked = theme(name, &["validate", "--strict"]);
    assert_eq!(
        checked["data"]["warnings"],
        serde_json::json!([]),
        "{checked:#}"
    );
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join(format!("{name}.glint"));
    let packed = theme(name, &["pack", "-o", file.to_str().unwrap()]);
    println!("{name}: {:#}", packed["data"]);
    let home = Home::new();
    let installed = hand_over(&file, &packed, &home);
    // No Glint answers in this browser. The pages show that they work, and say
    // that there is nothing to read instead of making something up.
    check_pages(&installed, pages);
}

#[test]
#[ignore = "needs a browser"]
fn the_declarative_theme() {
    round_trip(
        "declarative-theme",
        false,
        &[
            ("surfaces/panel.html", &["Graphite", "Drawn with HTML"]),
            ("surfaces/launcher.html", &["At hand"]),
        ],
    );
}

#[test]
#[ignore = "needs Node.js, pnpm install and a browser"]
fn the_react_theme() {
    round_trip(
        "react-theme",
        true,
        &[
            (
                "dist/panel/index.html",
                &["aria-label=\"Panel\"", "Controls"],
            ),
            (
                "dist/launcher/index.html",
                &["Open the controls", "Hide or show the panel"],
            ),
            (
                "dist/control-center/index.html",
                &[
                    "This computer offers no volume.",
                    "This computer offers no battery.",
                ],
            ),
        ],
    );
}

#[test]
#[ignore = "needs Node.js, pnpm install and a browser"]
fn the_widget() {
    round_trip(
        "widget",
        true,
        &[("dist/clock/index.html", &["No clock here"])],
    );
}
