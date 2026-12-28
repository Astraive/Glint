//! `registry.json` v1 (REG-001) against the shared cases, which were checked
//! with the draft schema of `glint-library` as well.
//!
//! Run with `cargo test -p glint-schema --test registry`.

use std::path::Path;

use glint_schema::{MAX_REGISTRY_INDEX_BYTES, Platform, parse_registry_index};
use serde_json::Value;

fn cases(group: &str) -> Vec<Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/package-fixtures/registry/cases.json");
    let document: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let cases = document[group].as_array().unwrap().clone();
    assert!(!cases.is_empty(), "{group}");
    cases
}

#[test]
fn what_the_schema_accepts_is_read() {
    for case in cases("valid") {
        let index = parse_registry_index(&case["index"].to_string())
            .unwrap_or_else(|error| panic!("{}: {error}", case["name"]));
        assert_eq!(index.name, "Synthetic test registry");
        assert_eq!(
            index.packages.len(),
            case["index"]["packages"].as_array().unwrap().len()
        );
    }
    let index = parse_registry_index(&cases("valid")[0]["index"].to_string()).unwrap();
    let entry = &index.packages[0];
    assert_eq!(entry.id, "dev.example.lantern");
    assert_eq!(entry.version.to_string(), "1.2.3-rc.1+fixture");
    assert_eq!(
        entry.platforms,
        [Platform::Windows, Platform::Linux, Platform::Macos]
    );
    assert_eq!(entry.preview, "images/Lantern Preview.png");
    assert!(entry.integrity.as_str().starts_with("sha256:0123456789"));
}

/// DOC-004: whoever copies the list from the guide gets one that works.
#[test]
fn the_list_in_the_publishing_guide_is_read() {
    let guide = include_str!("../../../docs/publishing.md");
    let (_, rest) = guide.split_once("```json\n").unwrap();
    let (list, _) = rest.split_once("```").unwrap();
    assert_eq!(parse_registry_index(list).unwrap().packages.len(), 1);
}

#[test]
fn everything_else_is_refused_with_its_place() {
    for group in ["invalid", "stricter"] {
        for case in cases(group) {
            let error = parse_registry_index(&case["index"].to_string())
                .expect_err(case["name"].as_str().unwrap());
            assert_eq!(
                error.pointer(),
                case["pointer"].as_str().unwrap(),
                "{}: {error}",
                case["name"]
            );
        }
    }
}

#[test]
fn a_document_that_is_no_index_is_refused() {
    let entry = cases("valid")[0]["index"].to_string();
    let twice = entry.replacen('{', r#"{"name":"another","#, 1);
    for text in ["", "null", "[]", "<!doctype html>", twice.as_str()] {
        assert!(parse_registry_index(text).is_err(), "{text:.40}");
    }
    let large = " ".repeat(MAX_REGISTRY_INDEX_BYTES + 1);
    assert!(parse_registry_index(&large).is_err());
}
