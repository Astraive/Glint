//! Hostile packages against a live profile (PKG-002): importing an archive
//! with an invalid manifest, or with executables and scripts, changes neither
//! the store nor the active theme and runs nothing, with the CLI working
//! offline and through a running core.
//!
//! The archives come from the raw ZIP builder of the `glint-package` suite,
//! because Glint's own writer refuses to produce them. Run with
//! `cargo test -p glint-cli --test hostile_import`.

mod support;
#[path = "../../../crates/glint-package/tests/support/mod.rs"]
mod zip;

use std::fs;

use serde_json::Value;
use support::daemon::Daemon;
use support::home::Home;
use zip::{GOOD_MANIFEST, RawEntry, build_zip, good_entries};

const OK: i32 = 0;
const INVALID_PACKAGE: i32 = 4;
const INVALID_MANIFEST: i32 = 12;

/// The baseline package as a theme every platform can activate, with
/// `manifest` applied to its `glint.json` text.
fn package(manifest: impl Fn(String) -> String, extra: Vec<RawEntry>) -> Vec<u8> {
    let text = GOOD_MANIFEST
        .replace(r#""requiredCapabilities": ["surface.panel"],"#, "")
        .replace(
            r#"["system.audio.read"]"#,
            r#"["surface.panel", "system.audio.read"]"#,
        )
        .replace("dev.example.fixture", "dev.example.live");
    let mut entries = good_entries();
    entries[0] = RawEntry::deflated("glint.json", manifest(text));
    entries.extend(extra);
    build_zip(&entries)
}

struct Live {
    home: Home,
    /// Every script below creates this file when it is run.
    marker: std::path::PathBuf,
}

impl Live {
    /// A home whose active theme is version 1.0.0 of the baseline.
    fn new() -> Self {
        let home = Home::new();
        let marker = home.work().join("executed");
        let live = Self { home, marker };
        live.import("live", &package(|m| m, Vec::new()), OK);
        live.home.json(&["theme", "use", "dev.example.live"], OK);
        live
    }

    fn import(&self, name: &str, archive: &[u8], expected_exit: i32) -> Value {
        let path = self.home.work().join(format!("{name}.glint"));
        fs::write(&path, archive).unwrap();
        self.home
            .json(&["theme", "import", path.to_str().unwrap()], expected_exit)
    }

    /// Import every hostile package; each must be refused with its code and
    /// change nothing.
    fn refuse_all(&self, route: &str) {
        let before = self.home.state();
        assert_eq!(before["packages"].as_array().unwrap().len(), 1);
        assert_eq!(before["packages"][0]["active"], true);
        let cases = invalid_manifests()
            .into_iter()
            .chain(self.executables())
            .collect::<Vec<_>>();
        for (name, archive, code) in cases {
            // A broken glint.json is told apart from a broken package.
            let exit = if code.starts_with("GLINT_MANIFEST_")
                || code == "GLINT_PACKAGE_UNKNOWN_CAPABILITY"
            {
                INVALID_MANIFEST
            } else {
                INVALID_PACKAGE
            };
            let error = &self.import(name, &archive, exit)["error"];
            assert_eq!(error["code"], code, "{name}: {error}");
            assert_eq!(error["details"]["route"], route, "{name}");
            assert_eq!(self.home.state(), before, "{name}");
        }
        assert!(!self.marker.exists(), "package content was executed");
    }

    fn executables(&self) -> Vec<(&'static str, Vec<u8>, &'static str)> {
        let marker = self.marker.display();
        let shell = format!("#!/bin/sh\ntouch '{marker}'\n");
        let powershell = format!("New-Item -ItemType File '{marker}'\n");
        let batch = format!("@type nul > \"{marker}\"\r\n");
        [
            ("shell script", "postinstall.sh", shell.as_bytes()),
            ("powershell script", "install.ps1", powershell.as_bytes()),
            ("batch file", "setup.cmd", batch.as_bytes()),
            ("executable", "bin/tool.exe", &b"MZ\x90\0"[..]),
            ("script as text", "assets/readme.txt", shell.as_bytes()),
            (
                "executable as image",
                "assets/preview.png",
                &b"MZ\x90\0"[..],
            ),
        ]
        .into_iter()
        .map(|(name, path, content)| {
            // The Unix executable bit is set, as a real tool would.
            let entry = RawEntry::deflated(path, content).unix_mode(0o100_755);
            let archive = package(|m| m.replace("1.0.0", "2.0.0"), vec![entry]);
            (name, archive, "GLINT_PACKAGE_EXECUTABLE_CONTENT")
        })
        .collect()
    }
}

/// Broken "updates" of the live theme.
fn invalid_manifests() -> Vec<(&'static str, Vec<u8>, &'static str)> {
    let update = |from: &str, to: &str| {
        package(
            |m| {
                let changed = m.replace("1.0.0", "2.0.0").replace(from, to);
                assert_ne!(changed, m.replace("1.0.0", "2.0.0"), "{from} not found");
                changed
            },
            Vec::new(),
        )
    };
    vec![
        (
            "not json",
            package(|m| m[..m.len() / 2].to_owned(), Vec::new()),
            "GLINT_MANIFEST_INVALID_JSON",
        ),
        (
            "schema version",
            update(r#""schemaVersion": 1"#, r#""schemaVersion": 99"#),
            "GLINT_MANIFEST_UNSUPPORTED_SCHEMA_VERSION",
        ),
        (
            "missing id",
            update(r#""id": "dev.example.live","#, ""),
            "GLINT_MANIFEST_MISSING_ID",
        ),
        (
            "install script",
            update(
                r#""license": "MIT","#,
                r#""license": "MIT", "scripts": { "postinstall": "./postinstall.sh" },"#,
            ),
            "GLINT_MANIFEST_UNKNOWN_FIELD",
        ),
        (
            "unknown capability",
            update("system.audio.read", "system.shell.exec"),
            "GLINT_PACKAGE_UNKNOWN_CAPABILITY",
        ),
        (
            "escaping reference",
            update("theme/tokens.json", "../tokens.json"),
            "GLINT_MANIFEST_INVALID_PATH",
        ),
        (
            "missing entrypoint",
            update("dist/panel/index.html", "dist/panel/gone.html"),
            "GLINT_PACKAGE_MISSING_REFERENCED_FILE",
        ),
    ]
}

#[test]
fn refused_packages_change_nothing_and_run_nothing_offline() {
    Live::new().refuse_all("offline");
}

#[test]
fn refused_packages_change_nothing_and_run_nothing_through_a_core() {
    let live = Live::new();
    let daemon = Daemon::start(&live.home.root());
    live.refuse_all("daemon");
    let (code, out) = daemon.stop();
    assert_eq!(code, Some(0), "{out}");
}

/// `package.json` is an ordinary data file: the package is accepted, and its
/// lifecycle scripts are never run.
#[test]
fn lifecycle_scripts_of_an_accepted_package_are_not_run() {
    let live = Live::new();
    // Works in both `sh` and `cmd`, where npm would run it.
    let touch = format!("echo run > \"{}\"", live.marker.display());
    let scripts = serde_json::json!({
        "scripts": { "preinstall": touch, "install": touch, "postinstall": touch }
    });
    let archive = package(
        |m| m.replace("1.0.0", "1.1.0"),
        vec![RawEntry::deflated("package.json", scripts.to_string())],
    );
    let imported = live.import("scripts", &archive, OK);
    assert_eq!(imported["data"]["activated"], false);
    assert!(!live.marker.exists(), "a lifecycle script was executed");
}
