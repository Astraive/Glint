//! `glint theme import/list/export/remove/use`, `glint safe-mode` and
//! `glint recover` (CLI-002, CLI-006, INS-005). Glint-state only: no native
//! OS setting is touched here.
//!
//! Each command first decides its route ([`crate::ipc::route`]): with a
//! core running it sends the typed IPC operation and the core runs it on
//! its own installer (the single writer); with none it opens the installer
//! itself through `glint-sources` (staging) and `glint-installer` (store,
//! activation, export, bundled default theme). Both paths build the same
//! reply values (`glint_ipc::ThemeListReply`, ...) and render them the same
//! way, so the JSON `data` differs only in `route`.

use std::fs;
use std::path::{Path, PathBuf};

use glint_core::ActivationTarget;
use glint_installer::{
    ErrorCode as InstallCode, InstallError, InstalledPackage, Installer, InstallerFailure, Removed,
    is_bundled,
};
use glint_ipc::{
    ActiveInfo, CapabilityNotice, GlintRequest, ImportOrigin, PackageInfo, ResponseBody,
    ThemeActivationReply, ThemeExportReply, ThemeImportReply, ThemeListReply, ThemeRemoveReply,
};
use glint_sources::{Download, LocalSource, PackageSource, RemoteOrigin, stage_download};
use glint_storage::{ActiveTheme, DatabaseRecovery, ErrorCategory, GlintPaths, StorageError};
use serde_json::{Value, json};

use super::{local_path, local_source, source_error};
use crate::default_theme::DEFAULT_THEME;
use crate::error::{CliError, ErrorKind, codes};
use crate::ipc::{self, Route};
use crate::output::Success;

/// The resolved Glint home (`GLINT_HOME` or the OS directories).
pub fn paths() -> Result<GlintPaths, CliError> {
    GlintPaths::resolve().map_err(|error| storage_error(&error))
}

/// Open the installer for the offline route. Opening recovers interrupted
/// operations and a corrupt database before any command runs. A core that
/// started after routing holds the lock: that is exit 6, never a silent
/// retry.
pub fn open(paths: &GlintPaths) -> Result<Installer, CliError> {
    open_with(paths, Installer::open)
}

fn open_with(
    paths: &GlintPaths,
    open: fn(&GlintPaths) -> Result<Installer, InstallError>,
) -> Result<Installer, CliError> {
    open(paths).map_err(|error| {
        if error.code() == InstallCode::Busy && ipc::core_running(paths) {
            ipc::core_unreachable("it started while this command was running")
                .with_detail("installCode", InstallCode::Busy.as_str())
        } else {
            install_error(&error)
        }
    })
}

/// Make `path` absolute against the CLI's working directory: the core's
/// working directory is not the caller's.
pub(super) fn absolute(path: &Path) -> Result<PathBuf, CliError> {
    std::path::absolute(path).map_err(|error| {
        CliError::new(
            ErrorKind::Failure,
            codes::IO,
            format!("could not resolve {}: {error}", path.display()),
        )
    })
}

/// `glint theme import PATH`: stage a `.glint` (or a theme directory) through
/// the strict reader and install it without activating. A rejected package
/// changes nothing, so the active theme is kept.
pub fn import(input: &str) -> Result<Success, CliError> {
    let source = local_source(input)?;
    let path = source.local_path().unwrap_or(Path::new(input));
    install(path, None)
}

/// The wire form of where a package was downloaded.
pub(super) fn import_origin(origin: &RemoteOrigin) -> ImportOrigin {
    match origin {
        RemoteOrigin::Artifact { url } => ImportOrigin::ArtifactUrl { url: url.clone() },
        RemoteOrigin::Registry { name, url } => ImportOrigin::Registry {
            name: name.clone(),
            url: url.clone(),
        },
        RemoteOrigin::Git {
            url,
            reference,
            subpath,
            commit,
        } => ImportOrigin::Git {
            url: url.clone(),
            reference: reference.clone(),
            subpath: subpath.clone(),
            commit: commit.clone(),
        },
    }
}

