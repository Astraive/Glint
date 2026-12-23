//! `glint doctor` and `glint status` (CLI-003): the shared diagnostics
//! (`glint-diagnostics`) with the CLI's confirmation for sensitive values and
//! the support bundle file.

use std::fs;
use std::io::{self, BufRead, Write};
use std::path::Path;

use glint_diagnostics::{Findings, support_bundle};
use glint_storage::GlintPaths;
use serde_json::{Value, json};

use super::Terminal;
use crate::cli::Invocation;
use crate::error::{CliError, ErrorKind, codes};
use crate::ipc;
use crate::output::Success;

/// Decide whether sensitive values may be shown. `--include-sensitive`
/// needs confirmation: `--yes`, or an answer on an interactive terminal.
fn include_sensitive(
    invocation: &Invocation,
    json: bool,
    terminal: Terminal,
) -> Result<bool, CliError> {
    let wanted = invocation.flag("include-sensitive");
    let confirmed = invocation.flag("yes");
    if !wanted {
        if confirmed {
            return Err(CliError::usage(
                "`--yes` only confirms `--include-sensitive`",
            ));
        }
        return Ok(false);
    }
    if confirmed {
        return Ok(true);
    }
    if json || !terminal.interactive {
        return Err(CliError::new(
            ErrorKind::Usage,
            codes::CONFIRMATION_REQUIRED,
            "`--include-sensitive` shows your user name, home and Glint paths and the \
             computer name; confirm with `--yes` (required with --json or without a terminal)",
        ));
    }
    let mut stderr = io::stderr();
    let _ = write!(
        stderr,
        "Include your user name, home and Glint paths and the computer name in the output? [y/N] "
    );
    let _ = stderr.flush();
    let mut answer = String::new();
    io::stdin()
        .lock()
        .read_line(&mut answer)
        .map_err(|error| super::io_error(&error, "read the confirmation"))?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes" | "YES" | "Yes"))
}

/// `glint doctor [-o PATH] [--include-sensitive [--yes]]`.
pub fn doctor(
    invocation: &Invocation,
    json: bool,
    terminal: Terminal,
) -> Result<Success, CliError> {
    let sensitive = include_sensitive(invocation, json, terminal)?;
    let resolved = GlintPaths::resolve();
    // Read once and only to connect: neither value is ever printed.
    let wayland = glint_linux::wayland::registry_globals(
        std::env::var_os("WAYLAND_DISPLAY").as_deref(),
        std::env::var_os("XDG_RUNTIME_DIR").as_deref(),
    )
    .map(|globals| {
        globals.map(|globals| {
            globals
                .into_iter()
                .map(|global| (global.interface, global.version))
                .collect()
        })
    });
    let findings = glint_diagnostics::doctor(
        resolved.as_ref(),
        ipc::client_options(false),
        wayland.as_ref(),
        sensitive,
    );
    write_bundle(invocation, findings, sensitive)
}

fn success((data, text): (Value, String)) -> Success {
    Success { data, text }
}

/// Finish the report and, with `-o PATH`, also write it as a support
/// bundle. The shared file is always redacted, even on confirmed sensitive stdout.
fn write_bundle(
    invocation: &Invocation,
    mut findings: Findings,
    sensitive: bool,
) -> Result<Success, CliError> {
    let Some(output) = invocation.option("output") else {
        findings.data["bundle"] = Value::Null;
        return Ok(success(findings.finish()));
    };
    let path = Path::new(output);
    findings.data["bundle"] = json!({ "path": path.display().to_string() });
    let redactor = findings.redactor().clone();
    // Only stdout inherits sensitive consent. Both views use the same snapshot.
    let mut success = success(findings.finish());
    let shown = if sensitive {
        output.to_owned()
    } else {
        redactor.text(output)
    };
    fs::write(path, support_bundle(&success.data, &redactor)).map_err(|error| {
        super::io_error(&error, "write the support bundle").with_detail("path", shown.clone())
    })?;
    success
        .text
        .push_str(&format!("\nSupport bundle written to {shown} (redacted)."));
    Ok(success)
}

/// `glint status [--include-sensitive [--yes]]`: the core, the active and
/// presented theme and the installed count.
pub fn status(
    invocation: &Invocation,
    json: bool,
    terminal: Terminal,
) -> Result<Success, CliError> {
    let sensitive = include_sensitive(invocation, json, terminal)?;
    let paths = super::theme::paths().map_err(|mut error| {
        if !sensitive {
            // No resolved roots yet: do not echo arbitrary failing path metadata.
            // Keep the storage code, failure kind, details.storageCode and exit code.
            error.message = "Glint's directories cannot be resolved; check the configured paths (GLINT_HOME must be absolute)".to_owned();
        }
        error
    })?;
    let findings = glint_diagnostics::status(&paths, ipc::client_options(false), sensitive);
    Ok(success(findings.finish()))
}
