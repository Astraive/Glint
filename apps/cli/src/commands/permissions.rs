//! `glint theme info`, `glint permissions list` and `glint permissions revoke`
//! (CLI-004): what a theme asks for, what was granted, and taking it back
//! without removing the theme.

use glint_installer::{DEFAULT_ALIAS, DEFAULT_THEME_ID};
use glint_ipc::{GlintRequest, GrantInfo, ResponseBody, ReviewTarget, ThemeReviewReply};
use serde_json::{Value, json};

use super::profile::ask;
use crate::error::CliError;
use crate::ipc;
use crate::output::Success;

/// `glint theme info ID`: the review the manager shows before a theme is used.
pub fn info(query: &str) -> Result<Success, CliError> {
    let theme = if query == DEFAULT_ALIAS {
        DEFAULT_THEME_ID
    } else {
        query
    };
    let (body, route) = ask(GlintRequest::ThemeReview(ReviewTarget::Theme(
        theme.to_owned(),
    )))?;
    let ResponseBody::ThemeReviewed(review) = body else {
        return Err(ipc::unexpected(&body));
    };
    Ok(Success {
        data: info_json(&review, route),
        text: info_text(&review),
    })
}

fn info_json(review: &ThemeReviewReply, route: &str) -> Value {
    let permissions: Vec<Value> = review
        .permissions
        .iter()
        .map(|permission| {
            json!({
                "id": permission.id,
                "role": permission.role.as_str(),
                "access": permission.access,
                "sensitivity": permission.sensitivity,
                "changesSystemSetting": permission.os_setting,
                "reason": permission.reason,
                "granted": permission.granted,
            })
        })
        .collect();
    let support: Vec<Value> = review
        .capability_notices
        .iter()
        .map(|notice| {
            json!({
                "id": notice.id,
                "role": notice.role.as_str(),
                "status": notice.status.as_str(),
                "reason": notice.reason,
            })
        })
        .collect();
    json!({
        "id": review.id,
        "version": review.version,
        "name": review.name,
        "description": review.description,
        "publisher": {
            "name": review.publisher.name,
            "email": review.publisher.email,
            "url": review.publisher.url,
        },
        "license": review.license,
        "digest": review.digest,
        "size": review.size,
        "origin": review.origin,
        "source": { "kind": review.source_kind, "locator": review.source_locator },
        "signing": review.signing,
        "platforms": review.platforms,
        "host": review.host,
        "surfaces": review.surfaces,
        "profile": review.profile_id,
        "permissions": permissions,
        "limits": support,
        "route": route,
    })
}

fn info_text(review: &ThemeReviewReply) -> String {
    let publisher = [&review.publisher.email, &review.publisher.url]
        .into_iter()
        .flatten()
        .fold(review.publisher.name.clone(), |text, contact| {
            format!("{text}, {contact}")
        });
    let mut text = format!(
        "{} {} ({})\n  publisher  {publisher} (as the package says, not verified)\n  \
         origin     {} ({} {})\n  signing    {}\n  license    {}\n  systems    {}\n  \
         surfaces   {}\n  sha256     {}\n",
        review.id,
        review.version,
        review.name,
        review.origin,
        review.source_kind,
        review.source_locator,
        review.signing,
        review.license,
        review.platforms.join(", "),
        review.surfaces.join(", "),
        review.digest,
    );
    if review.permissions.is_empty() {
        text.push_str("  It asks for no permission.");
        return text;
    }
    text.push_str(&format!("  permissions in profile {}:", review.profile_id));
    for permission in &review.permissions {
        text.push_str(&format!(
            "\n    {} ({}, {}): {}",
            permission.id,
            permission.role.as_str(),
            if permission.granted {
                "granted"
            } else {
                "not granted"
            },
            permission.reason,
        ));
    }
    for notice in &review.capability_notices {
        text.push_str(&format!(
            "\n  here: {} is {} ({})",
            notice.id,
            notice.status.as_str(),
            notice.reason
        ));
    }
    text
}

fn grant_json(grant: &GrantInfo) -> Value {
    json!({
        "profile": grant.profile_id,
        "theme": { "id": grant.id, "version": grant.version, "digest": grant.digest },
        "permission": grant.capability,
    })
}

/// `glint permissions list`.
pub fn list() -> Result<Success, CliError> {
    let (body, route) = ask(GlintRequest::PermissionList)?;
    let ResponseBody::PermissionList(reply) = body else {
        return Err(ipc::unexpected(&body));
    };
    let text = if reply.grants.is_empty() {
        "no permission is granted to any theme; `glint theme info ID` shows what one asks for"
            .to_owned()
    } else {
        let lines: Vec<String> = reply
            .grants
            .iter()
            .map(|grant| {
                format!(
                    "{}  {} {}  {}",
                    grant.profile_id, grant.id, grant.version, grant.capability
                )
            })
            .collect();
        lines.join("\n")
    };
    let grants: Vec<Value> = reply.grants.iter().map(grant_json).collect();
    Ok(Success {
        data: json!({ "grants": grants, "route": route }),
        text,
    })
}

/// `glint permissions revoke THEME PERMISSION [--profile ID]`.
pub fn revoke(theme: &str, capability: &str, profile: Option<&str>) -> Result<Success, CliError> {
    let (body, route) = ask(GlintRequest::PermissionRevoke {
        theme: theme.to_owned(),
        capability: capability.to_owned(),
        profile: profile.map(str::to_owned),
    })?;
    let ResponseBody::PermissionRevoked(reply) = body else {
        return Err(ipc::unexpected(&body));
    };
    let grant = &reply.grant;
    let text = if reply.revoked {
        format!(
            "revoked: {} for {} {} in profile {}\n  The theme stays installed.",
            grant.capability, grant.id, grant.version, grant.profile_id
        )
    } else {
        format!(
            "nothing to revoke: {} {} does not have {} in profile {}",
            grant.id, grant.version, grant.capability, grant.profile_id
        )
    };
    let mut data = grant_json(grant);
    data["revoked"] = Value::from(reply.revoked);
    data["route"] = Value::from(route);
    Ok(Success { data, text })
}
