//! `package-integrity.json` v1 (PKG-006).
//!
//! Run with `cargo test -p glint-schema --test integrity`.

use glint_schema::{
    MAX_PACKAGE_INTEGRITY_BYTES, SUPPORTED_PACKAGE_INTEGRITY_SCHEMA_VERSION,
    parse_package_integrity,
};
use serde_json::{Value, json};

fn digest(digit: char) -> String {
    format!("sha256:{}", String::from(digit).repeat(64))
}

fn good() -> Value {
    json!({
        "$schema": "https://example.invalid/hint.json",
        "schemaVersion": 1,
        "fileCount": 2,
        "files": { "glint.json": digest('0'), "theme/tokens.json": digest('a') },
    })
}

#[test]
fn a_list_gives_the_count_and_every_digest() {
    let parsed = parse_package_integrity(good().to_string().as_bytes()).unwrap();
    assert_eq!(parsed.file_count, 2);
    assert_eq!(parsed.files.len(), 2);
    assert_eq!(parsed.files["glint.json"], [0x00; 32]);
    assert_eq!(parsed.files["theme/tokens.json"], [0xaa; 32]);
}

#[test]
fn anything_else_is_refused_at_its_place() {
    let with = |key: &str, value: Value| {
        let mut document = good();
        document[key] = value;
        document.to_string()
    };
    let without = |key: &str| {
        let mut document = good();
        document.as_object_mut().unwrap().remove(key);
        document.to_string()
    };
    let bad_file = "/files/theme~1tokens.json";
    let file = |value: Value| with("files", json!({ "theme/tokens.json": value }));
    let cases = [
        ("not json".to_owned(), ""),
        ("[]".to_owned(), ""),
        (without("schemaVersion"), ""),
        (without("fileCount"), ""),
        (without("files"), ""),
        (with("schemaVersion", json!(2)), "/schemaVersion"),
        (with("schemaVersion", json!("1")), "/schemaVersion"),
        (with("fileCount", json!(-1)), "/fileCount"),
        (with("fileCount", json!(1.5)), "/fileCount"),
        (with("files", json!([])), "/files"),
        (with("signature", json!("trust me")), ""),
        (file(json!(1)), bad_file),
        (file(json!("0".repeat(64))), bad_file),
        (file(json!(digest('A'))), bad_file),
        (file(json!(format!("{}0", digest('0')))), bad_file),
        (file(json!(format!("sha512:{}", "0".repeat(64)))), bad_file),
        // Two digests for one file.
        (
            format!(
                r#"{{"schemaVersion":1,"fileCount":1,"files":{{"a":"{0}","a":"{0}"}}}}"#,
                digest('0')
            ),
            "",
        ),
    ];
    for (document, pointer) in cases {
        let error = parse_package_integrity(document.as_bytes())
            .expect_err(&format!("must be refused: {document}"));
        assert_eq!(error.pointer(), pointer, "{document}: {error}");
        assert!(!error.message().is_empty());
    }
    assert!(parse_package_integrity(b"{\"schemaVersion\": \"\xff\"}").is_err());
    let large = vec![b' '; MAX_PACKAGE_INTEGRITY_BYTES + 1];
    assert!(
        parse_package_integrity(&large)
            .unwrap_err()
            .message()
            .contains("larger than")
    );
}

#[test]
fn the_json_schema_matches_the_parser() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../schemas/glint-package-integrity-v1.schema.json"
    );
    let schema: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(schema["x-glint-status"], "proposed");
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(
        schema["required"],
        json!(["schemaVersion", "fileCount", "files"])
    );
    assert_eq!(
        schema["properties"]["schemaVersion"]["const"],
        SUPPORTED_PACKAGE_INTEGRITY_SCHEMA_VERSION
    );
    let mut properties: Vec<&String> = schema["properties"].as_object().unwrap().keys().collect();
    properties.sort();
    assert_eq!(
        properties,
        ["$schema", "fileCount", "files", "schemaVersion"]
    );
    assert_eq!(
        schema["properties"]["files"]["additionalProperties"]["pattern"],
        "^sha256:[0-9a-f]{64}$"
    );
}
