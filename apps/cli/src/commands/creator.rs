//! `glint theme create`, `build`, `validate` and `pack` (CRT-001 to CRT-004):
//! from nothing to a package somebody else can import. None of them touches the
//! installed themes, asks a core or uses the network.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use glint_package::{Finding, FindingLevel, IntegrityStatus, lint_package, lint_sources};
use glint_schema::HostVersions;
use glint_sources::{LocalSource, PackageSource, StagedPackage, ThemeSource};
use serde_json::{Value, json};

use super::{default_staging_root, io_error, local_source, platform_name, source_error};
use crate::error::{CliError, ErrorKind, codes};
use crate::output::Success;
use crate::scaffold::{self, TEMPLATES};

/// The version of `@glint/sdk` that this Glint speaks.
const SDK_VERSION: &str = "0.0.0";
const MAX_NAME: usize = 40;

/// `glint theme create NAME [--template TEMPLATE]`.
pub fn create(name: &str, template: Option<&str>) -> Result<Success, CliError> {
    let valid = (1..=MAX_NAME).contains(&name.len())
        && name.split('-').all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        });
    if !valid {
        return Err(CliError::usage(format!(
            "`{name}` cannot be the name of a theme; use lower-case letters, digits and single \
             hyphens, at most {MAX_NAME}, such as `my-theme`"
        )));
    }
    let template = match template {
        None => &TEMPLATES[0],
        Some(wanted) => TEMPLATES
            .iter()
            .find(|template| template.name == wanted)
            .ok_or_else(|| {
                let names: Vec<&str> = TEMPLATES.iter().map(|template| template.name).collect();
                CliError::usage(format!(
                    "there is no template `{wanted}`; choose one of {}",
                    names.join(", ")
                ))
            })?,
    };
    let folder = Path::new(name);
    // Never into a folder that is there, not even an empty one: `create_dir`
    // fails when somebody else is faster.
    fs::create_dir(folder).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            CliError::new(
                ErrorKind::Failure,
                codes::EXISTS,
                format!("`{name}` exists already; nothing was changed"),
            )
        } else {
            io_error(&error, &format!("create `{name}`"))
        }
    })?;
    let files = scaffold::files(template, name);
    for (path, text) in &files {
        let path = folder.join(path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| io_error(&error, "create a folder"))?;
        }
        fs::write(&path, text)
            .map_err(|error| io_error(&error, &format!("write {}", path.display())))?;
    }
    let builds = is_project(folder);
    let mut next = vec![format!("cd {name}")];
    if builds {
        next.push("npm install".into());
        next.push("glint theme build".into());
    }
    next.push("glint theme validate".into());
    next.push("glint theme pack".into());
    let text = format!(
        "created {name}: {}\n  Next:\n    {}",
        template.summary,
        next.join("\n    ")
    );
    Ok(Success {
        data: json!({
            "name": name,
            "template": template.name,
            "path": folder.display().to_string(),
            "files": files.len(),
            "next": next,
        }),
        text,
    })
}

/// A theme that is built has its sources and a `package.json` beside its
/// `glint.json`.
pub(super) fn is_project(folder: &Path) -> bool {
    folder.join("package.json").is_file() && folder.join("src").is_dir()
}

/// `glint theme build [PATH]`: runs the build tool of the theme with Node.js.
pub fn build(input: &str) -> Result<Success, CliError> {
    let theme = Path::new(input);
    if !theme.join("glint.json").is_file() {
        return Err(CliError::new(
            ErrorKind::NotFound,
            codes::NO_THEME,
            format!("there is no glint.json in {}", theme.display()),
        ));
    }
    if !is_project(theme) {
        return Err(CliError::usage(format!(
            "{} has no package.json and src/, so its pages are finished and need no build",
            theme.display()
        )));
    }
    let theme = fs::canonicalize(theme).map_err(|error| io_error(&error, "open the theme"))?;
    let tool = build_tool(&theme).ok_or_else(|| not_installed("the theme has no build tool"))?;
    let output = Command::new("node")
        // Node.js on Windows does not take the `\\?\` form of a path.
        .args([plain(&tool), plain(&theme)])
        .output()
        .map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                CliError::new(
                    ErrorKind::Unsupported,
                    codes::NO_NODE,
                    "building a theme needs Node.js 24 or newer, and there is no `node` here. \
                     Using a finished theme does not",
                )
            } else {
                io_error(&error, "start Node.js")
            }
        })?;
    let printed = String::from_utf8_lossy(&output.stdout);
    let report: Value = printed
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str(line).ok())
        .unwrap_or(Value::Null);
    if !output.status.success() || report.is_null() {
        let error = &report["error"];
        let Some(message) = error["message"].as_str() else {
            let log = String::from_utf8_lossy(&output.stderr);
            return Err(if log.contains("ERR_MODULE_NOT_FOUND") {
                not_installed("the packages of the theme are not installed")
            } else {
                CliError::new(
                    ErrorKind::Failure,
                    codes::BUILD_FAILED,
                    format!("the build tool failed: {}", last_line(&log)),
                )
            });
        };
        return Err(
            CliError::new(ErrorKind::Failure, codes::BUILD_FAILED, message)
                .with_detail("buildCode", error["code"].clone())
                .with_detail("pointer", error["pointer"].clone()),
        );
    }
    let surfaces: Vec<&str> = strings(&report["surfaces"]);
    let warnings: Vec<&str> = report["warnings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|warning| warning["message"].as_str())
        .collect();
    let mut text = format!(
        "built {} into dist/ ({} files)",
        surfaces.join(", "),
        report["files"]
    );
    for warning in &warnings {
        text.push_str(&format!("\n  warning  {warning}"));
    }
    Ok(Success {
        data: json!({
            "path": plain(&theme),
            "surfaces": surfaces,
            "files": report["files"],
            "warnings": report["warnings"],
        }),
        text,
    })
}

