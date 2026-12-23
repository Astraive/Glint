//! `glint theme create` (CRT-001): `cargo test -p glint-cli --test scaffold`.
//!
//! The templates that need a build are built and validated in
//! `tests/theme_build.rs`, which needs Node.js.

mod support;

use std::fs;
use std::path::Path;

use serde_json::{Value, json};
use support::home::Home;
use support::project::{Project, files};

const TEMPLATES: [&str; 4] = ["react-basic", "react-full-shell", "widget", "declarative"];

#[test]
fn each_template_is_a_theme_with_a_name_of_its_own() {
    for template in TEMPLATES {
        let project = Project::new("night-owl", template);
        let manifest = project.json_file("glint.json");
        assert_eq!(manifest["id"], "local.night-owl", "{template}");
        assert_eq!(manifest["name"], "Night Owl", "{template}");
        assert_eq!(manifest["version"], "0.1.0", "{template}");
        for file in files(&project.path()) {
            // `__proto__` is the build tool's own word.
            let text = project.read(&file).replace("__proto__", "");
            assert!(!text.contains("__"), "{template}: {file}");
        }
        for surface in manifest["surfaces"].as_object().unwrap().values() {
            let entry = surface["entry"].as_str().unwrap();
            let source = entry.replacen("dist/", "src/", 1);
            assert!(
                project.path().join(&source).is_file(),
                "{template}: {source}"
            );
        }
        let surfaces = manifest["surfaces"].as_object().unwrap();
        match template {
            "widget" => assert_eq!(surfaces.len(), 1),
            _ => assert!(surfaces.contains_key("panel") && surfaces.contains_key("launcher")),
        }
    }
}

#[test]
fn the_declarative_template_is_ready_as_it_is() {
    let project = Project::new("plain", "declarative");
    let report = &project.theme(&["validate", "--strict"], None, 0)["data"];
    assert_eq!(report["valid"], true);
    assert_eq!(report["warnings"], json!([]));
    assert_eq!(report["package"]["surfaces"], json!(["launcher", "panel"]));
    assert!(
        !files(&project.path())
            .iter()
            .any(|file| file.ends_with(".js"))
    );
}

/// Nothing has to be looked up or signed in to: what a new theme needs is in its
/// folder or on the npm registry, with a fixed version that Glint uses itself.
#[test]
fn a_react_template_needs_only_public_packages_that_glint_uses_too() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |file: &str| -> Value {
        serde_json::from_str(&fs::read_to_string(repository.join(file)).unwrap()).unwrap()
    };
    let default = read("themes/default/package.json");
    let build = read("packages/theme-build/package.json");
    for template in ["react-basic", "react-full-shell", "widget"] {
        let project = Project::new("night-owl", template);
        let package = project.json_file("package.json");
        assert_eq!(package["name"], "night-owl");
        for list in ["dependencies", "devDependencies"] {
            for (name, version) in package[list].as_object().unwrap() {
                if let Some(folder) = version.as_str().unwrap().strip_prefix("file:") {
                    let vendored = project.json_file(&format!("{folder}/package.json"));
                    assert_eq!(vendored["name"], name.as_str());
                    continue;
                }
                let ours = [&default, &build]
                    .into_iter()
                    .flat_map(|package| {
                        [
                            &package["dependencies"][name],
                            &package["devDependencies"][name],
                        ]
                    })
                    .find(|version| version.is_string());
                assert_eq!(Some(version), ours, "{template}: {name}");
            }
        }
        // The vendored packages stand alone.
        for file in files(&project.path().join("vendor")) {
            let text = project.read(&format!("vendor/{file}"));
            assert!(!text.contains("\"@glint/types\""), "{file}");
            assert!(!text.contains("\"@glint/theme-schema"), "{file}");
        }
    }
}

#[test]
fn nothing_is_overwritten_and_a_bad_request_creates_nothing() {
    let home = Home::new();
    let create = |args: &[&str], exit| {
        let args: Vec<&str> = ["theme", "create"].iter().chain(args).copied().collect();
        home.json(&args, exit)
    };
    for args in [
        ["Night Owl"].as_slice(),
        &["../owl"],
        &["owl-"],
        &["9--9"],
        &["owl", "--template", "vue"],
    ] {
        assert_eq!(
            create(args, 2)["error"]["code"],
            "GLINT_CLI_USAGE",
            "{args:?}"
        );
    }
    assert_eq!(fs::read_dir(home.work()).unwrap().count(), 0);

    let data = home.data(&["theme", "create", "owl"], "themeCreate");
    assert_eq!(data["template"], "react-basic");
    let before = files(&home.work());
    assert_eq!(data["files"], before.len());
    assert!(before.contains(&"owl/.gitignore".to_owned()));
    let again = create(&["owl", "--template", "widget"], 1);
    assert_eq!(again["error"]["code"], "GLINT_CLI_EXISTS");
    assert_eq!(files(&home.work()), before);
}
