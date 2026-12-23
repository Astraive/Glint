//! What `glint theme validate` says beyond "this can be installed"
//! (CRT-003, A11Y-003): code that will not run, pages that were not built, and
//! accessibility problems that can be seen without running the theme.
//!
//! An installed theme is held by the renderer's Content Security Policy and the
//! bridge, not by this. The lint is for the author, so it says what to do. It
//! reads text and never runs anything, so it cannot see everything: a page that a
//! script builds has to be tried with a keyboard and a screen reader too.

mod markup;
mod script;
mod style;

use std::fs;
use std::path::Path;

use glint_schema::{ColorScheme, HostVersions, ThemeManifest, TokenFile, check_compatibility};

use crate::PackageCandidate;

/// How bad a [`Finding`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FindingLevel {
    /// The theme will not work as written.
    Error,
    /// It works, but not well for everybody, or not with this Glint. The
    /// official library accepts no theme with one.
    Warning,
}

impl FindingLevel {
    /// The name used in output.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

/// One thing to change.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub struct Finding {
    /// How bad it is.
    pub level: FindingLevel,
    /// Stable code: `GLINT_LINT_*`, `GLINT_A11Y_*` or `GLINT_COMPAT_*`.
    pub code: &'static str,
    /// The file, relative to the theme.
    pub file: String,
    /// The line, counted from 1; 0 for the whole file.
    pub line: usize,
    /// What is wrong and what to do.
    pub message: String,
}

/// Where the findings go; knows the file that is read.
struct Report<'a> {
    file: &'a str,
    text: &'a str,
    findings: &'a mut Vec<Finding>,
}

impl Report<'_> {
    fn add(
        &mut self,
        level: FindingLevel,
        code: &'static str,
        at: usize,
        message: impl Into<String>,
    ) {
        let line = self.text.as_bytes()[..at.min(self.text.len())]
            .iter()
            .filter(|byte| **byte == b'\n')
            .count()
            + 1;
        self.findings.push(Finding {
            level,
            code,
            file: self.file.to_owned(),
            line,
            message: message.into(),
        });
    }

    fn error(&mut self, code: &'static str, at: usize, message: impl Into<String>) {
        self.add(FindingLevel::Error, code, at, message);
    }

    fn warn(&mut self, code: &'static str, at: usize, message: impl Into<String>) {
        self.add(FindingLevel::Warning, code, at, message);
    }
}

fn extension(name: &str) -> &str {
    name.rsplit_once('.').map_or("", |(_, extension)| extension)
}

/// Checks a package that passed the reader, for `host`. Offline.
pub fn lint_package(package: &PackageCandidate, host: &HostVersions) -> Vec<Finding> {
    let mut findings = Vec::new();
    let manifest = &package.manifest;
    if let Err(report) = check_compatibility(manifest, host) {
        for reason in report.reasons() {
            findings.push(Finding {
                // Another Glint may fit; the package itself is not broken.
                level: FindingLevel::Warning,
                code: reason.code().as_str(),
                file: "glint.json".into(),
                line: 0,
                message: reason.message(),
            });
        }
    }
    let names: Vec<&str> = package
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    let read = |name: &str| fs::read_to_string(package.extracted_root.join(name)).ok();
    let tokens = manifest
        .tokens
        .as_deref()
        .and_then(read)
        .and_then(|text| glint_schema::parse_tokens(&text).ok());
    lint_entrypoints(manifest, &names, &read, &mut findings);
    lint_files(&names, &read, Some(&names), tokens.as_ref(), &mut findings);
    findings.sort();
    findings.dedup();
    findings
}

/// Checks the sources of a theme project, where labels and keys can still be
/// seen. `folder` is its `src` directory.
pub fn lint_sources(folder: &Path) -> Vec<Finding> {
    let mut names = Vec::new();
    collect(folder, "src", &mut names);
    names.sort();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let root = folder.parent().unwrap_or(folder);
    let mut findings = Vec::new();
    lint_files(
        &names,
        &|name| fs::read_to_string(root.join(name)).ok(),
        None,
        None,
        &mut findings,
    );
    // Whether something loads is a question for the built package.
    findings.retain(|finding| finding.code.starts_with("GLINT_A11Y_"));
    findings.sort();
    findings.dedup();
    findings
}