fn strings(value: &Value) -> Vec<&str> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

fn last_line(log: &str) -> &str {
    log.lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("it printed nothing")
}

fn not_installed(what: &str) -> CliError {
    CliError::new(
        ErrorKind::NotFound,
        codes::BUILD_TOOL_MISSING,
        format!("{what}; run `npm install` in the theme's folder first"),
    )
}

/// The build tool installed for this theme, found as Node.js finds a package, or
/// the one that came with it.
fn build_tool(theme: &Path) -> Option<PathBuf> {
    theme
        .ancestors()
        .map(|folder| folder.join("node_modules/@glint/theme-build/build.mjs"))
        .chain([theme.join("vendor/glint-theme-build/build.mjs")])
        .find(|path| path.is_file())
}

fn plain(path: &Path) -> String {
    let text = path.display().to_string();
    text.strip_prefix(r"\\?\")
        .map_or(text.clone(), str::to_owned)
}

/// `glint theme pack [PATH] [-o OUTPUT]`: only a theme that passes the checks.
pub fn pack(input: &str, output: Option<&str>) -> Result<Success, CliError> {
    let source = local_source(input)?;
    if !matches!(source, ThemeSource::LocalDirectory { .. }) {
        return Err(CliError::usage(format!(
            "{input} is a package already; give the folder of a theme"
        )));
    }
    let (staged, findings) = check(&source)?;
    if let Some(error) = first_error(&findings) {
        return Err(error);
    }
    let manifest = &staged.candidate.manifest;
    let name = manifest.id.rsplit('.').next().unwrap_or(&manifest.id);
    let output = output.map_or_else(|| PathBuf::from(format!("{name}.glint")), PathBuf::from);
    if output.extension() != Some(OsString::from("glint").as_os_str()) {
        return Err(CliError::usage("a package has to be called NAME.glint"));
    }
    if output.exists() && !output.is_file() {
        return Err(CliError::usage(format!(
            "{} is not a file",
            output.display()
        )));
    }
    // What was checked is what somebody gets: the archive, not a second one.
    write_beside(&staged.candidate.source_copy, &output)
        .map_err(|error| io_error(&error, &format!("write {}", output.display())))?;
    let sha256 = staged.candidate.sha256_hex();
    let files = staged.candidate.files.len();
    let warnings = findings.len();
    let mut text = format!(
        "packed {} {} into {}\n  sha256   {}\n  files    {}",
        manifest.id,
        manifest.version,
        output.display(),
        sha256,
        files,
    );
    if warnings > 0 {
        text.push_str(&format!(
            "\n  {warnings} warning(s); `glint theme validate` shows them"
        ));
    }
    Ok(Success {
        data: json!({
            "path": output.display().to_string(),
            "package": { "id": manifest.id, "version": manifest.version.to_string() },
            "sha256": sha256,
            "files": files,
            "warnings": warnings,
        }),
        text,
    })
}

/// Copies `from` to `to`, which is either the old file or the whole new one.
fn write_beside(from: &Path, to: &Path) -> io::Result<()> {
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    let part = to.with_file_name(format!(".{name}.part"));
    let written = fs::File::open(from)
        .and_then(|mut from| io::copy(&mut from, &mut fs::File::create(&part)?))
        .and_then(|_| fs::rename(&part, to));
    if written.is_err() {
        // The first error is the one to tell.
        let _ = fs::remove_file(&part);
    }
    written
}

/// Stages a theme as an import does, and lints what came out and, for a project,
/// what it was built from.
fn check(source: &ThemeSource) -> Result<(StagedPackage, Vec<Finding>), CliError> {
    let staging_root = default_staging_root();
    fs::create_dir_all(&staging_root).map_err(|error| {
        io_error(&error, "create the staging directory")
            .with_detail("path", staging_root.display().to_string())
    })?;
    if let ThemeSource::LocalDirectory { path } = source
        && is_project(path)
        && !path.join("dist").is_dir()
    {
        return Err(CliError::new(
            ErrorKind::InvalidPackage,
            codes::NOT_BUILT,
            "this theme is not built yet; run `glint theme build`",
        ));
    }
    let staged = LocalSource::new()
        .stage(source, &staging_root)
        .map_err(|error| source_error(&error))?;
    let host = HostVersions::new(
        env!("CARGO_PKG_VERSION").parse().expect("Cargo's version"),
        SDK_VERSION.parse().expect("the version of the SDK"),
    );
    let mut findings = lint_package(&staged.candidate, &host);
    if let ThemeSource::LocalDirectory { path } = source
        && is_project(path)
    {
        findings.extend(lint_sources(&path.join("src")));
    }
    Ok((staged, findings))
}

/// The checked package of a theme without errors, for `glint theme preview`.
pub(super) fn checked(source: &ThemeSource) -> Result<StagedPackage, CliError> {
    let (staged, findings) = check(source)?;
    match first_error(&findings) {
        Some(error) => Err(error),
        None => Ok(staged),
    }
}

fn line(finding: &Finding) -> String {
    let place = if finding.line == 0 {
        finding.file.clone()
    } else {
        format!("{}:{}", finding.file, finding.line)
    };
    format!(
        "{:7}  {}  {place}: {}",
        finding.level.as_str(),
        finding.code,
        finding.message
    )
}

fn findings_json(findings: &[Finding]) -> Value {
    findings
        .iter()
        .map(|finding| {
            json!({
                "level": finding.level.as_str(),
                "code": finding.code,
                "file": finding.file,
                "line": finding.line,
                "message": finding.message,
            })
        })
        .collect()
}

/// The failure for a theme that does not work: all findings, led by the first.
fn first_error(findings: &[Finding]) -> Option<CliError> {
    let first = findings
        .iter()
        .find(|finding| finding.level == FindingLevel::Error)?;
    Some(refused(first.code, findings))
}

fn refused(code: &str, findings: &[Finding]) -> CliError {
    let lines: Vec<String> = findings.iter().map(line).collect();
    CliError::new(
        ErrorKind::InvalidPackage,
        code,
        format!("the theme has problems:\n  {}", lines.join("\n  ")),
    )
    .with_detail("findings", findings_json(findings))
}

/// `glint theme validate [PATH] [--strict]`: the checks of an import, the lint,
/// and with `--strict` the bar of the official library, where a warning counts.
pub fn validate(input: &str, strict: bool) -> Result<Success, CliError> {
    let source = local_source(input)?;
    let (staged, findings) = check(&source)?;
    if let Some(error) = first_error(&findings) {
        return Err(error);
    }
    if strict && let Some(first) = findings.first() {
        return Err(refused(first.code, &findings));
    }

    let manifest = &staged.candidate.manifest;
    let origin = &staged.origin;
    let platforms: Vec<&str> = manifest
        .compatibility
        .platforms
        .iter()
        .map(|p| platform_name(*p))
        .collect();
    let surfaces: Vec<&str> = manifest.surfaces.keys().map(String::as_str).collect();
    let data = json!({
        "valid": true,
        "source": {
            "kind": origin.kind.as_str(),
            "path": origin.locator,
        },
        "package": {
            "id": manifest.id,
            "name": manifest.name,
            "version": manifest.version.to_string(),
            "license": manifest.license,
            "glint": manifest.compatibility.glint.to_string(),
            "platforms": platforms,
            "surfaces": surfaces,
            "requiredCapabilities": manifest.required_capabilities,
            "optionalCapabilities": manifest.optional_capabilities,
        },
        "archive": {
            "sha256": origin.archive_sha256_hex(),
            "size": staged.candidate.archive_size,
            "files": staged.candidate.files.len(),
            "totalUncompressed": staged.candidate.total_uncompressed,
        },
        // Nothing can verify a publisher yet (SEC-005); the package's own
        // file list does not.
        "integrity": staged.candidate.integrity.as_str(),
        "signing": "unsigned",
        "warnings": findings_json(&findings),
        "checked": ["archive-structure", "file-integrity", "manifest-schema", "capability-ids", "surface-definitions", "referenced-files", "design-tokens", "surface-entrypoints", "executable-content", "remote-references", "active-content", "host-version-compatibility", "surface-build-output", "forbidden-apis", "accessibility"],
        "notChecked": ["publisher", "pages-as-shown"],
    });
    let mut text = format!(
        "valid: {} {} ({})\n  source   {} {}\n  sha256   {}\n  files    {} ({} bytes uncompressed)\n  \
         signing  unsigned: nothing says who published it{}",
        manifest.id,
        manifest.version,
        manifest.name,
        origin.kind.as_str(),
        origin.locator,
        origin.archive_sha256_hex(),
        staged.candidate.files.len(),
        staged.candidate.total_uncompressed,
        match staged.candidate.integrity {
            IntegrityStatus::Verified => {
                "\n  list     every file matches the package's own package-integrity.json"
            }
            _ => "",
        },
    );
    for finding in &findings {
        text.push_str(&format!("\n  {}", line(finding)));
    }
    text.push_str(
        "\nThe files were read, not run: try the surfaces with a keyboard and a screen reader too.",
    );
    Ok(Success { data, text })
}
