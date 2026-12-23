//! The accessibility part of `glint theme validate` (A11Y-003):
//! `cargo test -p glint-cli --test a11y_lint`.

mod support;

use serde_json::Value;
use support::project::Project;

const PANEL: &str = "surfaces/panel.html";
const STYLE: &str = "surfaces/theme.css";

fn add(project: &Project, file: &str, before: &str, text: &str) {
    let old = project.read(file);
    let at = old.rfind(before).unwrap();
    project.write(file, &format!("{}{text}\n{}", &old[..at], &old[at..]));
}

fn style(project: &Project, css: &str) {
    let old = project.read(STYLE);
    project.write(STYLE, &format!("{old}\n{css}\n"));
}

/// The findings of a theme with `html` in its panel and `css` in its styles.
fn findings(html: &str, css: &str) -> Vec<(String, String)> {
    let project = Project::new("clean", "declarative");
    add(&project, PANEL, "</body>", html);
    style(&project, css);
    let envelope = project.theme(&["validate"], None, 0);
    let found = |finding: &Value| {
        let text = |key: &str| finding[key].as_str().unwrap().to_owned();
        assert_eq!(finding["level"], "warning");
        (text("code"), text("message"))
    };
    envelope["data"]["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(found)
        .collect()
}

#[test]
fn what_keeps_people_out_is_flagged() {
    for (html, css, code) in [
        // Labels.
        (r#"<button><svg></svg></button>"#, "", "GLINT_A11Y_LABEL"),
        (r#"<img src="x.svg">"#, "", "GLINT_A11Y_LABEL"),
        (
            r#"<input type="search" placeholder="Search">"#,
            "",
            "GLINT_A11Y_LABEL",
        ),
        // Contrast: written out, and with the theme's own tokens.
        (
            "",
            ".a { color: #777; background: #888; }",
            "GLINT_A11Y_CONTRAST",
        ),
        (
            "",
            ".a { color: var(--glint-background-default); background-color: var(--glint-surface-default); }",
            "GLINT_A11Y_CONTRAST",
        ),
        // The keyboard.
        (r#"<div role="button">Go</div>"#, "", "GLINT_A11Y_KEYBOARD"),
        (
            r#"<button tabindex="3">Go</button>"#,
            "",
            "GLINT_A11Y_KEYBOARD",
        ),
    ] {
        // The picture has to be there for the label to be the only problem.
        let found = if html.contains("x.svg") {
            let project = Project::new("clean", "declarative");
            project.write(
                "surfaces/x.svg",
                "<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
            );
            add(&project, PANEL, "</body>", html);
            let data = project.theme(&["validate"], None, 0);
            vec![(
                data["data"]["warnings"][0]["code"]
                    .as_str()
                    .unwrap()
                    .to_owned(),
                String::new(),
            )]
        } else {
            findings(html, css)
        };
        let codes: Vec<&str> = found.iter().map(|(code, _)| code.as_str()).collect();
        assert_eq!(codes, [code], "{html} {css} {found:?}");
    }
}

#[test]
fn motion_and_focus_belong_to_the_whole_theme() {
    let project = Project::new("clean", "declarative");
    let clean = project.read(STYLE);
    let codes = |css: &str| -> Vec<String> {
        project.write(STYLE, css);
        project.theme(&["validate"], None, 0)["data"]["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|finding| finding["code"].as_str().unwrap().to_owned())
            .collect()
    };
    let moving = "\n@keyframes in { from { opacity: 0; } }\n.panel { animation: in 2s; }\n";
    assert_eq!(codes(&format!("{clean}{moving}")), ["GLINT_A11Y_MOTION"]);
    let asked = "@media (prefers-reduced-motion: reduce) { .panel { animation: none; } }\n";
    assert!(codes(&format!("{clean}{moving}{asked}")).is_empty());
    let tokens = "\n.panel { transition: opacity var(--glint-motion-duration-fast); }\n";
    assert!(codes(&format!("{clean}{tokens}")).is_empty());

    let hidden = "button { outline: none; }\n";
    assert_eq!(codes(hidden), ["GLINT_A11Y_FOCUS"]);
    let shown = "button:focus-visible { outline: 2px solid; }\n";
    assert!(codes(&format!("{hidden}{shown}")).is_empty());
}

#[test]
fn what_is_done_right_is_not_flagged() {
    let html = r#"<label for="q">Search</label><input id="q">
<label>Name <input></label>
<button aria-label="Close"><svg aria-hidden="true"></svg></button>
<button><img src="x.svg" alt="Close"></button>
<img src="x.svg" alt="">
<div role="button" tabindex="0">Go</div>"#;
    let project = Project::new("clean", "declarative");
    project.write(
        "surfaces/x.svg",
        "<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
    );
    add(&project, PANEL, "</body>", html);
    style(
        &project,
        ".a { color: #fff; background: #000; } .b { color: #777; }",
    );
    let report = project.theme(&["validate"], None, 0);
    assert_eq!(report["data"]["warnings"], serde_json::json!([]));
}

/// The bar of the official library: a warning is not good enough.
#[test]
fn strict_refuses_a_theme_with_a_warning() {
    let project = Project::new("clean", "declarative");
    project.theme(&["validate", "--strict"], None, 0);
    add(&project, PANEL, "</body>", "<button></button>");
    let error = &project.theme(&["validate", "--strict"], None, 4)["error"];
    assert_eq!(error["code"], "GLINT_A11Y_LABEL");
    assert_eq!(error["details"]["findings"][0]["file"], PANEL);
}

/// In a project the sources are read too: a built page has no elements left to
/// look at.
#[test]
fn the_sources_of_a_project_are_checked() {
    let project = Project::new("night-owl", "widget");
    // Stands in for a build, so that this needs no Node.js.
    let page = project
        .read("src/clock/index.html")
        .replace("./main.tsx", "main.js");
    project.write("dist/clock/index.html", &page);
    project.write("dist/clock/main.js", "document.title = 'Clock';\n");
    let warnings =
        |project: &Project| project.theme(&["validate"], None, 0)["data"]["warnings"].clone();
    assert_eq!(warnings(&project), serde_json::json!([]));
    project.write(
        "src/clock/extra.tsx",
        "export const Extra = () => (\n  <button type=\"button\" onClick={() => go()}><svg /></button>\n);\n",
    );
    let found = warnings(&project);
    assert_eq!(found[0]["code"], "GLINT_A11Y_LABEL", "{found}");
    assert_eq!(found[0]["file"], "src/clock/extra.tsx");
    assert_eq!(found[0]["line"], 2);
}
