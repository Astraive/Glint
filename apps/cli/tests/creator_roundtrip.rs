//! From an idea to somebody else's computer (CRT-004): create, build, validate
//! and pack a theme, then import and show it where there is no Node.js.
//! `cargo test -p glint-cli --test creator_roundtrip`.
//!
//! The ignored tests need Node.js and `pnpm install` for the creator, and a
//! Chrome or Edge that shows the pages; CI runs them with `-- --ignored` on Linux
//! and Windows.

mod support;

use std::path::Path;

use glint_installer::InstalledPackage;
use serde_json::json;
use support::handover;
use support::home::Home;
use support::pages::check_pages;
use support::project::Project;

/// Packs `project`, gives the one file to a consumer and imports it there.
fn hand_over(project: &Project, home: &Home) -> InstalledPackage {
    let file = project.path().join("theme-to-give.glint");
    let packed = project.theme(&["pack", "-o", file.to_str().unwrap()], None, 0);
    handover::hand_over(&file, &packed, home)
}

#[test]
#[ignore = "needs Node.js, pnpm install and a browser"]
fn a_react_theme_reaches_somebody_without_node() {
    let creator = Project::with_packages("night-owl", "react-basic");
    creator.theme(&["build"], None, 0);
    creator.theme(&["validate", "--strict"], None, 0);
    let home = Home::new();
    let installed = hand_over(&creator, &home);
    // What the pages show comes from React, which runs only if every script was
    // in the package and the policy allows it. No Glint answers in this browser,
    // and the theme says so instead of showing something made up.
    check_pages(
        &installed,
        &[
            (
                "dist/panel/index.html",
                &[
                    "aria-label=\"Panel\"",
                    "No workspaces here",
                    ">Search</button>",
                ],
            ),
            (
                "dist/launcher/index.html",
                &["aria-label=\"Search\"", "Hide or show the panel"],
            ),
        ],
    );
}

#[test]
#[ignore = "needs a browser"]
fn a_declarative_theme_reaches_somebody_without_node() {
    let creator = Project::new("plain", "declarative");
    let home = Home::new();
    let installed = hand_over(&creator, &home);
    check_pages(
        &installed,
        &[("surfaces/panel.html", &["Plain", "Made with Glint"])],
    );
}

#[test]
fn a_package_is_the_same_each_time_and_only_a_good_theme_gets_one() {
    let project = Project::new("plain", "declarative");
    let first = project.theme(&["pack"], None, 0)["data"].clone();
    assert_eq!(first["path"], "plain.glint");
    assert_eq!(
        first["package"],
        json!({ "id": "local.plain", "version": "0.1.0" })
    );
    // The package of last time does not go into the next one.
    let second = project.theme(&["pack"], None, 0)["data"].clone();
    assert_eq!(second["sha256"], first["sha256"]);
    let checked = project.theme(&["validate", "plain.glint"], None, 0);
    assert_eq!(checked["data"]["archive"]["sha256"], first["sha256"]);

    project.theme(&["pack", "-o", "theme.zip"], None, 2);

    let page = project.read("surfaces/panel.html");
    project.write(
        "surfaces/panel.html",
        &page.replace("</body>", "<script>1</script></body>"),
    );
    let refused = &project.theme(&["pack", "-o", "bad.glint"], None, 4)["error"];
    assert_eq!(refused["code"], "GLINT_LINT_INLINE_SCRIPT");
    assert!(!Path::new(&project.path().join("bad.glint")).exists());
}
