//! `glint theme validate` (CRT-003): one seeded defect at a time gives a
//! diagnostic of its own. `cargo test -p glint-cli --test theme_validate`.
//!
//! The clean theme is the declarative template, so no build is needed. What the
//! package reader refuses on its own has more cases in `glint-package`.

mod support;

use serde_json::{Value, json};
use support::home::Home;
use support::project::Project;

const PANEL: &str = "surfaces/panel.html";

/// Validates the clean theme after `change`, and gives the findings or the error.
fn seeded(change: &dyn Fn(&Project), exit: i32) -> Value {
    let project = Project::new("clean", "declarative");
    change(&project);
    let envelope = project.theme(&["validate"], None, exit);
    if exit == 0 {
        envelope["data"]["warnings"].clone()
    } else {
        envelope["error"].clone()
    }
}

fn edit(project: &Project, file: &str, from: &str, to: &str) {
    let text = project.read(file);
    assert!(text.contains(from), "{file} has no {from}");
    project.write(file, &text.replacen(from, to, 1));
}

fn in_panel(project: &Project, html: &str) {
    edit(project, PANEL, "</body>", &format!("{html}\n  </body>"));
}

fn script(project: &Project, text: &str) {
    in_panel(project, r#"<script type="module" src="panel.js"></script>"#);
    project.write("surfaces/panel.js", text);
}

type Change = Box<dyn Fn(&Project)>;

#[test]
fn each_seeded_defect_has_a_diagnostic_of_its_own() {
    let manifest = |from: &'static str, to: &'static str| -> Change {
        Box::new(move |project| edit(project, "glint.json", from, to))
    };
    let panel = |html: &'static str| -> Change { Box::new(move |project| in_panel(project, html)) };
    let js = |text: &'static str| -> Change { Box::new(move |project| script(project, text)) };
    let defects: Vec<(&str, Change, i32, &str, &str)> = vec![
        // The manifest and its surfaces.
        (
            "no license",
            manifest("  \"license\": \"MIT\",\n", ""),
            12,
            "GLINT_MANIFEST_MISSING_FIELD",
            "license",
        ),
        (
            "a newer manifest",
            manifest("\"schemaVersion\": 1", "\"schemaVersion\": 2"),
            12,
            "GLINT_MANIFEST_UNSUPPORTED_SCHEMA_VERSION",
            "2",
        ),
        (
            "a capability that does not exist",
            manifest("\"surface.panel\"", "\"surface.pannel\""),
            12,
            "GLINT_PACKAGE_UNKNOWN_CAPABILITY",
            "surface.pannel",
        ),
        (
            "a surface without a width",
            manifest("\"width\": 480", "\"width\": 0"),
            12,
            "GLINT_SURFACE_OUT_OF_RANGE",
            "width",
        ),
        // Files.
        (
            "a page that is not there",
            manifest("surfaces/launcher.html", "surfaces/search.html"),
            4,
            "GLINT_PACKAGE_MISSING_REFERENCED_FILE",
            "surfaces/search.html",
        ),
        (
            "a style sheet that is not there",
            panel(r#"<link rel="stylesheet" href="more.css">"#),
            4,
            "GLINT_LINT_MISSING_FILE",
            "more.css",
        ),
        (
            "a picture from the network",
            panel(r#"<img alt="" src="https://example.com/a.png">"#),
            4,
            "GLINT_PACKAGE_REMOTE_REFERENCE",
            "example.com",
        ),
        (
            "a program",
            Box::new(|project| project.write("tools/setup.exe", "MZ")),
            4,
            "GLINT_PACKAGE_EXECUTABLE_CONTENT",
            "setup.exe",
        ),
        (
            "colors that nobody can read",
            Box::new(|project| {
                let tokens = project.json_file("theme/tokens.json");
                let dark = tokens["colorSchemes"]["dark"]["background.default"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                let mut changed = tokens.clone();
                changed["colorSchemes"]["dark"]["text.primary"] = json!(dark);
                project.write("theme/tokens.json", &changed.to_string());
            }),
            4,
            "GLINT_TOKENS_LOW_CONTRAST",
            "text.primary",
        ),
        // Limits.
        (
            "folders in folders",
            Box::new(|project| project.write(&format!("{}a.txt", "a/".repeat(17)), "deep")),
            4,
            "GLINT_PACKAGE_UNSAFE_PATH",
            "a/a/a",
        ),
        // What does not run in Glint.
        (
            "a script in the page",
            panel("<script>document.title = 'x'</script>"),
            4,
            "GLINT_LINT_INLINE_SCRIPT",
            "script",
        ),
        (
            "a script in an attribute",
            panel(r#"<button onclick="go()">Go</button>"#),
            4,
            "GLINT_LINT_INLINE_SCRIPT",
            "onclick",
        ),
        (
            "a frame",
            panel(r#"<iframe title="x" src="launcher.html"></iframe>"#),
            4,
            "GLINT_LINT_FORBIDDEN_ELEMENT",
            "iframe",
        ),
        (
            "a request to the network",
            js("const url = 'x';\nawait fetch(url);\n"),
            4,
            "GLINT_LINT_FORBIDDEN_API",
            "fetch",
        ),
        (
            "code made from text",
            js("eval('1');\n"),
            4,
            "GLINT_LINT_FORBIDDEN_API",
            "eval",
        ),
        (
            "storage of the browser",
            js("localStorage.x = 1;\n"),
            4,
            "GLINT_LINT_FORBIDDEN_API",
            "localStorage",
        ),
        (
            "a package that was not bundled",
            js("import React from 'react';\nReact;\n"),
            4,
            "GLINT_LINT_NOT_BUILT",
            "react",
        ),
        (
            "a module that is not there",
            js("import './more.js';\n"),
            4,
            "GLINT_LINT_MISSING_FILE",
            "more.js",
        ),
        // Versions. Another Glint may fit the last two, so they are warnings.
        (
            "a newer Glint",
            manifest("\"glint\": \">=0.0.0\"", "\"glint\": \">=99.0.0\""),
            0,
            "GLINT_COMPAT_GLINT_VERSION",
            "99.0.0",
        ),
        (
            "a newer renderer",
            manifest("\"entrypointVersion\": 1", "\"entrypointVersion\": 9"),
            12,
            "GLINT_MANIFEST_UNSUPPORTED_RENDERER",
            "9",
        ),
        (
            "a newer SDK",
            manifest(
                "\"glint\": \">=0.0.0\"",
                "\"glint\": \">=0.0.0\", \"sdk\": \">=99.0.0\"",
            ),
            0,
            "GLINT_COMPAT_SDK_VERSION",
            "99.0.0",
        ),
    ];
    let mut wrong = Vec::new();
    for (what, change, exit, code, says) in defects {
        let project = Project::new("clean", "declarative");
        change(&project);
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_glint"))
            .args(["theme", "validate", "--json"])
            .current_dir(project.path())
            .output()
            .unwrap();
        let envelope: Value = serde_json::from_slice(&output.stdout).unwrap();
        let (found, message) = if exit == 0 {
            let first = &envelope["data"]["warnings"][0];
            (first["code"].clone(), first["message"].to_string())
        } else {
            let error = &envelope["error"];
            (
                error["code"].clone(),
                format!("{} {}", error["message"], error["details"]),
            )
        };
        if output.status.code() != Some(exit) || found != code || !message.contains(says) {
            wrong.push(format!(
                "{what}: wanted {exit} {code} with {says:?}, got {:?} {envelope}",
                output.status.code()
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_clean_theme_passes_and_the_report_says_what_was_checked() {
    let home = Home::new();
    home.json(
        &["theme", "create", "clean", "--template", "declarative"],
        0,
    );
    let data = home.data(&["theme", "validate", "clean", "--strict"], "themeValidate");
    assert_eq!(data["warnings"], json!([]));
    for check in [
        "manifest-schema",
        "surface-definitions",
        "referenced-files",
        "forbidden-apis",
        "host-version-compatibility",
        "accessibility",
    ] {
        assert!(data["checked"].as_array().unwrap().contains(&json!(check)));
    }
}

/// The findings name the file and the line, and all of them are shown at once.
#[test]
fn a_finding_says_where_it_is() {
    let error = seeded(
        &|project| script(project, "const a = 1;\neval(a);\nnew WebSocket(a);\n"),
        4,
    );
    let findings = error["details"]["findings"].as_array().unwrap();
    let places: Vec<(&Value, &Value)> = findings
        .iter()
        .map(|finding| (&finding["file"], &finding["line"]))
        .collect();
    let file = json!("surfaces/panel.js");
    assert_eq!(places, [(&file, &json!(2)), (&file, &json!(3))], "{error}");
}

/// Words in a text, and names of the theme's own, are not calls.
#[test]
fn code_that_only_looks_forbidden_passes() {
    let warnings = seeded(
        &|project| {
            script(
                project,
                "// eval(1)\nconst note = \"fetch(url)\";\nconst api = { fetch() {} };\napi.fetch();\nconsole.log(`${note} eval(2)`, /eval\\(/);\n",
            );
        },
        0,
    );
    assert_eq!(warnings, json!([]));
}
