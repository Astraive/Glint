//! `glint theme preview` and `glint theme dev` (CRT-005, CRT-006): a theme on a
//! simulated desktop in the browser. Nothing is installed, no core is asked, and
//! nothing on this computer is changed.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, SystemTime};

use glint_preview::{CapabilityFixture, Monitor, PlatformProfile, Preview, PreviewError, Theme};
use glint_sources::ThemeSource;
use serde_json::{Value, json};

use super::{creator, local_source};
use crate::cli::Invocation;
use crate::error::{CliError, ErrorKind};
use crate::output::{Success, render};

/// How often `dev` looks at the files of the theme.
const WATCH: Duration = Duration::from_millis(200);
/// Files are read once they stayed the same for this long.
const SETTLED: Duration = Duration::from_millis(100);

fn preview_error(error: &PreviewError) -> CliError {
    let kind = match error {
        PreviewError::Fixture(_) => ErrorKind::Usage,
        _ => ErrorKind::Failure,
    };
    CliError::new(kind, error.code(), error.to_string())
}

fn fixture(invocation: &Invocation) -> Result<CapabilityFixture, PreviewError> {
    let mut fixture = CapabilityFixture::default();
    if let Some(platform) = invocation.option("platform") {
        fixture.platform = PlatformProfile::find(platform)?;
    }
    if let Some(monitors) = invocation.option("monitors") {
        fixture.monitors = Monitor::parse_list(monitors)?;
    }
    Ok(fixture)
}

/// The theme as an import would read it, if its checks find no error.
fn load(input: &str) -> Result<Theme, CliError> {
    let staged = creator::checked(&local_source(input)?)?;
    Theme::staged(staged).map_err(|error| preview_error(&error))
}

/// `glint theme preview [PATH]`.
pub fn preview(invocation: &Invocation, json: bool) -> Result<Success, CliError> {
    let input = invocation.args.first().map_or(".", String::as_str);
    let fixture = fixture(invocation).map_err(|error| preview_error(&error))?;
    let mut themes = vec![load(input)?];
    if let Some(other) = invocation.option("compare") {
        themes.push(load(other)?);
    }
    let preview = Preview::start(themes, fixture).map_err(|error| preview_error(&error))?;
    let ended = announce(&preview, invocation, json);
    while !ended.load(Ordering::SeqCst) {
        thread::sleep(WATCH);
    }
    finish(preview)
}

/// `glint theme dev [PATH]`: the same, and what changes in the folder is built,
/// checked and shown again.
pub fn dev(invocation: &Invocation, json: bool) -> Result<Success, CliError> {
    let input = invocation.args.first().map_or(".", String::as_str);
    let fixture = fixture(invocation).map_err(|error| preview_error(&error))?;
    let ThemeSource::LocalDirectory { path: folder } = local_source(input)? else {
        return Err(CliError::usage(format!(
            "{input} is no folder; `glint theme preview` shows a finished package"
        )));
    };
    let load = || {
        if creator::is_project(&folder) {
            creator::build(input)?;
        }
        load(input)
    };
    // Always taken before a build, so that a change during it is not missed.
    let mut seen = files(&folder);
    let theme = load()?;
    saw_built_manifest(&mut seen, &folder, &theme);
    let preview = Preview::start(vec![theme], fixture).map_err(|error| preview_error(&error))?;
    let ended = announce(&preview, invocation, json);
    while !ended.load(Ordering::SeqCst) {
        thread::sleep(WATCH);
        let mut now = files(&folder);
        if now == seen {
            continue;
        }
        // An editor may write several files, or one in parts.
        loop {
            thread::sleep(SETTLED);
            let later = files(&folder);
            if later == now {
                break;
            }
            now = later;
        }
        seen = now;
        match load() {
            Ok(theme) => {
                saw_built_manifest(&mut seen, &folder, &theme);
                let changed = preview.replace(theme);
                let what = if changed.is_empty() {
                    "nothing that is shown changed".to_owned()
                } else {
                    format!("loaded {} again", changed.join(", "))
                };
                eprintln!("{what}");
                for warning in strings(&preview.state()["desktops"][0]["warnings"]) {
                    eprintln!("  warning  {warning}");
                }
            }
            Err(error) => {
                let pointer = error.details.get("pointer").and_then(Value::as_str);
                let code = error
                    .details
                    .get("buildCode")
                    .and_then(Value::as_str)
                    .unwrap_or(&error.code);
                preview.show_problem(code, pointer, &error.message);
                eprintln!("not shown: {} ({code})", error.message);
            }
        }
    }
    finish(preview)
}