/// Install the archive or directory at `path`, or the archive that was
/// `downloaded` to it, without activating it.
pub(super) fn install(
    path: &Path,
    downloaded: Option<(&Download, &RemoteOrigin)>,
) -> Result<Success, CliError> {
    let paths = paths()?;
    let route = ipc::route(&paths, true)?;
    let route_name = route.name();
    let reply = match route {
        Route::Daemon(mut client) => {
            let request = GlintRequest::ThemeImport {
                path: absolute(path)?.to_string_lossy().into_owned(),
                // The core installs the bytes whose digest was checked here.
                reviewed: downloaded.map(|(download, _)| download.sha256().to_owned()),
                origin: downloaded.map(|(_, origin)| import_origin(origin)),
            };
            match ipc::request(&mut client, request)? {
                ResponseBody::ThemeImported(reply) => *reply,
                other => return Err(ipc::unexpected(&other)),
            }
        }
        Route::Offline => {
            let mut installer = open(&paths)?;
            let staging_root = installer.staging_root();
            let staged = match downloaded {
                Some((_, origin)) => stage_download(path, origin, &staging_root),
                None => LocalSource::new().stage(&local_path(path), &staging_root),
            }
            .map_err(|error| source_error(&error).with_detail("route", "offline"))?;
            let notices = glint_core::offline_import_notices(&staged.candidate.manifest);
            let imported = installer
                .import(staged.candidate, staged.origin, &DEFAULT_THEME)
                .map_err(|error| install_error(&error))?;
            let active = installer
                .active_theme()
                .map_err(|error| install_error(&error))?;
            let mut reply = ThemeImportReply::new(
                package_info(&imported.package),
                imported.already_installed,
                active.as_ref().map(active_info),
            );
            reply.capability_notices = notices;
            reply
        }
    };
    let package = &reply.package;
    let mut text = format!(
        "{} {} {} ({})\n  sha256   {}\n  Not activated; run `glint theme use {}` to use it.",
        if reply.already_installed {
            "already installed:"
        } else {
            "imported:"
        },
        package.id,
        package.version,
        package.origin,
        package.digest,
        package.id,
    );
    append_notices(&mut text, &reply.capability_notices);
    Ok(Success {
        data: json!({
            "package": package_json(package, reply.active.as_ref()),
            "alreadyInstalled": reply.already_installed,
            "activated": false,
            "active": active_json(reply.active.as_ref()),
            "route": route_name,
        }),
        text,
    })
}

/// Every installed release and the active theme, and where the list is from.
pub fn installed() -> Result<(ThemeListReply, &'static str), CliError> {
    let paths = paths()?;
    let route = ipc::route(&paths, false)?;
    let route_name = route.name();
    let reply = match route {
        Route::Daemon(mut client) => match ipc::request(&mut client, GlintRequest::ThemeList)? {
            ResponseBody::ThemeList(reply) => reply,
            other => return Err(ipc::unexpected(&other)),
        },
        Route::Offline => {
            let installer = open(&paths)?;
            let packages = installer
                .installed()
                .map_err(|error| install_error(&error))?
                .iter()
                .map(|package| {
                    let profiles = installer.profiles_using(&package.digest)?;
                    Ok(package_info(package).with_use(package.pinned, profiles))
                })
                .collect::<Result<Vec<_>, InstallError>>()
                .map_err(|error| install_error(&error))?;
            let active = installer
                .active_theme()
                .map_err(|error| install_error(&error))?;
            ThemeListReply::new(packages, active.as_ref().map(active_info))
        }
    };
    Ok((reply, route_name))
}

/// `glint theme list`.
pub fn list() -> Result<Success, CliError> {
    let (reply, route_name) = installed()?;
    let active = reply.active.as_ref();
    let mut text = String::new();
    if reply.packages.is_empty() {
        text.push_str(
            "No themes installed. `glint theme import PATH` adds one; \
             `glint safe-mode` installs the bundled default theme.",
        );
    }
    for package in &reply.packages {
        let marker = if is_active(package, active) { "*" } else { " " };
        let bundled = if package.bundled { "  (bundled)" } else { "" };
        text.push_str(&format!(
            "{marker} {} {}  {}  {}{bundled}\n",
            package.id,
            package.version,
            &package.digest[..12.min(package.digest.len())],
            package.origin,
        ));
    }
    if let Some(active) = active {
        text.push_str(&format!("\nactive profile: {}", active.profile_id));
    }
    Ok(Success {
        data: json!({
            "packages": reply
                .packages
                .iter()
                .map(|p| package_json(p, active))
                .collect::<Vec<_>>(),
            "active": active_json(active),
            "route": route_name,
        }),
        text,
    })
}

