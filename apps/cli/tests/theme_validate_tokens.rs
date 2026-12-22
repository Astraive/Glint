//! Tokens files in `glint theme validate` and `glint theme import` (PKG-009):
//! both report the same code, pointer and problems, the same whether the CLI
//! works offline or through a running core, and a refusal leaves the live
//! profile alone.
//!
//! The documents are the corpus shared with the TypeScript validator. Run
//! with `cargo test -p glint-cli --test theme_validate_tokens`.

mod support;
#[path = "../../../crates/glint-package/tests/support/mod.rs"]
mod zip;

use std::fs;
use std::path::PathBuf;

use serde_json::{Value, json};
use support::daemon::Daemon;
use support::home::Home;
use zip::{RawEntry, build_zip, good_entries, tokens_case_text, tokens_cases};

const OK: i32 = 0;
const INVALID_PACKAGE: i32 = 4;

/// Write a `.glint` whose tokens file is `tokens`.
fn archive(home: &Home, name: &str, tokens: &[u8]) -> PathBuf {
    let mut entries = good_entries();
    entries.retain(|entry| entry.name != b"theme/tokens.json");
    entries.push(RawEntry::deflated("theme/tokens.json", tokens));
    let path = home.work().join(format!("{name}.glint"));
    fs::write(&path, build_zip(&entries)).unwrap();
    path
}

/// The parts of an error that do not depend on the command or its route.
fn report(envelope: &Value) -> Value {
    let error = &envelope["error"];
    let mut details = error["details"].clone();
    let fields = details.as_object_mut().unwrap();
    for key in ["route", "ipcCode"] {
        fields.remove(key);
    }
    json!({
        "kind": error["kind"],
        "code": error["code"],
        "message": error["message"],
        "details": details,
    })
}

#[test]
fn import_and_validate_report_the_same_token_problems() {
    let home = Home::new();
    home.json(&["safe-mode"], OK);
    let before = home.state();

    let mut refused = Vec::new();
    for (index, case) in tokens_cases("invalid").iter().enumerate() {
        let name = format!("invalid-{index}");
        let path = archive(&home, &name, tokens_case_text(case).as_bytes());
        let path = path.to_str().unwrap().to_owned();
        let validated = report(&home.json(&["theme", "validate", &path], INVALID_PACKAGE));

        let first = &case["problems"][0];
        let details = &validated["details"];
        assert_eq!(validated["code"], first["code"], "{}", case["name"]);
        assert_eq!(details["packageCode"], "GLINT_PACKAGE_INVALID_TOKENS");
        assert_eq!(details["tokenCode"], first["code"]);
        assert_eq!(details["pointer"], first["pointer"]);
        let problems: Vec<Value> = details["tokenProblems"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| json!({ "code": p["code"], "pointer": p["pointer"] }))
            .collect();
        assert_eq!(json!(problems), case["problems"], "{}", case["name"]);

        let imported = report(&home.json(&["theme", "import", &path], INVALID_PACKAGE));
        assert_eq!(imported, validated, "{}", case["name"]);
        refused.push((path, validated));
    }
    assert_eq!(home.state(), before, "a refusal changes nothing");

    // The same packages through a running core.
    let daemon = Daemon::start(&home.root());
    let before = home.state();
    for (path, validated) in &refused {
        let imported = home.json(&["theme", "import", path], INVALID_PACKAGE);
        assert_eq!(imported["error"]["details"]["route"], "daemon");
        assert_eq!(&report(&imported), validated, "{path}");
    }
    assert_eq!(home.state(), before, "a refusal changes nothing");
    let (code, out) = daemon.stop();
    assert_eq!(code, Some(0), "{out}");
}

#[test]
fn a_theme_directory_reports_every_contrast_and_missing_token_problem() {
    let home = Home::new();
    let theme = home.work().join("theme");
    for entry in good_entries() {
        let name = String::from_utf8(entry.name).unwrap();
        if name.ends_with('/') {
            continue;
        }
        let path = theme.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, entry.data).unwrap();
    }
    let args = ["theme", "validate", theme.to_str().unwrap()];
    let accepted = home.json(&args, OK);
    assert!(
        accepted["data"]["checked"]
            .as_array()
            .unwrap()
            .contains(&json!("design-tokens"))
    );

    let tokens = theme.join("theme/tokens.json");
    let text = fs::read_to_string(&tokens).unwrap();
    let text = text
        .replace(
            r##""text.muted": "#aaaaaa""##,
            r##""text.muted": "#555555""##,
        )
        .replace("    \"space.xs\": \"2px\",\n", "")
        .replace("    \"radius.lg\": \"9px\",\n", "");
    fs::write(&tokens, text).unwrap();
    let error = &home.json(&args, INVALID_PACKAGE)["error"];
    let codes: Vec<&str> = error["details"]["tokenProblems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["code"].as_str().unwrap())
        .collect();
    assert_eq!(
        codes,
        [
            "GLINT_TOKENS_LOW_CONTRAST",
            "GLINT_TOKENS_LOW_CONTRAST",
            "GLINT_TOKENS_MISSING_TOKEN",
            "GLINT_TOKENS_MISSING_TOKEN",
        ]
    );
    // The human output names all of them too.
    let message = error["message"].as_str().unwrap();
    for part in [
        "/colorSchemes/dark/text.muted",
        "\"surface.default\"",
        "/tokens/space.xs",
        "/tokens/radius.lg",
    ] {
        assert!(message.contains(part), "{part} missing in {message}");
    }
}

#[test]
fn oversized_and_binary_tokens_files_are_refused() {
    let home = Home::new();
    for (name, tokens, code) in [
        (
            "oversized",
            vec![b' '; 300 * 1024],
            "GLINT_TOKENS_TOO_LARGE",
        ),
        ("binary", vec![0xFF; 64], "GLINT_TOKENS_INVALID_JSON"),
    ] {
        let path = archive(&home, name, &tokens);
        for command in ["validate", "import"] {
            let args = ["theme", command, path.to_str().unwrap()];
            let error = &home.json(&args, INVALID_PACKAGE)["error"];
            assert_eq!(error["code"], code, "{command} {name}");
            assert_eq!(error["details"]["pointer"], "", "{command} {name}");
        }
    }
}
