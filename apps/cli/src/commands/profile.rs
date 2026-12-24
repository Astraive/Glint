//! `glint profile list|create|set-surface|use` (PRF-004) and `export`
//! (PRF-006): themes mixed per surface. Each request goes to the running core, or runs on the store when
//! no core runs; both give the same answer.

use std::path::Path;

use glint_ipc::{GlintRequest, ProfileExportTheme, ProfileInfo, ProfileTheme, ResponseBody};
use serde_json::{Value, json};

use super::{Terminal, theme};
use crate::cli::Invocation;
use crate::error::{CliError, ErrorKind, codes};
use crate::ipc::{self, Route};
use crate::output::Success;

/// Answer `request` and say where that happened.
pub(super) fn ask(request: GlintRequest) -> Result<(ResponseBody, &'static str), CliError> {
    let paths = theme::paths()?;
    let route = ipc::route(&paths, true)?;
    let name = route.name();
    let body = match route {
        Route::Daemon(mut client) => ipc::request(&mut client, request)?,
        Route::Offline => {
            let mut installer = theme::open(&paths)?;
            glint_core::offline_operation(&mut installer, &request).map_err(|error| {
                match error.operation() {
                    Some(failure) => ipc::operation_error(failure, error.message()),
                    None => ipc::ipc_error(&error),
                }
                .with_detail("route", name)
            })?
        }
    };
    Ok((body, name))
}

fn theme_json(theme: &ProfileTheme) -> Value {
    json!({ "id": theme.id, "version": theme.version })
}

fn profile_json(profile: &ProfileInfo) -> Value {
    let surfaces: Vec<Value> = profile
        .surfaces
        .iter()
        .map(|(surface, theme)| json!({ "surface": surface, "theme": theme_json(theme) }))
        .collect();
    let locked: Vec<Value> = profile
        .locked
        .iter()
        .map(|theme| json!({ "id": theme.id, "version": theme.version, "digest": theme.digest }))
        .collect();
    json!({
        "id": profile.id,
        "name": profile.name,
        "active": profile.active,
        "revision": profile.revision,
        "baseTheme": profile.base_theme.as_ref().map(theme_json),
        "surfaces": surfaces,
        "locked": locked,
    })
}

fn describe(profile: &ProfileInfo) -> String {
    let theme = |theme: &ProfileTheme| format!("{} {}", theme.id, theme.version);
    let mut text = format!(
        "{}{}\n  base theme: {}",
        profile.id,
        if profile.active { " (active)" } else { "" },
        profile
            .base_theme
            .as_ref()
            .map_or_else(|| "the bundled default theme".to_owned(), theme)
    );
    for (surface, from) in &profile.surfaces {
        text.push_str(&format!("\n  {surface}: {}", theme(from)));
    }
    text
}

/// `glint profile list`.
pub fn list() -> Result<Success, CliError> {
    let (body, route) = ask(GlintRequest::ProfileList)?;
    let ResponseBody::ProfileList(reply) = body else {
        return Err(ipc::unexpected(&body));
    };
    let text = if reply.profiles.is_empty() {
        "no profiles yet; `glint theme use ID` or `glint profile create ID` makes one".to_owned()
    } else {
        let profiles: Vec<String> = reply.profiles.iter().map(describe).collect();
        profiles.join("\n")
    };
    let profiles: Vec<Value> = reply.profiles.iter().map(profile_json).collect();
    Ok(Success {
        data: json!({ "profiles": profiles, "route": route }),
        text,
    })
}

/// `glint profile create ID [--theme THEME]`: an existing profile is never
/// replaced, and the active one stays active.
pub fn create(profile: &str, theme: Option<&str>) -> Result<Success, CliError> {
    change(
        "created",
        GlintRequest::ProfileCreate {
            profile: profile.to_owned(),
            theme: theme.map(str::to_owned),
        },
    )
}

/// `glint profile set-surface ID SURFACE THEME`, or `--clear` in place of the
/// theme to give the surface back to the profile's base theme.
pub fn set_surface(
    profile: &str,
    surface: &str,
    theme: Option<&str>,
    clear: bool,
) -> Result<Success, CliError> {
    if theme.is_some() == clear {
        return Err(CliError::usage(
            "name the THEME the surface comes from, or give `--clear` to take it from the \
             profile's base theme again",
        ));
    }
    change(
        "changed",
        GlintRequest::ProfileSetSurface {
            profile: profile.to_owned(),
            surface: surface.to_owned(),
            theme: theme.map(str::to_owned),
        },
    )
}

