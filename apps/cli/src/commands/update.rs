//! `glint theme update` (CLI-005, INS-008): whether the sources of installed
//! themes have something newer and what it would change, the update itself after
//! a yes, and the way back. The core, or the store when none runs, compares the
//! releases and moves the profiles; this asks the sources and the user.
//!
//! A source is looked for only where the theme came from (ADR 0006), and only
//! asked about that theme: no request says what else is installed.

use std::collections::BTreeMap;

use glint_installer::{DEFAULT_ALIAS, DEFAULT_THEME_ID};
use glint_ipc::{
    GlintRequest, PackageInfo, PermissionInfo, ResponseBody, ReviewTarget, SurfaceChange,
    ThemeReviewReply, ThemeUpdateReply, UpdateApproval, UpdatePackage,
};
use glint_registry::{RegistryError, RegistryErrorCode, find};
use glint_schema::PackageOrigin;
use glint_sources::{ThemeSource, parse_theme_source};
use semver::Version;
use serde_json::{Value, json};

use super::profile::ask;
use super::registry::{Fetched, Registries, registry_error};
use super::{Terminal, source_error, source_url_error, theme};
use crate::cli::Invocation;
use crate::error::{CliError, ErrorKind, codes};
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
    /// A newer version, looked at but not installed.
    Newer(Box<Newer>),
}

struct Newer {
    review: ThemeReviewReply,
    /// What `glint theme install` takes to install it.
    source: String,
    fetched: Fetched,
}

/// `glint theme update [--check | --undo] [--yes] [--allow PERMISSION] [THEME]`.
pub fn update(
    invocation: &Invocation,
    json: bool,
    terminal: Terminal,
) -> Result<Success, CliError> {
    let theme = invocation.args.first().map(String::as_str);
    let check = invocation.flag("check");
    let undo = invocation.flag("undo");
    let yes = invocation.flag("yes");
    let allow = invocation.option("allow");
    if check {
        if undo || yes || allow.is_some() {
            return Err(CliError::usage(
                "`--check` only looks: it takes no `--undo`, `--yes` or `--allow`",
            ));
        }
        return look_at_all(theme);
    }
    let Some(theme) = theme else {
        return Err(CliError::usage(
            "name the theme to update; `glint theme update --check` looks at all of them",
        ));
    };
    let allow: Vec<&str> = allow
        .into_iter()
        .flat_map(|list| list.split(','))
        .map(str::trim)
        .collect();
    if undo {
        return go_back(theme, yes, &allow, json, terminal);
    }
    update_one(theme, yes, &allow, json, terminal)
}

/// The installed releases to look at: of each theme the newest one that a
/// profile uses, or the newest one.
fn releases<'a>(
    theme: Option<&str>,
    packages: &'a [PackageInfo],
) -> Result<Vec<(Version, &'a PackageInfo)>, CliError> {
    let wanted = theme.map(|query| installed(query, packages)).transpose()?;
    let mut chosen: BTreeMap<&str, ((bool, Version), &PackageInfo)> = BTreeMap::new();
    for package in packages {
        let named = match &wanted {
            None => true,
            Some(Wanted::Theme(id)) => *id == package.id,
            Some(Wanted::Release(digest)) => *digest == package.digest,
        };
        let Ok(version) = Version::parse(&package.version) else {
            continue;
        };
        let rank = (!package.profiles.is_empty(), version);
        if named
            && chosen
                .get(package.id.as_str())
                .is_none_or(|(known, _)| *known < rank)
        {
            chosen.insert(&package.id, (rank, package));
        }
    }
    Ok(chosen
        .into_values()
        .map(|((_, version), package)| (version, package))
        .collect())
}

