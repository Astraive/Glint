//! `glint theme update --check` (CLI-005): whether the sources of installed
//! themes have something newer, and what it would be allowed to do. Nothing is
//! installed or activated; the update itself is INS-008.
//!
//! A source is looked for only where the theme came from (ADR 0006), and only
//! asked about that theme: no request says what else is installed.

use std::collections::BTreeMap;

use glint_installer::{DEFAULT_ALIAS, DEFAULT_THEME_ID};
use glint_ipc::{
    GlintRequest, PackageInfo, PermissionInfo, ResponseBody, ReviewTarget, ThemeReviewReply,
};
use glint_registry::{RegistryError, RegistryErrorCode, find};
use glint_schema::PackageOrigin;
use glint_sources::{ThemeSource, parse_theme_source};
use semver::Version;
use serde_json::{Value, json};

use super::profile::ask;
use super::registry::{Fetched, Registries, registry_error};
use super::{planned, source_error, source_url_error, theme};
use crate::error::CliError;
use crate::ipc;
use crate::output::Success;

/// What the source of an installed theme has.
enum Found {
    /// It is a file that was imported: there is nowhere to look.
    NoSource,
    /// The installed version is the newest.
    Current,
    /// The same version has another content now. Glint never replaces an
    /// installed version (ADR 0006).
    Changed,
    /// A newer version, looked at but not installed, and where to install it
    /// from.
    Newer(Box<ThemeReviewReply>, String),
}

/// `glint theme update --check [THEME]`.
pub fn update(theme: Option<&str>, check: bool) -> Result<Success, CliError> {
    if !check {
        return Err(planned("theme update` without `--check", Some("INS-008")));
    }
    let registries = Registries::open()?;
    let (list, route) = theme::installed()?;
    let wanted = theme
        .map(|query| installed_id(query, &list.packages))
        .transpose()?;
    // The newest installed version of each theme.
    let mut newest: BTreeMap<&str, (Version, &PackageInfo)> = BTreeMap::new();
    for package in &list.packages {
        if wanted.as_ref().is_some_and(|wanted| *wanted != package.id) {
            continue;
        }
        let Ok(version) = Version::parse(&package.version) else {
            continue;
        };
        let known = newest.get(package.id.as_str());
        if known.is_none_or(|(known, _)| *known < version) {
            newest.insert(&package.id, (version, package));
        }
    }

    let mut themes = Vec::new();
    let mut text = String::new();
    let mut failed: Option<CliError> = None;
    for (version, package) in newest.values() {
        let label = format!("{} {}", package.id, package.version);
        match look(&registries, package, version) {
            Ok(found) => {
                let (entry, line) = describe(package, &found)?;
                text.push_str(&format!("{label}: {line}\n"));
                themes.push(entry);
            }
            Err(error) => {
                text.push_str(&format!("{label}: {}\n", error.message));
                themes.push(json!({
                    "id": package.id,
                    "installed": package.version,
                    "state": "failed",
                    "problem": { "code": error.code, "message": error.message },
                }));
                failed.get_or_insert_with(|| {
                    let mut error = error;
                    error.message = format!("{}: {}", package.id, error.message);
                    error
                });
            }
        }
    }
    if let Some(error) = failed {
        return Err(error.with_detail("themes", Value::from(themes)));
    }
    if themes.is_empty() {
        text.push_str("No themes installed.");
    }
    Ok(Success {
        data: json!({ "themes": themes, "route": route }),
        text,
    })
}

/// The ID of the installed theme that `query` names, or the typed "not
/// installed" of every other command.
fn installed_id(query: &str, packages: &[PackageInfo]) -> Result<String, CliError> {
    let query = if query == DEFAULT_ALIAS {
        DEFAULT_THEME_ID
    } else {
        query
    };
    if packages.iter().any(|package| package.id == query) {
        return Ok(query.to_owned());
    }
    // `ID@VERSION` or a digest.
    Ok(review(ReviewTarget::Theme(query.to_owned()))?.id)
}