fn change(what: &str, request: GlintRequest) -> Result<Success, CliError> {
    let (body, route) = ask(request)?;
    let ResponseBody::ProfileChanged(reply) = body else {
        return Err(ipc::unexpected(&body));
    };
    let mut text = format!("{what}: {}", describe(&reply.profile));
    if !reply.profile.active {
        text.push_str(&format!(
            "\n  Not active; `glint profile use {}` applies it.",
            reply.profile.id
        ));
    }
    for warning in &reply.warnings {
        text.push_str(&format!("\n  warning: {warning}"));
    }
    Ok(Success {
        data: json!({
            "profile": profile_json(&reply.profile),
            "warnings": reply.warnings,
            "route": route,
        }),
        text,
    })
}

/// `glint theme revert`: the theme that was active before, in the profile it
/// was active in. A second revert comes back.
pub fn revert() -> Result<Success, CliError> {
    let (body, route) = ask(GlintRequest::ThemeRevert).map_err(|mut error| {
        if error.code == "GLINT_DAEMON_PERMISSION_NOT_APPROVED" {
            error.message.push_str(
                "; `glint theme update --undo THEME` or `glint theme update THEME` shows it and asks",
            );
        }
        error
    })?;
    Ok(theme::activation(&theme::activation_reply(body)?, route))
}

/// `glint profile export [--embed-themes [--yes]] [-o PATH] ID` (PRF-006).
/// The package names the profile's themes. `--embed-themes` puts copies of
/// them in it, after a yes to exactly the releases it would copy.
pub fn export(
    invocation: &Invocation,
    json: bool,
    terminal: Terminal,
) -> Result<Success, CliError> {
    let profile = &invocation.args[0];
    let confirmed = invocation.flag("yes");
    let request = |embed: &[String], destination: Option<String>| {
        let (body, route) = ask(GlintRequest::ProfileExport {
            profile: profile.clone(),
            embed: embed.to_vec(),
            destination,
        })?;
        match body {
            ResponseBody::ProfileExported(reply) => Ok((reply, route)),
            other => Err(ipc::unexpected(&other)),
        }
    };

    let mut embed = Vec::new();
    if invocation.flag("embed-themes") {
        let (plan, _) = request(&[], None)?;
        let copies: Vec<&ProfileExportTheme> =
            plan.themes.iter().filter(|theme| !theme.bundled).collect();
        embed = copies
            .iter()
            .map(|theme| theme.theme.digest.clone())
            .collect();
        // Says so before asking when a license forbids it.
        request(&embed, None)?;
        if !embed.is_empty() && !confirmed {
            let list: Vec<String> = copies.iter().map(|theme| describe_theme(theme)).collect();
            let list = list.join(", ");
            let agreed = super::confirm(
                &format!("Put full copies of these themes into the package: {list}?"),
                &format!(
                    "`--embed-themes` puts full copies of these themes into the package: {list}"
                ),
                json,
                terminal,
            )?;
            if !agreed {
                embed.clear();
            }
        }
    } else if confirmed {
        return Err(CliError::usage("`--yes` only confirms `--embed-themes`"));
    }

    let dest = invocation
        .option("output")
        .map_or_else(|| format!("{profile}.profile.glint"), str::to_owned);
    let target = theme::absolute(Path::new(&dest))?;
    let (reply, route) = request(&embed, Some(target.to_string_lossy().into_owned()))?;
    let archive = reply.archive.as_ref().ok_or_else(|| {
        CliError::new(
            ErrorKind::Failure,
            codes::IO,
            "the profile package was not written",
        )
    })?;

    let mut text = format!(
        "exported: {} -> {dest}\n  sha256   {}",
        reply.profile, archive.digest
    );
    for theme in &reply.themes {
        text.push_str(&format!(
            "\n  theme    {}: {}",
            describe_theme(theme),
            if theme.bundled {
                "part of Glint"
            } else if theme.embedded {
                "included"
            } else {
                "named only; the other person installs it first"
            }
        ));
    }
    if !reply.removed.is_empty() {
        text.push_str(&format!(
            "\n  Left out, because it is only valid on this computer: {}",
            reply.removed.join(", ")
        ));
    }
    let themes: Vec<Value> = reply
        .themes
        .iter()
        .map(|theme| {
            json!({
                "id": theme.theme.id,
                "version": theme.theme.version,
                "digest": theme.theme.digest,
                "license": theme.license,
                "redistributable": theme.redistributable,
                "bundled": theme.bundled,
                "embedded": theme.embedded,
            })
        })
        .collect();
    Ok(Success {
        data: json!({
            "profile": reply.profile,
            "archive": { "path": dest, "sha256": archive.digest, "size": archive.size },
            "themes": themes,
            "removed": reply.removed,
            "route": route,
        }),
        text,
    })
}

fn describe_theme(theme: &ProfileExportTheme) -> String {
    format!(
        "{} {} ({})",
        theme.theme.id, theme.theme.version, theme.license
    )
}

/// `glint profile use ID`.
pub fn use_profile(profile: &str) -> Result<Success, CliError> {
    let (body, route) = ask(GlintRequest::ProfileUse {
        profile: profile.to_owned(),
    })?;
    Ok(theme::activation(&theme::activation_reply(body)?, route))
}
