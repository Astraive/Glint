//! `package-integrity.json` in `glint theme validate` and `glint theme import`
//! (PKG-006): a changed file is `hash-mismatch` with exit code 11, and a
//! package is reported as unsigned with or without the list.
//!
//! Run with `cargo test -p glint-cli --test theme_validate_integrity`.

mod support;
#[path = "../../../crates/glint-package/tests/support/mod.rs"]
mod zip;

use std::fs;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use support::home::Home;
use zip::{RawEntry, build_zip, good_entries};

const OK: i32 = 0;
const HASH_MISMATCH: i32 = 11;

fn list() -> String {
    let files: serde_json::Map<String, Value> = good_entries()
        .into_iter()
        .filter(|entry| !entry.name.ends_with(b"/"))
        .map(|entry| {
            let hex: String = Sha256::digest(&entry.data)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            (
                String::from_utf8(entry.name).unwrap(),
                json!(format!("sha256:{hex}")),
            )
        })
        .collect();
    json!({ "schemaVersion": 1, "fileCount": files.len(), "files": files }).to_string()
}

#[test]
fn the_list_is_checked_and_never_called_a_signature() {
    let home = Home::new();
    let write = |name: &str, entries: &[RawEntry]| {
        let path = home.work().join(name);
        fs::write(&path, build_zip(entries)).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let plain = write("plain.glint", &good_entries());
    let mut entries = good_entries();
    entries.push(RawEntry::deflated("package-integrity.json", list()));
    let listed = write("listed.glint", &entries);
    let html = entries
        .iter_mut()
        .find(|entry| entry.name == b"dist/panel/index.html")
        .unwrap();
    html.data.extend_from_slice(b"<p>changed</p>");
    let changed = write("changed.glint", &entries);

    for (path, integrity) in [(&plain, "absent"), (&listed, "verified")] {
        let data = &home.json(&["theme", "validate", path], OK)["data"];
        assert_eq!(data["integrity"], integrity);
        assert_eq!(data["signing"], "unsigned");
        assert!(
            data["notChecked"]
                .as_array()
                .unwrap()
                .contains(&json!("publisher"))
        );
    }

    let before = home.state();
    for command in ["validate", "import"] {
        let error = &home.json(&["theme", command, &changed], HASH_MISMATCH)["error"];
        assert_eq!(error["kind"], "hash-mismatch", "{command}");
        assert_eq!(error["code"], "GLINT_PACKAGE_HASH_MISMATCH", "{command}");
        assert!(
            error["message"]
                .as_str()
                .unwrap()
                .contains("dist/panel/index.html"),
            "{command}"
        );
    }
    assert_eq!(home.state(), before, "a refusal changes nothing");

    // Installed with a list, it is still an unsigned theme.
    home.json(&["theme", "import", &listed], OK);
    let info = home.json(&["theme", "info", "dev.example.fixture"], OK);
    assert_eq!(info["data"]["signing"], "unsigned");
}
