//! `glint theme dev` (CRT-005) and what it refuses (SRF-006).
//! `cargo test -p glint-cli --test theme_dev`; the ignored tests need Node.js and
//! `pnpm install`, and CI runs them on Linux and Windows.

mod support;

use std::fs;
use std::path::Path;

use serde_json::{Value, json};
use support::preview::Running;
use support::project::Project;

#[test]
fn a_page_written_by_hand_is_loaded_again_alone() {
    let project = Project::new("plain", "declarative");
    let running = Running::start(&project.path(), &["dev", "--platform", "windows"]);
    let before = running.state();
    let page = project.read("surfaces/launcher.html");
    let state = running.after(|| {
        let changed = page.replace("</body>", "<p>Changed</p></body>");
        assert_ne!(changed, page);
        project.write("surfaces/launcher.html", &changed);
    });
    assert_eq!(state["problem"], Value::Null);
    let frame = Running::frame;
    assert_eq!(frame(&state, "panel"), frame(&before, "panel"));
    assert_ne!(frame(&state, "launcher"), frame(&before, "launcher"));

    // A page that no import would take is not shown; the good one stays.
    let broken = running.after(|| {
        let script = page.replace("</body>", "<script>1</script></body>");
        project.write("surfaces/launcher.html", &script);
    });
    assert_eq!(broken["problem"]["code"], "GLINT_LINT_INLINE_SCRIPT");
    assert_eq!(broken["desktops"], state["desktops"]);

    // A capability this platform lacks is warned about as soon as it is named.
    running.after(|| project.write("surfaces/launcher.html", &page));
    let manifest = project.read("glint.json");
    let named = manifest.replace(
        "\"surface.panel\"",
        "\"surface.panel\", \"desktop.workspaces.switch\"",
    );
    assert_ne!(named, manifest);
    let warned = running.after(|| project.write("glint.json", &named));
    let warnings = warned["desktops"][0]["warnings"].to_string();
    assert!(warnings.contains("desktop.workspaces.switch, which is missing here"));
    running.stop();
}

#[test]
#[ignore = "needs Node.js and pnpm install"]
fn an_edit_of_a_react_theme_builds_and_loads_only_its_surface() {
    let project = Project::with_packages("night-owl", "react-basic");
    let running = Running::start(&project.path(), &["dev"]);
    let before = running.state();
    let frame = Running::frame;
    let source = project.read("src/launcher/main.tsx");
    let state = running.after(|| {
        project.write(
            "src/launcher/main.tsx",
            &format!("{source}\ndocument.title = \"Changed\";\n"),
        );
    });
    assert_eq!(state["problem"], Value::Null);
    assert_eq!(frame(&state, "panel"), frame(&before, "panel"));
    assert_ne!(frame(&state, "launcher"), frame(&before, "launcher"));

    let broken = running.after(|| project.write("src/launcher/main.tsx", "const =;"));
    assert_eq!(broken["problem"]["code"], "GLINT_BUILD_FAILED");
    assert_eq!(broken["desktops"], state["desktops"]);

    // A style of both surfaces loads both.
    let good = running.after(|| project.write("src/launcher/main.tsx", &source));
    let style = project.read("src/theme.css");
    let both = running.after(|| {
        project.write(
            "src/theme.css",
            &format!("{style}\nbody {{ margin: 1px; }}\n"),
        )
    });
    assert_eq!(both["problem"], Value::Null, "{both}");
    assert_ne!(frame(&both, "panel"), frame(&good, "panel"));
    assert_ne!(frame(&both, "launcher"), frame(&good, "launcher"));
    running.stop();
}

/// Every surface of the shared corpus in a manifest of its own.
fn corpus() -> Vec<(String, String, Value)> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/package-fixtures/surfaces/cases.json");
    let cases: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    let manifest = |case: &Value| {
        json!({
            "schemaVersion": 1, "kind": "theme", "id": "dev.example.corpus", "name": "Corpus",
            "version": "1.0.0", "author": { "name": "Fixture Author" }, "license": "MIT",
            "compatibility": { "glint": ">=0.0.0", "platforms": ["windows"] },
            "renderer": { "kind": "glint-web", "entrypointVersion": 1 },
            "surfaces": { (case["id"].as_str().unwrap()): case["surface"] },
        })
        .to_string()
    };
    cases["invalid"]
        .as_array()
        .unwrap()
        .iter()
        .map(|case| {
            let expected = json!({ "code": case["code"], "pointer": case["pointer"] });
            let name = case["name"].as_str().unwrap().to_owned();
            (name, manifest(case), expected)
        })
        .collect()
}

/// What `running` says about each case of the corpus.
fn verdicts(running: &Running, project: &Project) -> Vec<Value> {
    corpus()
        .iter()
        .map(|(name, manifest, _)| {
            let state = running.after(|| project.write("glint.json", manifest));
            let problem = &state["problem"];
            assert!(problem.is_object(), "{name} was accepted");
            json!({ "code": problem["code"], "pointer": problem["pointer"] })
        })
        .collect()
}

/// SRF-006: a theme that is built is checked by the TypeScript validator before
/// the build, one that is finished by the host's own parser. Both say the same
/// about every invalid definition, and what the corpus says.
#[test]
#[ignore = "needs Node.js and pnpm install"]
fn both_validators_refuse_the_shared_corpus_alike() {
    let finished = Project::new("plain", "declarative");
    let running = Running::start(&finished.path(), &["dev"]);
    let host = verdicts(&running, &finished);
    running.stop();
    let built = Project::with_packages("night-owl", "widget");
    let running = Running::start(&built.path(), &["dev"]);
    let creator = verdicts(&running, &built);
    // And the same theme is shown again once it is right.
    let right = running.after(|| {
        let fresh = Project::new("night-owl", "widget");
        built.write("glint.json", &fresh.read("glint.json"));
    });
    assert_eq!(right["problem"], Value::Null);
    running.stop();

    let cases = corpus();
    assert_eq!((host.len(), creator.len()), (cases.len(), cases.len()));
    let mut from_the_corpus = 0;
    for (((name, _, expected), host), creator) in cases.iter().zip(&host).zip(&creator) {
        assert_eq!(host, creator, "{name}");
        // Some are no valid manifest at all, which is said first.
        if host["code"].as_str().unwrap().starts_with("GLINT_SURFACE_") {
            assert_eq!(host, expected, "{name}");
            from_the_corpus += 1;
        }
    }
    println!(
        "{from_the_corpus} of {} cases reach the surface rules",
        cases.len()
    );
    assert!(from_the_corpus > cases.len() / 2);
}