/// What a build writes is not watched, except `glint.json`, where it puts the
/// entries. Its new state is no change when it is the one that `theme` was read
/// from; anything else in it is an edit that came in meanwhile.
fn saw_built_manifest(seen: &mut BTreeMap<PathBuf, Stamp>, folder: &Path, theme: &Theme) {
    let manifest = folder.join("glint.json");
    let now = stamp(&manifest);
    let same = fs::read_to_string(&manifest).is_ok_and(|text| text == theme.manifest_text());
    if let Some(stamp) = now.filter(|_| same) {
        seen.insert(manifest, stamp);
    }
}

/// Says where the preview is and what is made up, at once. The answer turns true
/// when the person presses Enter or closes the input.
fn announce(preview: &Preview, invocation: &Invocation, json: bool) -> Arc<AtomicBool> {
    let state = preview.state();
    let desktops = state["desktops"].as_array().cloned().unwrap_or_default();
    let first = desktops.first().cloned().unwrap_or_default();
    let titles: Vec<&str> = desktops
        .iter()
        .filter_map(|desktop| desktop["title"].as_str())
        .collect();
    let mut surfaces: Vec<&str> = first["frames"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|frame| frame["surface"].as_str())
        .collect();
    surfaces.dedup();
    let platform = state["platform"].as_str().unwrap_or_default();
    let mut text = format!(
        "showing {} as {platform}\n  open      {}\n  surfaces  {}",
        titles.join(" and "),
        preview.url(),
        surfaces.join(", "),
    );
    for disabled in first["disabled"].as_array().into_iter().flatten() {
        text.push_str(&format!(
            "\n  disabled  {} {}",
            disabled["surface"].as_str().unwrap_or_default(),
            disabled["reason"].as_str().unwrap_or_default()
        ));
    }
    for warning in strings(&first["warnings"]) {
        text.push_str(&format!("\n  warning   {warning}"));
    }
    text.push_str(&format!(
        "\n{}\nPress Enter to stop.",
        glint_preview::DISCLAIMER
    ));
    let success = Success {
        data: json!({
            "url": preview.url(),
            "platform": platform,
            "themes": titles,
            "surfaces": surfaces,
            "disabled": first["disabled"],
            "warnings": first["warnings"],
            "simulated": true,
            "disclaimer": glint_preview::DISCLAIMER,
        }),
        text,
    };
    let command = invocation.command.name();
    let rendered = render(json, Some(&command), Ok(success));
    let mut stdout = io::stdout();
    let _ = stdout.write_all(rendered.stdout.as_bytes());
    let _ = stdout.flush();

    let ended = Arc::new(AtomicBool::new(false));
    let end = ended.clone();
    thread::spawn(move || {
        let _ = io::stdin().lock().read_line(&mut String::new());
        end.store(true, Ordering::SeqCst);
    });
    ended
}

/// The result was printed at the start, so the process ends here.
fn finish(preview: Preview) -> ! {
    // Closes the address and removes the temporary files.
    drop(preview);
    std::process::exit(i32::from(crate::error::EXIT_OK));
}

fn strings(value: &Value) -> Vec<&str> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

type Stamp = (u64, Option<SystemTime>);

fn stamp(path: &Path) -> Option<Stamp> {
    let metadata = fs::metadata(path).ok()?;
    Some((metadata.len(), metadata.modified().ok()))
}

/// Every file whose change can change the theme, with its size and time.
fn files(folder: &Path) -> BTreeMap<PathBuf, Stamp> {
    fn walk(folder: &Path, top: bool, built: bool, found: &mut BTreeMap<PathBuf, Stamp>) {
        // A folder that vanishes while it is read shows up in the next look.
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let ignored = name.starts_with('.')
                || name == "node_modules"
                || (top && built && name == "dist")
                || name.ends_with(".glint");
            if ignored {
                continue;
            }
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                walk(&path, false, built, found);
            } else if let Some(stamp) = stamp(&path) {
                found.insert(path, stamp);
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(folder, true, creator::is_project(folder), &mut found);
    found
}
