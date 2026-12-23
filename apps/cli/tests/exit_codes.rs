//! Exit code contract (CLI-001): exercise the binary's usage, unsupported,
//! invalid-package and not-found exits, plus verify the JSON envelope's
//! complete kind-to-exit mapping.
//!
//! The state-changing theme commands (CLI-002) are exercised with a
//! temporary GLINT_HOME in tests/cli_roundtrip.rs. Permission denial is
//! covered by typed-error unit tests; tests/ipc_client.rs exercises the
//! daemon-unavailable and timeout exit paths against real processes.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use support::schema;

const OK: i32 = 0;
const USAGE: i32 = 2;
const UNSUPPORTED: i32 = 3;
const INVALID_PACKAGE: i32 = 4;
const NOT_FOUND: i32 = 7;
const INVALID_MANIFEST: i32 = 12;

/// Every failure kind with its exit code, as documented.
const KINDS: [(i64, &str); 18] = [
    (1, "failure"),
    (2, "usage"),
    (3, "unsupported"),
    (4, "invalid-package"),
    (5, "permission-denied"),
    (6, "daemon-unavailable"),
    (7, "not-found"),
    (8, "timeout"),
    (9, "auth-required"),
    (10, "download-failed"),
    (11, "hash-mismatch"),
    (12, "invalid-manifest"),
    (13, "missing-capability"),
    (14, "dependency-conflict"),
    (15, "filesystem-full"),
    (16, "renderer-start-failed"),
    (17, "native-apply-failed"),
    (18, "rollback-incomplete"),
];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn glint(args: &[&str]) -> Output {
    // `output()` gives the child a null stdin and piped stdout/stderr, so it
    // never sees a terminal.
    Command::new(env!("CARGO_BIN_EXE_glint"))
        .args(args)
        .output()
        .expect("run glint")
}

fn output_schema() -> Value {
    let path = repo_root().join("schemas/glint-cli-output-v1.schema.json");
    serde_json::from_str(&fs::read_to_string(path).expect("read schema")).expect("schema JSON")
}

/// Run with `--json`, check the exit code, the empty stderr and the schema,
/// and return the envelope.
fn json(args: &[&str], expected_exit: i32) -> Value {
    let mut all = args.to_vec();
    all.push("--json");
    let output = glint(&all);
    let stdout = String::from_utf8(output.stdout).expect("UTF-8 stdout");
    assert_eq!(
        output.status.code(),
        Some(expected_exit),
        "glint {all:?}\n{stdout}"
    );
    assert!(
        output.stderr.is_empty(),
        "--json keeps stderr empty: {all:?}"
    );
    let envelope: Value = serde_json::from_str(&stdout).expect("stdout is one JSON document");
    let errors = schema::validate(&output_schema(), &envelope);
    assert!(errors.is_empty(), "glint {all:?}: {errors:#?}\n{stdout}");
    assert_eq!(envelope["exitCode"], expected_exit);
    envelope
}

fn error_kind(envelope: &Value) -> &str {
    envelope["error"]["kind"].as_str().expect("error.kind")
}