/// `glint theme export [-o PATH] ID`: write an installed release's archive
/// without local data (default `./<id>-<version>.glint`).
pub fn export(query: &str, output: Option<&str>) -> Result<Success, CliError> {
    let paths = paths()?;
    let route = ipc::route(&paths, true)?;
    let route_name = route.name();
    let (reply, dest) = match route {
        Route::Daemon(mut client) => export_via_core(&mut client, query, output)?,
        Route::Offline => {
            let installer = open(&paths)?;
            let package = installer
                .find(query)
                .map_err(|error| install_error(&error))?;
            let dest = output.map_or_else(
                || PathBuf::from(format!("{}-{}.glint", package.id, package.version)),
                PathBuf::from,
            );
            let exported = installer
                .export(&package.digest, &dest)
                .map_err(|error| install_error(&error))?;
            let reply = ThemeExportReply::new(
                exported.id,
                exported.version,
                exported.digest.clone(),
                exported.path.display().to_string(),
                exported.digest,
                exported.size,
                u64::try_from(exported.files).unwrap_or(u64::MAX),
            );
            (reply, dest)
        }
    };
    let text = format!(
        "exported: {} {} -> {}\n  sha256   {}\n  byte-identical to the installed archive; no local paths, provenance or profile data included.",
        reply.id,
        reply.version,
        dest.display(),
        reply.digest,
    );
    Ok(Success {
        data: json!({
            "package": {
                "id": reply.id,
                "version": reply.version,
                "digest": reply.installed_digest,
            },
            "archive": {
                "path": dest.display().to_string(),
                "sha256": reply.digest,
                "size": reply.size,
                "files": reply.files,
            },
            "canonical": reply.is_canonical(),
            "route": route_name,
        }),
        text,
    })
}

/// Export through the core. Without `-o` the name depends on the release
/// the core resolves, so the core writes a temporary file in the working
/// directory and the CLI renames it to `<id>-<version>.glint`.
fn export_via_core(
    client: &mut glint_ipc::Client,
    query: &str,
    output: Option<&str>,
) -> Result<(ThemeExportReply, PathBuf), CliError> {
    let target = match output {
        Some(output) => absolute(Path::new(output))?,
        None => absolute(Path::new(&format!(
            ".glint-export-{}.tmp",
            std::process::id()
        )))?,
    };
    let request = GlintRequest::ThemeExport {
        theme: query.to_owned(),
        destination: target.to_string_lossy().into_owned(),
    };
    let reply = match ipc::request(client, request)? {
        ResponseBody::ThemeExported(reply) => reply,
        other => return Err(ipc::unexpected(&other)),
    };
    let Some(output) = output else {
        let dest = PathBuf::from(format!("{}-{}.glint", reply.id, reply.version));
        if let Err(error) = fs::rename(&target, &dest) {
            let _ = fs::remove_file(&target);
            return Err(
                super::io_error(&error, "move the exported archive into place")
                    .with_detail("path", dest.display().to_string())
                    .with_detail("route", "daemon"),
            );
        }
        return Ok((reply, dest));
    };
    Ok((reply, PathBuf::from(output)))
}

/// `glint theme remove ID`: remove an installed release that no profile
/// uses. With `--fallback` also one that is used: its profiles get the bundled
/// default theme first (INS-009).
pub fn remove(query: &str, fallback: bool) -> Result<Success, CliError> {
    let paths = paths()?;
    let route = ipc::route(&paths, true)?;
    let route_name = route.name();
    let removed = match route {
        Route::Daemon(mut client) => {
            let request = GlintRequest::ThemeRemove {
                theme: query.to_owned(),
                fallback,
            };
            match ipc::request(&mut client, request)? {
                ResponseBody::ThemeRemoved(reply) => reply,
                other => return Err(ipc::unexpected(&other)),
            }
        }
        Route::Offline => {
            let mut installer = open(&paths)?;
            let package = installer
                .find(query)
                .map_err(|error| install_error(&error))?;
            let removed = if fallback {
                installer.remove_with_fallback(&package.digest, &DEFAULT_THEME)
            } else {
                installer
                    .remove(&package.digest)
                    .map(|()| Removed::unused(package))
            }
            .map_err(|error| install_error(&error))?;
            let package = removed.package;
            ThemeRemoveReply::new(package.id, package.version, package.digest)
                .with_fallback(removed.moved_profiles, removed.warnings)
        }
    };
    let mut text = format!(
        "removed: {} {} ({})",
        removed.id, removed.version, removed.digest
    );
    let mut data = json!({
        "removed": {
            "id": removed.id,
            "version": removed.version,
            "digest": removed.digest,
        },
        "route": route_name,
    });
    if !removed.moved_profiles.is_empty() {
        text.push_str(&format!(
            "\n  no longer used by: {} (the default theme, or the profile's own, takes its place)",
            removed.moved_profiles.join(", ")
        ));
        data["movedProfiles"] = json!(removed.moved_profiles);
    }
    for warning in &removed.warnings {
        text.push_str(&format!("\n  warning: {warning}"));
    }
    if !removed.warnings.is_empty() {
        data["warnings"] = json!(removed.warnings);
    }
    Ok(Success { text, data })
}

