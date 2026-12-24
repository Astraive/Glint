//! A packed theme at somebody else's: imported without Node.js or a network.

#![allow(dead_code)]

use std::fs;
use std::path::Path;
use std::process::Command;

use glint_installer::{InstalledPackage, Installer};
use glint_storage::GlintPaths;
use serde_json::Value;

use super::home::Home;
use super::project::files;

/// `glint ARGS --json` for somebody who has only Glint: `PATH` leads nowhere.
pub fn consumer(home: &Home, args: &[&str]) -> Value {
    let nowhere = home.work().join("empty");
    fs::create_dir_all(&nowhere).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_glint"))
        .args(args)
        .arg("--json")
        .env("GLINT_HOME", home.root())
        .env("PATH", &nowhere)
        .current_dir(home.work())
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{args:?}\n{text}");
    serde_json::from_str::<Value>(&text).unwrap()["data"].clone()
}

/// Gives `file`, which `glint theme pack` answered with `packed`, to a consumer
/// and imports it there.
pub fn hand_over(file: &Path, packed: &Value, home: &Home) -> InstalledPackage {
    assert_eq!(packed["data"]["warnings"], 0);
    let given = home.work().join("given.glint");
    // Two temporary folders can be on two disks.
    fs::copy(file, &given).unwrap();

    let imported = consumer(home, &["theme", "import", "given.glint"]);
    assert_eq!(imported["package"]["digest"], packed["data"]["sha256"]);
    let mut installed = Installer::open(&GlintPaths::under_root(home.root()).unwrap())
        .unwrap()
        .installed()
        .unwrap();
    assert_eq!(installed.len(), 1);
    let installed = installed.remove(0);
    let id = packed["data"]["package"]["id"].as_str().unwrap();
    consumer(home, &["theme", "use", id]);
    // Nothing that only the creator needs came along.
    for name in files(&installed.path) {
        let first = name.split('/').next().unwrap();
        assert!(
            !["node_modules", "src", "vendor", "package.json"].contains(&first),
            "{name}"
        );
    }
    installed
}