#[test]
fn version_and_help_succeed() {
    let envelope = json(&["--version"], OK);
    assert_eq!(envelope["data"]["version"], env!("CARGO_PKG_VERSION"));
    json(&["version"], OK);
    let help = json(&["--help"], OK);
    let kinds: Vec<(i64, &str)> = help["data"]["exitCodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["code"].as_i64().unwrap(), e["kind"].as_str().unwrap()))
        .collect();
    assert_eq!(kinds[0], (0, "ok"));
    assert_eq!(kinds[1..], KINDS);

    let plain = glint(&["--version"]);
    assert_eq!(plain.status.code(), Some(OK));
    assert_eq!(
        String::from_utf8(plain.stdout).unwrap().trim(),
        format!("glint {}", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(glint(&[]).status.code(), Some(OK));
}

#[test]
fn usage_errors_exit_2() {
    for args in [
        &["frobnicate"][..],
        &["theme", "frobnicate"],
        &["registry"],
        &["theme", "import"],
        &["theme", "list", "extra"],
        &["theme", "list", "--bogus"],
    ] {
        let envelope = json(args, USAGE);
        assert_eq!(error_kind(&envelope), "usage", "{args:?}");
    }
    assert_eq!(json(&["frobnicate"], USAGE)["command"], Value::Null);
}

#[cfg(unix)]
#[test]
fn non_unicode_argument_preserves_global_json_output() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let path = OsStr::from_bytes(b"fixture-\xff.glint");
    let json_flag = OsStr::new("--json");
    let delimiter = OsStr::new("--");
    let schema = output_schema();

    for args in [
        [json_flag, path].as_slice(),
        [path, json_flag].as_slice(),
        [json_flag, delimiter, path].as_slice(),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_glint"))
            .args(["theme", "validate"])
            .args(args)
            .output()
            .expect("run glint");
        assert_eq!(output.status.code(), Some(USAGE), "{args:?}");
        assert!(output.stderr.is_empty(), "{args:?}: {:?}", output.stderr);
        let envelope: Value =
            serde_json::from_slice(&output.stdout).expect("stdout is one JSON document");
        let errors = schema::validate(&schema, &envelope);
        assert!(errors.is_empty(), "{args:?}: {errors:#?}");
        assert_eq!(envelope["exitCode"], USAGE, "{args:?}");
        assert_eq!(error_kind(&envelope), "usage", "{args:?}");
        assert_eq!(envelope["error"]["code"], "GLINT_CLI_USAGE", "{args:?}");
    }
}

#[cfg(unix)]
#[test]
fn non_unicode_argument_does_not_enable_json_for_positional_or_inexact_flags() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    for args in [
        [
            OsStr::from_bytes(b"fixture-\xff.glint"),
            OsStr::new("--"),
            OsStr::new("--json"),
        ]
        .as_slice(),
        [
            OsStr::new("--"),
            OsStr::new("--json"),
            OsStr::from_bytes(b"fixture-\xff.glint"),
        ]
        .as_slice(),
        [OsStr::from_bytes(b"--json\xff")].as_slice(),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_glint"))
            .args(["theme", "validate"])
            .args(args)
            .output()
            .expect("run glint");
        assert_eq!(output.status.code(), Some(USAGE), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}: {:?}", output.stdout);
        assert!(
            String::from_utf8_lossy(&output.stderr).starts_with("error[usage]:"),
            "{args:?}: {:?}",
            output.stderr
        );
    }
}

#[test]
fn interactive_chooser_needs_a_terminal() {
    let envelope = json(&["theme"], USAGE);
    assert_eq!(envelope["error"]["code"], "GLINT_CLI_MISSING_SUBCOMMAND");
    let plain = glint(&["theme"]);
    assert_eq!(plain.status.code(), Some(USAGE));
}

#[test]
fn every_unimplemented_command_exits_3_and_never_succeeds() {
    let help = json(&["--help"], OK);
    for command in help["data"]["commands"].as_array().unwrap() {
        if command["status"] == "implemented" || command["name"] == "theme" {
            continue;
        }
        let usage = command["usage"].as_str().unwrap();
        // Fill required placeholders (bare UPPERCASE words) with a value.
        let args: Vec<&str> = usage
            .split_whitespace()
            .skip(1)
            .filter(|word| !word.starts_with('['))
            .filter(|word| !(word.ends_with(']')))
            .map(|word| {
                if word.chars().all(|c| c.is_ascii_uppercase()) {
                    "x"
                } else {
                    word
                }
            })
            .collect();
        let envelope = json(&args, UNSUPPORTED);
        assert_eq!(error_kind(&envelope), "unsupported", "{args:?}");
        assert_eq!(envelope["error"]["code"], "GLINT_CLI_NOT_IMPLEMENTED");
        assert_eq!(envelope["command"], command["name"]);
        assert_eq!(
            envelope["error"]["details"]["plannedIn"],
            command["plannedIn"]
        );
    }
    // Every command works now, but this one only looks for updates (INS-008).
    let envelope = json(&["theme", "update"], UNSUPPORTED);
    assert_eq!(error_kind(&envelope), "unsupported");
    assert_eq!(envelope["error"]["code"], "GLINT_CLI_NOT_IMPLEMENTED");
    assert_eq!(envelope["command"], "theme update");
    assert_eq!(envelope["error"]["details"]["plannedIn"], "INS-008");
}

#[test]
fn validate_accepts_a_valid_package() {
    let fixture = repo_root().join("tests/package-fixtures/valid-minimal");
    let envelope = json(&["theme", "validate", fixture.to_str().unwrap()], OK);
    assert_eq!(envelope["data"]["valid"], true);
    assert_eq!(envelope["data"]["package"]["id"], "dev.example.minimal");
    assert_eq!(envelope["data"]["source"]["kind"], "local-directory");
    assert_eq!(
        envelope["data"]["archive"]["sha256"]
            .as_str()
            .unwrap()
            .len(),
        64
    );
}

#[test]
fn validate_accepts_the_bundled_default_theme() {
    let theme = repo_root().join("themes/default");
    let envelope = json(&["theme", "validate", theme.to_str().unwrap()], OK);
    assert_eq!(envelope["data"]["package"]["id"], "official.default");
    assert_eq!(
        envelope["data"]["package"]["requiredCapabilities"],
        Value::Array(Vec::new())
    );
}

#[test]
fn invalid_surfaces_exit_12_with_the_surface_code_and_pointer() {
    let dir = tempfile::tempdir().unwrap();
    let theme = dir.path().join("theme");
    let source = repo_root().join("tests/package-fixtures/installable-panel");
    for rel in ["glint.json", "surfaces/panel/index.html"] {
        let to = theme.join(rel);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(source.join(rel), &to).unwrap();
    }
    let manifest = fs::read_to_string(theme.join("glint.json")).unwrap();
    let manifest = manifest.replace(
        r#""entry": "surfaces/panel/index.html""#,
        r#""entry": "surfaces/panel/index.html", "placement": { "kind": "desktop" }"#,
    );
    fs::write(theme.join("glint.json"), manifest).unwrap();

    let envelope = json(
        &["theme", "validate", theme.to_str().unwrap()],
        INVALID_MANIFEST,
    );
    assert_eq!(error_kind(&envelope), "invalid-manifest");
    assert_eq!(
        envelope["error"]["code"],
        "GLINT_SURFACE_UNSUPPORTED_PLACEMENT"
    );
    let details = &envelope["error"]["details"];
    assert_eq!(details["packageCode"], "GLINT_PACKAGE_INVALID_SURFACE");
    assert_eq!(
        details["surfaceCode"],
        "GLINT_SURFACE_UNSUPPORTED_PLACEMENT"
    );
    assert_eq!(details["pointer"], "/surfaces/panel/placement/kind");
}

#[test]
fn invalid_packages_exit_4_or_12_with_the_underlying_code() {
    let dir = tempfile::tempdir().unwrap();

    let theme = dir.path().join("theme");
    fs::create_dir(&theme).unwrap();
    fs::write(
        theme.join("glint.json"),
        r#"{"schemaVersion":1,"kind":"theme","name":"No id"}"#,
    )
    .unwrap();
    let envelope = json(
        &["theme", "validate", theme.to_str().unwrap()],
        INVALID_MANIFEST,
    );
    assert_eq!(error_kind(&envelope), "invalid-manifest");
    assert_eq!(envelope["error"]["code"], "GLINT_MANIFEST_MISSING_ID");
    let details = &envelope["error"]["details"];
    assert_eq!(details["sourceCode"], "GLINT_SOURCE_PACKAGE_REJECTED");
    assert_eq!(details["packageCode"], "GLINT_PACKAGE_INVALID_MANIFEST");
    assert_eq!(details["manifestCode"], "GLINT_MANIFEST_MISSING_ID");

    let not_zip = dir.path().join("broken.glint");
    fs::write(&not_zip, b"definitely not a zip archive").unwrap();
    let envelope = json(
        &["theme", "validate", not_zip.to_str().unwrap()],
        INVALID_PACKAGE,
    );
    assert_eq!(envelope["error"]["code"], "GLINT_PACKAGE_NOT_ZIP");

    // Human mode: same exit code, message on stderr, nothing on stdout.
    let plain = glint(&["theme", "validate", not_zip.to_str().unwrap()]);
    assert_eq!(plain.status.code(), Some(INVALID_PACKAGE));
    assert!(plain.stdout.is_empty());
    let stderr = String::from_utf8(plain.stderr).unwrap();
    assert!(stderr.starts_with("error[invalid-package]:"), "{stderr}");
    assert!(
        stderr.contains("\n  hint: Get the package again."),
        "{stderr}"
    );
}

/// Path arguments are read with the theme source grammar (SRC-002): a pasted
/// URL, SSH source or network path is refused as what it is, with nothing
/// opened.
#[test]
fn dangerous_sources_are_refused_before_anything_is_opened() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("glint");
    for (source, exit, code) in [
        (
            "file:///etc/a.glint",
            USAGE,
            "GLINT_SOURCE_URL_DISALLOWED_SCHEME",
        ),
        ("ext::sh -c id", USAGE, "GLINT_SOURCE_URL_DISALLOWED_SCHEME"),
        (
            "git@github.com:a/b.git",
            USAGE,
            "GLINT_SOURCE_URL_SSH_SHORTHAND",
        ),
        (
            r"\\server\share\a.glint",
            USAGE,
            "GLINT_SOURCE_URL_NETWORK_PATH",
        ),
        (
            "~//etc/a.glint",
            USAGE,
            "GLINT_SOURCE_URL_INVALID_LOCAL_PATH",
        ),
        (
            "https://x.example/a.git",
            UNSUPPORTED,
            "GLINT_SOURCE_UNSUPPORTED",
        ),
    ] {
        for command in ["validate", "import"] {
            let output = Command::new(env!("CARGO_BIN_EXE_glint"))
                .args(["theme", command, source, "--json"])
                .env("GLINT_HOME", &root)
                .output()
                .expect("run glint");
            assert_eq!(output.status.code(), Some(exit), "{command} {source}");
            let envelope: Value = serde_json::from_slice(&output.stdout).unwrap();
            let errors = schema::validate(&output_schema(), &envelope);
            assert!(errors.is_empty(), "{command} {source}: {errors:#?}");
            assert_eq!(envelope["error"]["code"], code, "{command} {source}");
        }
    }
    assert!(!root.exists(), "no store was opened");
}

