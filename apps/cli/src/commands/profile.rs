//! `glint profile list|create|set-surface|use` (PRF-004): themes mixed per
//! surface. Each request goes to the running core, or runs on the store when
//! no core runs; both give the same answer.

use glint_ipc::{GlintRequest, ProfileInfo, ProfileTheme, ResponseBody};
use serde_json::{Value, json};

use super::theme;
use crate::error::CliError;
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
    let (body, route) = ask(GlintRequest::ThemeRevert)?;
    Ok(theme::activation(&theme::activation_reply(body)?, route))
}

/// `glint profile use ID`.
pub fn use_profile(profile: &str) -> Result<Success, CliError> {
    let (body, route) = ask(GlintRequest::ProfileUse {
        profile: profile.to_owned(),
    })?;
    Ok(theme::activation(&theme::activation_reply(body)?, route))
}