/// `glint theme use ID|default`: activate an installed release (the bundled
/// default theme is installed or repaired first for `default`).
pub fn use_theme(query: &str) -> Result<Success, CliError> {
    let paths = paths()?;
    let route = ipc::route(&paths, true)?;
    let route_name = route.name();
    let reply = match route {
        Route::Daemon(mut client) => {
            let request = GlintRequest::ThemeUse {
                theme: query.to_owned(),
            };
            activation_reply(ipc::request(&mut client, request)?)?
        }
        Route::Offline => {
            let mut installer = open(&paths)?;
            offline_activation(&mut installer, ActivationTarget::Use(query))?
        }
    };
    Ok(activation(&reply, route_name))
}

/// `glint safe-mode`: activate the bundled default theme in the safe-mode
/// profile, installing or repairing it from the embedded archive. Works
/// whatever state the database is in: an unusable one is kept beside a fresh
/// one, and the result says where.
pub fn safe_mode() -> Result<Success, CliError> {
    let paths = paths()?;
    let route = ipc::route(&paths, true)?;
    let route_name = route.name();
    let reply = match route {
        Route::Daemon(mut client) => {
            activation_reply(ipc::request(&mut client, GlintRequest::SafeMode)?)?
        }
        Route::Offline => {
            let mut installer = open_with(&paths, Installer::open_for_safe_mode)?;
            let reply = offline_activation(&mut installer, ActivationTarget::SafeMode)?;
            let mut success = activation(&reply, route_name);
            if let Some(recovery) = installer.storage().recovery() {
                let kept = &installer.startup_recovery().set_aside;
                report_replaced_database(&mut success, recovery, kept);
            }
            return Ok(success);
        }
    };
    Ok(activation(&reply, route_name))
}

/// Say that the state database was replaced, where the old one is, and what
/// did not come along: `kept` holds the package entries this build cannot read.
fn report_replaced_database(success: &mut Success, recovery: &DatabaseRecovery, kept: &[PathBuf]) {
    let kept_as = recovery.quarantined.display().to_string();
    let mut text = format!(
        "\n  The state database could not be used ({}).\n  It was kept as {kept_as} and a new one was started; \
         installed themes are still there.",
        recovery.reason,
    );
    let mut data = json!({
        "reason": recovery.reason,
        "keptAs": kept_as,
    });
    if !kept.is_empty() {
        let kept: Vec<String> = kept.iter().map(|p| p.display().to_string()).collect();
        text.push_str(&format!(
            "\n  Except for what this version cannot read, which was moved, not deleted: {}",
            kept.join(", "),
        ));
        data["keptEntries"] = json!(kept);
    }
    if let Some(settings) = &recovery.interrupted_apply {
        let settings_text = if settings.is_empty() {
            "it had changed no native setting".to_owned()
        } else {
            format!("it may have changed {}", settings.join(", "))
        };
        text.push_str(&format!(
            "\n  A change was interrupted before this, and `glint recover` cannot undo it any more: {settings_text}.",
        ));
        data["interruptedChange"] = json!(settings);
    }
    success.text.push_str(&text);
    success.data["databaseReplaced"] = data;
}