fn collect(folder: &Path, relative: &str, names: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = format!("{relative}/{}", entry.file_name().to_string_lossy());
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => collect(&entry.path(), &name, names),
            Ok(kind) if kind.is_file() => names.push(name),
            _ => {}
        }
    }
}

/// CRT-002: the list that `glint theme build` writes has to fit the manifest and
/// the files.
fn lint_entrypoints(
    manifest: &ThemeManifest,
    names: &[&str],
    read: &dyn Fn(&str) -> Option<String>,
    findings: &mut Vec<Finding>,
) {
    const LIST: &str = "dist/entrypoints.json";
    let Some(text) = names.contains(&LIST).then(|| read(LIST)).flatten() else {
        return;
    };
    let list: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let mut stale = |message: String| {
        findings.push(Finding {
            level: FindingLevel::Error,
            code: "GLINT_LINT_STALE_BUILD",
            file: LIST.into(),
            line: 0,
            message: format!("{message}; run `glint theme build` again"),
        });
    };
    for (id, surface) in &manifest.surfaces {
        if !surface.entry.starts_with("dist/") {
            continue;
        }
        let built = &list["entrypoints"][id];
        if built["html"].as_str() != Some(&surface.entry) {
            stale(format!(
                "the page of surface {id} is not the one that was built"
            ));
            continue;
        }
        for file in built["files"].as_array().into_iter().flatten() {
            let file = file.as_str().unwrap_or_default();
            if !names.contains(&file) {
                stale(format!("surface {id} needs {file}, which is not there"));
            }
        }
    }
}

fn lint_files(
    names: &[&str],
    read: &dyn Fn(&str) -> Option<String>,
    package: Option<&[&str]>,
    tokens: Option<&TokenFile>,
    findings: &mut Vec<Finding>,
) {
    // A page may get its colors and its reduced motion from any of its files.
    let mut motion = style::Motion::default();
    for name in names {
        let kind = extension(name).to_ascii_lowercase();
        if !matches!(
            kind.as_str(),
            "html" | "htm" | "js" | "mjs" | "cjs" | "jsx" | "tsx" | "css"
        ) {
            continue;
        }
        let Some(text) = read(name) else { continue };
        let mut report = Report {
            file: name,
            text: &text,
            findings,
        };
        match kind.as_str() {
            "html" | "htm" => markup::page(&mut report, package),
            "css" => style::lint(&mut report, tokens, &mut motion),
            "jsx" | "tsx" => {
                markup::elements(&mut report, markup::Dialect::Jsx);
                script::motion(&report, &mut motion);
            }
            _ => {
                script::lint(&mut report, package);
                script::motion(&report, &mut motion);
            }
        }
    }
    if let Some(finding) = motion.finding() {
        findings.push(finding);
    }
}

/// The path of `reference` seen from the file `from`, or `None` when it is not a
/// path inside the package.
fn resolve(from: &str, reference: &str) -> Option<String> {
    let path = reference.split(['?', '#']).next()?;
    if path.is_empty() || path.contains(':') || path.starts_with("//") {
        return None;
    }
    let mut parts: Vec<&str> = match path.strip_prefix('/') {
        Some(_) => Vec::new(),
        None => from.split('/').collect(),
    };
    if !path.starts_with('/') {
        parts.pop();
    }
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// A color of the theme's default scheme.
fn token_color(tokens: &TokenFile, variable: &str) -> Option<String> {
    let scheme: ColorScheme = tokens.default_scheme();
    glint_schema::TOKEN_REGISTRY
        .iter()
        .find(|spec| glint_schema::css_variable_name(spec.name) == variable)
        .and_then(|spec| tokens.value(scheme, spec.name))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_are_resolved_like_a_browser_does() {
        let from = "dist/panel/index.html";
        for (reference, path) in [
            ("main.js", Some("dist/panel/main.js")),
            ("../a/b.js?x#y", Some("dist/a/b.js")),
            ("/assets/x.svg", Some("assets/x.svg")),
            ("./", Some("dist/panel")),
            ("../../../x", None),
            ("https://example.com/x", None),
            ("data:image/png;base64,AA", None),
            ("#top", None),
        ] {
            assert_eq!(resolve(from, reference).as_deref(), path, "{reference}");
        }
    }
}
