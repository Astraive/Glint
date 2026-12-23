//! `glint theme build` (CRT-002): `cargo test -p glint-cli --test theme_build`.
//!
//! The ignored tests need Node.js and `pnpm install`; CI runs them with
//! `-- --ignored` on Linux and Windows.

mod support;

use std::collections::BTreeSet;

use serde_json::json;
use support::project::{Project, files};

/// Every surface has a page, the list says what each page loads, and nothing
/// comes from the network or from `node_modules`.
#[test]
#[ignore = "needs Node.js and pnpm install"]
fn each_template_builds_into_pages_that_stand_alone() {
    for template in ["react-basic", "react-full-shell", "widget"] {
        let project = Project::with_packages("night-owl", template);
        let refused = project.theme(&["validate"], None, 4);
        assert_eq!(refused["error"]["code"], "GLINT_CLI_NOT_BUILT");

        let report = project.theme(&["build"], None, 0);
        assert_eq!(report["data"]["warnings"], json!([]), "{template}");

        let manifest = project.json_file("glint.json");
        let list = project.json_file("dist/entrypoints.json");
        let built = files(&project.path().join("dist"));
        let mut loaded =
            BTreeSet::from(["entrypoints.json".to_owned(), "THIRD-PARTY.txt".to_owned()]);
        let surfaces = manifest["surfaces"].as_object().unwrap();
        assert_eq!(
            list["entrypoints"].as_object().unwrap().len(),
            surfaces.len()
        );
        for (id, surface) in surfaces {
            let entry = &list["entrypoints"][id];
            assert_eq!(entry["html"], surface["entry"], "{template}: {id}");
            let html = surface["entry"].as_str().unwrap();
            assert!(html.starts_with("dist/") && html.ends_with("/index.html"));
            for file in entry["files"].as_array().unwrap() {
                let file = file.as_str().unwrap().strip_prefix("dist/").unwrap();
                assert!(built.contains(&file.to_owned()), "{template}: {file}");
                loaded.insert(file.to_owned());
            }
        }
        let built: BTreeSet<String> = built.into_iter().collect();
        assert_eq!(built, loaded, "{template}: only what a page loads is there");
        for file in &built {
            assert!(!file.contains("node_modules"), "{file}");
            // A file name with the digest of its content, except the pages.
            let hashed = file.starts_with("scripts/") || file.starts_with("assets/");
            assert_eq!(
                hashed,
                !file.ends_with("index.html") && file.contains('/'),
                "{file}"
            );
            if file.ends_with(".html") || file.ends_with(".js") {
                let text = project.read(&format!("dist/{file}"));
                for remote in ["src=\"http", "from\"http", "import\"http", "node_modules"] {
                    assert!(!text.contains(remote), "{file}: {remote}");
                }
            }
        }

        let valid = project.theme(&["validate", "--strict"], None, 0);
        assert_eq!(valid["data"]["warnings"], json!([]), "{template}");
        // The same sources give the same files.
        let before = project.read("dist/entrypoints.json");
        project.theme(&["build"], None, 0);
        assert_eq!(project.read("dist/entrypoints.json"), before);
    }
}

#[test]
#[ignore = "needs Node.js and pnpm install"]
fn a_build_that_fails_says_why() {
    let project = Project::with_packages("night-owl", "widget");
    let page = project.read("src/clock/main.tsx");
    for (text, code, what) in [
        (
            page.replace("@glint/sdk/react", "https://example.com/sdk.js"),
            "GLINT_BUILD_REMOTE_IMPORT",
            "example.com",
        ),
        (
            page.replace("@glint/sdk/react", "left-pad"),
            "GLINT_BUILD_FAILED",
            "left-pad",
        ),
        (page + "\nconst =;\n", "GLINT_BUILD_FAILED", "main.tsx"),
    ] {
        project.write("src/clock/main.tsx", &text);
        let error = &project.theme(&["build"], None, 1)["error"];
        assert_eq!(error["code"], "GLINT_CLI_BUILD_FAILED");
        assert_eq!(error["details"]["buildCode"], code, "{error}");
        assert!(error["message"].as_str().unwrap().contains(what), "{error}");
        assert!(!project.path().join("dist").exists());
    }
}

#[test]
#[ignore = "needs Node.js"]
fn packages_that_are_not_installed_are_named_as_the_reason() {
    let project = Project::new("night-owl", "widget");
    let error = &project.theme(&["build"], None, 7)["error"];
    assert_eq!(error["code"], "GLINT_CLI_BUILD_TOOL_MISSING");
    assert!(error["message"].as_str().unwrap().contains("npm install"));
}

#[test]
fn what_cannot_be_built_is_told_apart() {
    let nothing = tempfile::tempdir().unwrap();
    let project = Project::new("night-owl", "widget");
    let error = &project.theme(&["build"], Some(nothing.path()), 3)["error"];
    assert_eq!(error["code"], "GLINT_CLI_NO_NODE");
    let error = &project.theme(&["build", "src"], None, 7)["error"];
    assert_eq!(error["code"], "GLINT_CLI_NO_THEME");
    let finished = Project::new("plain", "declarative");
    let error = &finished.theme(&["build"], None, 2)["error"];
    assert_eq!(error["code"], "GLINT_CLI_USAGE");
}