/// `glint theme update --check [THEME]`.
fn look_at_all(theme: Option<&str>) -> Result<Success, CliError> {
    let registries = Registries::open()?;
    let (list, route) = theme::installed()?;
    let newest = releases(theme, &list.packages)?;

    let mut themes = Vec::new();
    let mut text = String::new();
    let mut failed: Option<CliError> = None;
    for (version, package) in &newest {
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

/// What the user named: a theme, or one release of it.
enum Wanted {
    Theme(String),
    Release(String),
}

/// What `query` names, or the typed "not installed" of every other command.
fn installed(query: &str, packages: &[PackageInfo]) -> Result<Wanted, CliError> {
    let query = if query == DEFAULT_ALIAS {
        DEFAULT_THEME_ID
    } else {
        query
    };
    if packages.iter().any(|package| package.id == query) {
        return Ok(Wanted::Theme(query.to_owned()));
    }
    // `ID@VERSION` or a digest.
    Ok(Wanted::Release(
        review(ReviewTarget::Theme(query.to_owned()))?.digest,
    ))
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
            registries.allow_git()?;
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
    compare(fetched, package, installed, source)
}

fn compare(
    fetched: Fetched,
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
            Found::Newer(Box::new(Newer {
                review: there,
                source,
                fetched,
            }))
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
        Found::Newer(newer) => {
            let Newer {
                review: there,
                source,
                ..
            } = &**newer;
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
                "\n  `glint theme update {}` shows what it changes and asks before it updates",
                package.id
            ));
            let added: Vec<Value> = added.into_iter().map(permission_json).collect();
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

fn permission_json(permission: &PermissionInfo) -> Value {
    json!({
        "id": permission.id,
        "role": permission.role.as_str(),
        "access": permission.access,
        "sensitivity": permission.sensitivity,
        "reason": permission.reason,
    })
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

/// Ask the core, or the store when none runs, about an update.
fn send(
    theme: &str,
    package: Option<UpdatePackage>,
    approval: Option<UpdateApproval>,
) -> Result<(ThemeUpdateReply, &'static str), CliError> {
    let (body, route) = ask(GlintRequest::ThemeUpdate {
        theme: theme.to_owned(),
        package,
        approval,
    })?;
    match body {
        ResponseBody::ThemeUpdated(reply) => Ok((*reply, route)),
        other => Err(ipc::unexpected(&other)),
    }
}

/// `glint theme update THEME`: show what the newer version changes, and make
/// the change after a yes.
fn update_one(
    theme: &str,
    yes: bool,
    allow: &[&str],
    json: bool,
    terminal: Terminal,
) -> Result<Success, CliError> {
    let registries = Registries::open()?;
    let (list, route) = theme::installed()?;
    let newest = releases(Some(theme), &list.packages)?;
    let Some((version, package)) = newest.first() else {
        return Err(CliError::new(
            ErrorKind::NotFound,
            codes::NO_UPDATE_SOURCE,
            format!("{theme} has no version that can be compared; nothing was changed"),
        ));
    };
    let newer = match look(&registries, package, version)? {
        Found::NoSource => {
            return Err(CliError::new(
                ErrorKind::NotFound,
                codes::NO_UPDATE_SOURCE,
                format!(
                    "{} was imported from a file, so there is no place to look for updates; \
                     `glint theme import` takes a newer file",
                    package.id
                ),
            ));
        }
        found @ (Found::Current | Found::Changed) => {
            let (mut entry, line) = describe(package, &found)?;
            entry["route"] = json!(route);
            return Ok(Success {
                data: entry,
                text: format!("{} {}: {line}", package.id, package.version),
            });
        }
        Found::Newer(newer) => newer,
    };
    let path = theme::absolute(newer.fetched.archive.path())?;
    let offered = || UpdatePackage {
        path: path.to_string_lossy().into_owned(),
        origin: theme::import_origin(&newer.fetched.origin),
    };
    let (look, _) = send(&package.digest, Some(offered()), None)?;
    let shown = update_json(&look, "available");
    let mut permissions = look.kept.clone();
    if yes {
        permissions.extend(allow.iter().map(|id| (*id).to_owned()));
    } else {
        let question = format!(
            "{}\nUpdate {} from {} to {}{}?",
            changes(&look),
            look.to.id,
            look.from.version,
            look.to.version,
            if look.added.is_empty() {
                String::new()
            } else {
                format!(" and allow it: {}", look.added.join(", "))
            },
        );
        let mut needs = format!(
            "`glint theme update` changes {} from {} to {}",
            look.to.id, look.from.version, look.to.version
        );
        if !look.added.is_empty() {
            needs.push_str(&format!(
                ", which asks for new permissions (`--allow {}`)",
                look.added.join(",")
            ));
        }
        let agreed = super::confirm(&question, &needs, json, terminal)
            .map_err(|error| error.with_detail("update", shown.clone()))?;
        if !agreed {
            let mut data = update_json(&look, "declined");
            data["route"] = json!(route);
            return Ok(Success {
                data,
                text: format!("{} {} stays as it is", look.from.id, look.from.version),
            });
        }
        permissions.extend(look.added.iter().cloned());
    }
    let approval = UpdateApproval {
        digest: look.to.digest,
        permissions,
    };
    let (done, route) = send(&package.digest, Some(offered()), Some(approval))
        .map_err(|error| error.with_detail("update", shown))?;
    Ok(finished(&done, "updated", route))
}

/// `glint theme update --undo THEME`: the version that the last update
/// replaced, in the profiles it changed. Asks only when that version had a
/// permission that the newer one does not ask for.
fn go_back(
    theme: &str,
    yes: bool,
    allow: &[&str],
    json: bool,
    terminal: Terminal,
) -> Result<Success, CliError> {
    let (look, route) = send(theme, None, None)?;
    let shown = update_json(&look, "available");
    let mut permissions = look.kept.clone();
    if yes {
        permissions.extend(allow.iter().map(|id| (*id).to_owned()));
    } else if !look.restored.is_empty() {
        let (newer, earlier) = (&look.from.version, &look.to.version);
        let question = format!(
            "{}\nGo back from {} {newer} to {earlier} and allow it again: {}?",
            changes(&look),
            look.to.id,
            look.restored.join(", "),
        );
        let needs = format!(
            "`glint theme update --undo` changes {} from {newer} to {earlier}, which was allowed \
             what {newer} does not ask for; that stays off without `--allow {}`",
            look.to.id,
            look.restored.join(","),
        );
        let agreed = super::confirm(&question, &needs, json, terminal)
            .map_err(|error| error.with_detail("update", shown.clone()))?;
        if !agreed {
            let mut data = update_json(&look, "declined");
            data["route"] = json!(route);
            return Ok(Success {
                data,
                text: format!("{} {newer} stays as it is", look.to.id),
            });
        }
        permissions.extend(look.restored.iter().cloned());
    }
    let approval = UpdateApproval {
        digest: look.to.digest,
        permissions,
    };
    let (done, route) = send(&look.from.digest, None, Some(approval))
        .map_err(|error| error.with_detail("update", shown))?;
    let mut undone = finished(&done, "undone", route);
    for id in &look.restored {
        if !done.restored.contains(id) {
            undone.text.push_str(&format!("\n  stays off: {id}"));
        }
    }
    Ok(undone)
}

fn finished(done: &ThemeUpdateReply, state: &str, route: &str) -> Success {
    let mut text = format!(
        "{state}: {} {} -> {}\n{}",
        done.to.id,
        done.from.version,
        done.to.version,
        changes(done)
    );
    if state == "updated" && !done.profiles.is_empty() {
        text.push_str(&format!(
            "\n  {} stays installed; `glint theme update --undo {}` goes back to it.",
            done.from.version, done.to.id
        ));
    }
    for warning in &done.warnings {
        text.push_str(&format!("\n  warning: {warning}"));
    }
    let mut data = update_json(done, state);
    data["warnings"] = json!(done.warnings);
    data["route"] = json!(route);
    Success { data, text }
}

/// What an update changes, for a person.
fn changes(update: &ThemeUpdateReply) -> String {
    let mut lines = Vec::new();
    let explained = |id: &String| {
        update
            .to
            .permissions
            .iter()
            .find(|permission| permission.id == *id)
            .map_or_else(
                || id.clone(),
                |permission| {
                    format!(
                        "{id} ({}, {}): {}",
                        permission.role.as_str(),
                        permission.access,
                        permission.reason
                    )
                },
            )
    };
    for id in &update.added {
        lines.push(format!("  new permission: {}", explained(id)));
    }
    for id in &update.restored {
        lines.push(format!("  allowed again: {}", explained(id)));
    }
    for id in &update.kept {
        lines.push(format!("  still allowed: {id}"));
    }
    for id in &update.removed {
        lines.push(format!("  no longer needs: {id}"));
    }
    for notice in &update.to.capability_notices {
        lines.push(format!(
            "  here: {} is {} ({})",
            notice.id,
            notice.status.as_str(),
            notice.reason
        ));
    }
    for profile in &update.profiles {
        let active = if profile.active { " (active)" } else { "" };
        lines.push(format!("  profile {}{active}:", profile.id));
        lines.extend(
            profile
                .surfaces
                .iter()
                .map(|change| format!("    {}: {}", change.surface, surface(change))),
        );
    }
    if update.profiles.is_empty() {
        lines.push("  no profile uses it".to_owned());
    }
    lines.join("\n")
}

fn surface(change: &SurfaceChange) -> String {
    let before = change.before.as_deref().unwrap_or("nothing");
    let after = change.after.as_deref().unwrap_or("nothing");
    let mut text = match change.effect.as_str() {
        "unchanged" => format!("stays {after}"),
        "updated" => format!("{before} -> {after}"),
        "replaced" => format!("{after}, because the new version no longer has it"),
        "added" => format!("new, from {after}"),
        "removed" => "no longer shown, because the new version does not have it".to_owned(),
        other => format!("{other}: {before} -> {after}"),
    };
    if change.moved {
        text.push_str(", in another place or size");
    }
    if let Some(capability) = &change.blocked {
        text.push_str(&format!(" (not shown here: no {capability})"));
    }
    text
}

fn update_json(update: &ThemeUpdateReply, state: &str) -> Value {
    let release =
        |review: &ThemeReviewReply| json!({ "version": review.version, "digest": review.digest });
    let explained = |ids: &[String]| -> Vec<Value> {
        update
            .to
            .permissions
            .iter()
            .filter(|permission| ids.contains(&permission.id))
            .map(permission_json)
            .collect()
    };
    let profiles: Vec<Value> = update
        .profiles
        .iter()
        .map(|profile| {
            let surfaces: Vec<Value> = profile
                .surfaces
                .iter()
                .map(|change| {
                    json!({
                        "surface": change.surface,
                        "before": change.before,
                        "after": change.after,
                        "effect": change.effect,
                        "moved": change.moved,
                        "blocked": change.blocked,
                    })
                })
                .collect();
            json!({ "id": profile.id, "active": profile.active, "surfaces": surfaces })
        })
        .collect();
    json!({
        "id": update.to.id,
        "installed": update.from.version,
        "state": state,
        "from": release(&update.from),
        "to": release(&update.to),
        "permissions": {
            "added": explained(&update.added),
            "removed": update.removed,
            "kept": update.kept,
            "restored": explained(&update.restored),
        },
        "profiles": profiles,
    })
}