/// Ask the source of `package`, whose version is `installed`.
fn look(
    registries: &Registries,
    package: &PackageInfo,
    installed: &Version,
) -> Result<Found, CliError> {
    let (fetched, source) = if let Some(url) = package.origin.strip_prefix("registry:") {
        let (name, registry) = registries
            .config
            .entries
            .iter()
            .find(|(_, registry)| {
                PackageOrigin::registry(&registry.url)
                    .is_ok_and(|origin| origin.as_str() == package.origin)
            })
            .ok_or_else(|| {
                registry_error(&RegistryError::new(
                    RegistryErrorCode::UnknownRegistry,
                    format!("no configured registry is at {url}, where it came from"),
                ))
            })?;
        let listing = registries
            .client
            .refresh(name, registry)
            .map_err(|error| registry_error(&error))?;
        let entry =
            find(&listing.index, &package.id, None).map_err(|error| registry_error(&error))?;
        if entry.version <= *installed {
            let same = entry.integrity.as_str().trim_start_matches("sha256:") == package.digest;
            return Ok(if entry.version == *installed && !same {
                Found::Changed
            } else {
                Found::Current
            });
        }
        (
            registries.fetch_entry(name, registry, entry)?,
            format!("{name}/{}", package.id),
        )
    } else if package.origin == PackageOrigin::local().as_str() {
        return Ok(Found::NoSource);
    } else {
        let source = parse_theme_source(&package.source_locator)
            .map_err(|error| source_url_error(&error))?;
        if let ThemeSource::Git { url, reference, .. } = &source {
            let commit = registries
                .git()
                .resolve(url, reference.as_deref())
                .map_err(|error| source_error(&error))?;
            if package.commit.as_ref() == Some(&commit) {
                return Ok(Found::Current);
            }
        }
        (registries.fetch(&source)?, package.source_locator.clone())
    };
    compare(&fetched, package, installed, source)
}

fn compare(
    fetched: &Fetched,
    package: &PackageInfo,
    installed: &Version,
    source: String,
) -> Result<Found, CliError> {
    if fetched.archive.sha256() == package.digest {
        return Ok(Found::Current);
    }
    let path = theme::absolute(fetched.archive.path())?;
    let there = review(ReviewTarget::Path(path.to_string_lossy().into_owned()))?;
    Ok(match Version::parse(&there.version) {
        Ok(version) if there.id == package.id && version > *installed => {
            Found::Newer(Box::new(there), source)
        }
        Ok(version) if there.id == package.id && version < *installed => Found::Current,
        _ => Found::Changed,
    })
}

fn review(target: ReviewTarget) -> Result<ThemeReviewReply, CliError> {
    match ask(GlintRequest::ThemeReview(target))?.0 {
        ResponseBody::ThemeReviewed(review) => Ok(*review),
        other => Err(ipc::unexpected(&other)),
    }
}

/// The JSON and the text for one theme.
fn describe(package: &PackageInfo, found: &Found) -> Result<(Value, String), CliError> {
    let (state, line) = match found {
        Found::NoSource => (
            "no-source",
            "imported from a file, so there is no place to look for updates".to_owned(),
        ),
        Found::Current => ("current", "up to date".to_owned()),
        Found::Changed => (
            "changed",
            "its source has another content under the same version, or another theme; Glint \
             keeps what is installed"
                .to_owned(),
        ),
        Found::Newer(there, source) => {
            let here = review(ReviewTarget::Theme(package.digest.clone()))?;
            let (added, removed) = permission_delta(&here.permissions, &there.permissions);
            let mut line = format!("{} is available", there.version);
            for permission in &added {
                line.push_str(&format!(
                    "\n  new permission: {} ({}, {}): {}",
                    permission.id,
                    permission.role.as_str(),
                    permission.access,
                    permission.reason
                ));
            }
            for id in &removed {
                line.push_str(&format!("\n  no longer needs: {id}"));
            }
            if added.is_empty() && removed.is_empty() {
                line.push_str(", with the same permissions");
            }
            line.push_str(&format!(
                "\n  `glint theme install {source}` installs it beside this one"
            ));
            let added: Vec<Value> = added
                .iter()
                .map(|permission| {
                    json!({
                        "id": permission.id,
                        "role": permission.role.as_str(),
                        "access": permission.access,
                        "sensitivity": permission.sensitivity,
                        "reason": permission.reason,
                    })
                })
                .collect();
            let entry = json!({
                "id": package.id,
                "installed": package.version,
                "state": "available",
                "available": there.version,
                "source": source,
                "permissions": { "added": added, "removed": removed },
            });
            return Ok((entry, line));
        }
    };
    let entry = json!({
        "id": package.id,
        "installed": package.version,
        "state": state,
    });
    Ok((entry, line))
}

/// What `there` asks for and `here` does not, and the other way around.
fn permission_delta<'a>(
    here: &'a [PermissionInfo],
    there: &'a [PermissionInfo],
) -> (Vec<&'a PermissionInfo>, Vec<&'a str>) {
    let has = |list: &[PermissionInfo], id: &str| list.iter().any(|known| known.id == id);
    let added = there.iter().filter(|new| !has(here, &new.id)).collect();
    let removed = here
        .iter()
        .filter(|old| !has(there, &old.id))
        .map(|old| old.id.as_str())
        .collect();
    (added, removed)
}