/// `glint recover`: accept the recovery offered for a change that was
/// interrupted (INS-005). Restores the native preferences it had changed as
/// far as possible; what could not be restored is a `rollback-incomplete`
/// error that names it. The active theme is the one from before the change.
pub fn recover() -> Result<Success, CliError> {
    let paths = paths()?;
    let route = ipc::route(&paths, true)?;
    let route_name = route.name();
    let reply = match route {
        Route::Daemon(mut client) => match ipc::request(&mut client, GlintRequest::RecoverApply)? {
            ResponseBody::ApplyRecovered(reply) => reply,
            other => return Err(ipc::unexpected(&other)),
        },
        Route::Offline => {
            let mut installer = open(&paths)?;
            glint_core::offline_recovery(&mut installer).map_err(|(failure, message)| {
                ipc::operation_error(&failure, &message).with_detail("route", "offline")
            })?
        }
    };
    let text = if !reply.recovered {
        "nothing to recover: no change was interrupted".to_owned()
    } else if reply.restored.is_empty() {
        "recovered: the interrupted change was undone; no native setting had been changed"
            .to_owned()
    } else {
        format!(
            "recovered: the interrupted change was undone; restored {}",
            reply.restored.join(", ")
        )
    };
    Ok(Success {
        data: json!({
            "recovered": reply.recovered,
            "restored": reply.restored,
            "active": active_json(reply.active.as_ref()),
            "route": route_name,
        }),
        text,
    })
}

pub fn activation_reply(body: ResponseBody) -> Result<ThemeActivationReply, CliError> {
    match body {
        ResponseBody::ThemeActivated(reply) => Ok(*reply),
        other => Err(ipc::unexpected(&other)),
    }
}

fn offline_activation(
    installer: &mut Installer,
    target: ActivationTarget<'_>,
) -> Result<ThemeActivationReply, CliError> {
    glint_core::offline_activation(installer, target).map_err(|(failure, message)| {
        ipc::operation_error(&failure, &message).with_detail("route", "offline")
    })
}

pub fn activation(reply: &ThemeActivationReply, route: &str) -> Success {
    let package = &reply.package;
    let mut text = format!(
        "{}: {} {} (profile {})",
        if reply.safe_mode {
            "safe mode"
        } else {
            "active"
        },
        package.id,
        package.version,
        reply.active.profile_id,
    );
    text.push_str(if route == "daemon" {
        "\n  Applied by the running Glint core, which presents it now; \
         no native setting was changed."
    } else {
        "\n  Glint state only: surfaces pick it up when the shell runs; \
         no native setting was changed."
    });
    append_notices(&mut text, &reply.capability_notices);
    for warning in &reply.warnings {
        text.push_str(&format!("\n  warning: {warning}"));
    }
    let data = json!({
        "package": package_json(package, Some(&reply.active)),
        "active": active_json(Some(&reply.active)),
        "previous": active_json(reply.previous.as_ref()),
        "safeMode": reply.safe_mode,
        "route": route,
    });
    Success { data, text }
}

// CLI v1 success payloads are closed; notices belong in the human output.
fn append_notices(text: &mut String, notices: &[CapabilityNotice]) {
    for notice in notices {
        text.push_str(&format!(
            "\n  {} ({}): {} ({})",
            notice.id,
            notice.role.as_str(),
            notice.status.as_str(),
            notice.reason
        ));
    }
}

/// The wire form of an installed release (shared by both routes).
pub fn package_info(package: &InstalledPackage) -> PackageInfo {
    PackageInfo::new(
        package.id.clone(),
        package.version.clone(),
        package.digest.clone(),
        package.origin.clone(),
        package.source_kind.clone(),
        package.source_locator.clone(),
        package.archive_size,
        package.installed_at,
        is_bundled(package),
    )
    .with_commit(package.git_commit.clone())
    .with_updated_from(package.updated_from.clone())
}

/// The wire form of the active profile.
fn active_info(active: &ActiveTheme) -> ActiveInfo {
    ActiveInfo::new(
        active.profile_id.clone(),
        active.package_digest.clone(),
        active.revision,
    )
}

fn is_active(package: &PackageInfo, active: Option<&ActiveInfo>) -> bool {
    active.is_some_and(|a| a.digest == package.digest)
}

fn package_json(package: &PackageInfo, active: Option<&ActiveInfo>) -> Value {
    let mut source = json!({
        "kind": package.source_kind,
        "locator": package.source_locator,
    });
    if let Some(commit) = &package.commit {
        source["commit"] = json!(commit);
    }
    json!({
        "id": package.id,
        "version": package.version,
        "digest": package.digest,
        "origin": package.origin,
        "source": source,
        "size": package.size,
        "installedAt": package.installed_at,
        "bundled": package.bundled,
        "active": is_active(package, active),
    })
}

/// `{profile, digest, revision}` or `null`.
fn active_json(active: Option<&ActiveInfo>) -> Value {
    active.map_or(Value::Null, |a| {
        json!({
            "profile": a.profile_id,
            "digest": a.digest,
            "revision": a.revision,
        })
    })
}