#[test]
fn a_home_relative_path_is_expanded() {
    let home = tempfile::tempdir().unwrap();
    let theme = home.path().join("minimal.glint");
    let fixture = repo_root().join("tests/package-fixtures/valid-minimal");
    glint_package::pack_directory(&fixture, &theme).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_glint"))
        .args(["theme", "validate", "~/minimal.glint", "--json"])
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .output()
        .expect("run glint");
    let envelope: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(OK), "{envelope}");
    assert_eq!(envelope["data"]["package"]["id"], "dev.example.minimal");
}

#[test]
fn missing_paths_exit_7() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.glint");
    let envelope = json(&["theme", "validate", missing.to_str().unwrap()], NOT_FOUND);
    assert_eq!(error_kind(&envelope), "not-found");
    assert_eq!(envelope["error"]["code"], "GLINT_SOURCE_NOT_FOUND");
}

#[test]
fn failure_schema_pairs_each_kind_with_its_exit_code() {
    let schema = output_schema();
    let mut envelope = json(&["theme", "update", "x"], UNSUPPORTED);
    for (expected, kind) in KINDS {
        envelope["error"]["kind"] = Value::from(kind);
        for code in 1..=18 {
            envelope["exitCode"] = Value::from(code);
            let errors = schema::validate(&schema, &envelope);
            assert_eq!(
                errors.is_empty(),
                code == expected,
                "{kind}/{code}: {errors:?}"
            );
        }
    }
}

#[test]
fn schema_checker_rejects_malformed_envelopes() {
    let schema = output_schema();
    let good = json(&["theme", "update", "x"], UNSUPPORTED);
    let mut cases = Vec::new();
    let mut ok_with_error = good.clone();
    ok_with_error["ok"] = Value::Bool(true);
    cases.push(ok_with_error);
    let mut wrong_kind = good.clone();
    wrong_kind["error"]["kind"] = Value::from("oops");
    cases.push(wrong_kind);
    let mut extra = good.clone();
    extra["extra"] = Value::Null;
    cases.push(extra);
    let mut bad_code = good.clone();
    bad_code["error"]["code"] = Value::from("not-a-code");
    cases.push(bad_code);
    let mut zero_exit = good;
    zero_exit["exitCode"] = Value::from(0);
    cases.push(zero_exit);
    for case in cases {
        assert!(!schema::validate(&schema, &case).is_empty(), "{case}");
    }
}
