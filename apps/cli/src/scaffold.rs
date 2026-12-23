//! The files of `glint theme create` (CRT-001). `build.rs` puts them into the
//! binary, so a new theme needs neither the repository nor an account.

/// `(group, path, content)`, sorted.
const FILES: &[(&str, &str, &str)] = include!(concat!(env!("OUT_DIR"), "/scaffold.rs"));

/// One kind of theme to start from.
#[derive(Debug, Clone, Copy)]
pub struct Template {
    /// The value of `--template`.
    pub name: &'static str,
    /// One line about it.
    pub summary: &'static str,
    /// The groups of files it is made of.
    groups: &'static [&'static str],
}

/// The first one is the default.
pub const TEMPLATES: &[Template] = &[
    Template {
        name: "react-basic",
        summary: "a panel with a clock and workspaces, and a launcher",
        groups: &["react", "react-basic", "vendor"],
    },
    Template {
        name: "react-full-shell",
        summary: "everything the default theme has: panel, launcher, control center and clock",
        groups: &["react", "react-full-shell", "vendor"],
    },
    Template {
        name: "widget",
        summary: "one clock that floats on the desktop",
        groups: &["react", "widget", "vendor"],
    },
    Template {
        name: "declarative",
        summary: "a panel and a launcher in HTML and CSS, without scripts or a build",
        groups: &["declarative"],
    },
];

/// The files of a new theme called `name`: paths and texts.
pub fn files(template: &Template, name: &str) -> Vec<(&'static str, String)> {
    let title = title(name);
    FILES
        .iter()
        .filter(|(group, _, _)| template.groups.contains(group))
        .map(|(_, path, text)| {
            let text = text.replace("__NAME__", name).replace("__TITLE__", &title);
            (*path, text)
        })
        .collect()
}

/// `my-theme` as people write it: `My Theme`.
fn title(name: &str) -> String {
    let words: Vec<String> = name
        .split('-')
        .map(|word| {
            let mut letters = word.chars();
            letters.next().map_or_else(String::new, |first| {
                first.to_ascii_uppercase().to_string() + letters.as_str()
            })
        })
        .collect();
    words.join(" ")
}