/// Strip the library's own `CODE: ` prefix from a display string.
fn message(display: &str, code: &str) -> String {
    display
        .strip_prefix(code)
        .and_then(|rest| rest.strip_prefix(": "))
        .unwrap_or(display)
        .to_owned()
}

/// Map a storage error to a CLI error.
pub fn storage_error(error: &StorageError) -> CliError {
    let code = error.code().as_str();
    let refused = error.category() == ErrorCategory::PermissionDenied;
    CliError::new(ErrorKind::Failure, code, message(&error.to_string(), code))
        .with_detail("storageCode", code)
        .with_failure(refused.then_some(InstallerFailure::PermissionDenied))
}

/// Map an installer error to a CLI error, keeping the most specific code
/// (`GLINT_IDENTITY_*`, `GLINT_PACKAGE_*`, `GLINT_STORAGE_*`) in `code` and
/// the installer code in `details.installCode`.
pub fn install_error(error: &InstallError) -> CliError {
    let install_code = error.code();
    let kind = match install_code {
        InstallCode::Ambiguous | InstallCode::ExportDestinationInvalid => ErrorKind::Usage,
        _ => ErrorKind::Failure,
    };
    let display = error.to_string();
    let mut cli = CliError::new(
        kind,
        install_code.as_str(),
        message(&display, install_code.as_str()),
    )
    .with_detail("installCode", install_code.as_str())
    .with_detail("route", "offline");
    if let Some(outcome) = error.identity_outcome() {
        cli.code = outcome.code().to_owned();
        cli = cli.with_detail("identityCode", outcome.code());
    }
    if let Some(package) = error.package_error() {
        cli.code = package.code().as_str().to_owned();
        cli = cli.with_detail("packageCode", package.code().as_str());
    }
    if let Some(storage) = error.storage_error() {
        cli.code = storage.code().as_str().to_owned();
        cli = cli.with_detail("storageCode", storage.code().as_str());
    }
    match error {
        InstallError::Ambiguous { candidates, .. } => {
            cli = cli.with_detail("candidates", candidates.clone());
        }
        InstallError::InUse { profiles, .. } => {
            cli = cli.with_detail("profiles", profiles.clone());
        }
        InstallError::NotRemoved { moved_profiles, .. } => {
            cli = cli.with_detail("movedProfiles", moved_profiles.clone());
        }
        _ => {}
    }
    cli.with_failure(error.failure())
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::PathBuf;

    use glint_installer::InstallError;

    use super::install_error;
    use crate::error::ErrorKind;

    #[test]
    fn installer_errors_map_to_exit_code_kinds() {
        let cases = [
            (InstallError::NotInstalled("x".into()), ErrorKind::NotFound),
            (
                InstallError::Ambiguous {
                    query: "x".into(),
                    candidates: vec!["x@1.0.0".into(), "x@2.0.0".into()],
                },
                ErrorKind::Usage,
            ),
            (
                InstallError::InUse {
                    digest: "d".into(),
                    profiles: vec!["default".into()],
                },
                ErrorKind::DependencyConflict,
            ),
            (
                InstallError::Io {
                    context: "read",
                    path: PathBuf::from("x"),
                    source: io::Error::from(io::ErrorKind::PermissionDenied),
                },
                ErrorKind::PermissionDenied,
            ),
            (
                InstallError::ReservedId("official.default".into()),
                ErrorKind::DependencyConflict,
            ),
            (
                InstallError::StoreCorrupt {
                    digest: "d".into(),
                    reason: "x",
                },
                ErrorKind::HashMismatch,
            ),
            (InstallError::Busy("lock".into()), ErrorKind::Failure),
        ];
        for (error, kind) in cases {
            let cli = install_error(&error);
            assert_eq!(cli.kind, kind, "{error}");
            assert!(cli.code.starts_with("GLINT_"), "{}", cli.code);
            assert!(!cli.message.starts_with("GLINT_"), "{}", cli.message);
        }
        let ambiguous = install_error(&InstallError::Ambiguous {
            query: "x".into(),
            candidates: vec!["x@1.0.0".into()],
        });
        assert_eq!(ambiguous.code, "GLINT_INSTALL_AMBIGUOUS");
        assert_eq!(ambiguous.details["candidates"][0], "x@1.0.0");
    }
}
