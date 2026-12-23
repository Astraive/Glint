//! Command handlers. Each is thin wiring onto the library crates.

mod chooser;
mod doctor;
mod permissions;
mod profile;
mod registry;
mod theme;

use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use glint_installer::InstallerFailure;
use glint_package::{IntegrityStatus, PackageError, default_staging_root};
use glint_schema::Platform;
use glint_sources::{
    LocalSource, PackageSource, ParseOptions, SourceError, SourceUrlError, SourceUrlErrorCode,
    ThemeSource, parse_theme_source_with,
};
use serde_json::{Value, json};

use crate::cli::{Action, COMMANDS, Command, GROUPS, Invocation, Status};
use crate::error::{CliError, ErrorKind, codes};
use crate::output::Success;

/// Whether the process is attached to an interactive terminal.
#[derive(Debug, Clone, Copy)]
pub struct Terminal {
    /// stdin and stdout are both terminals.
    pub interactive: bool,
}

/// Execute a parsed action.
pub fn execute(action: Action, json: bool, terminal: Terminal) -> Result<Success, CliError> {
    match action {
        Action::Help(topic) => Ok(help(&topic)),
        Action::Version => Ok(version()),
        Action::Run(invocation) => run(&invocation, json, terminal),
    }
}

fn run(invocation: &Invocation, json: bool, terminal: Terminal) -> Result<Success, CliError> {
    let mut success = dispatch(invocation, json, terminal)?;
    // `data.route` says it in JSON; a person is told too (CLI-006).
    if success.data["route"] == "offline" {
        success
            .text
            .push_str("\n  No Glint core is running: this used the store directly.");
    }
    Ok(success)
}

fn dispatch(invocation: &Invocation, json: bool, terminal: Terminal) -> Result<Success, CliError> {
    let command = invocation.command;
    match command.path {
        ["version"] => Ok(version()),
        ["theme", "validate"] => {
            let path = invocation.args.first().map_or(".", String::as_str);
            theme_validate(path)
        }
        ["theme", "import"] => theme::import(&invocation.args[0]),
        ["theme", "list"] => theme::list(),
        ["theme", "export"] => theme::export(&invocation.args[0], invocation.option("output")),
        ["theme", "remove"] => theme::remove(&invocation.args[0], invocation.flag("fallback")),
        ["theme", "use"] => theme::use_theme(&invocation.args[0]),
        ["theme", "info"] => permissions::info(&invocation.args[0]),
        ["theme", "revert"] => profile::revert(),
        ["permissions", "list"] => permissions::list(),
        ["permissions", "revoke"] => permissions::revoke(
            &invocation.args[0],
            &invocation.args[1],
            invocation.option("profile"),
        ),
        ["profile", "list"] => profile::list(),
        ["profile", "create"] => profile::create(&invocation.args[0], invocation.option("theme")),
        ["profile", "set-surface"] => profile::set_surface(
            &invocation.args[0],
            &invocation.args[1],
            invocation.args.get(2).map(String::as_str),
            invocation.flag("clear"),
        ),
        ["profile", "use"] => profile::use_profile(&invocation.args[0]),
        ["profile", "export"] => profile::export(invocation, json, terminal),
        ["theme", "browse"] => match invocation.option("preview") {
            Some(theme) => registry::preview(theme, invocation.option("registry")),
            None => registry::browse(None, invocation.option("registry")),
        },
        ["theme", "search"] => {
            registry::browse(Some(&invocation.args[0]), invocation.option("registry"))
        }
        ["theme", "install"] => registry::install(&invocation.args[0], invocation.option("sha256")),
        ["registry", "list"] => registry::list(),
        ["registry", "add"] => registry::add(&invocation.args[0], &invocation.args[1]),
        ["registry", "sync"] => registry::sync(invocation.args.first().map(String::as_str)),
        ["safe-mode"] => theme::safe_mode(),
        ["recover"] => theme::recover(),
        ["doctor"] => doctor::doctor(invocation, json, terminal),
        ["status"] => doctor::status(invocation, json, terminal),
        // The bare `theme` command is the interactive chooser: terminals
        // only, never in JSON mode.
        ["theme"] if json || !terminal.interactive => Err(CliError::new(
            ErrorKind::Usage,
            codes::MISSING_SUBCOMMAND,
            "`theme` needs a subcommand: the interactive chooser runs only on a terminal \
             and never with --json; see `glint theme --help`",
        )),
        ["theme"] => chooser::choose(invocation.flag("lines")),
        _ => Err(not_implemented(command)),
    }
}

/// The typed error for a recognised command that does nothing yet.
pub fn not_implemented(command: &Command) -> CliError {
    let ticket = match command.status {
        Status::Planned(ticket) => ticket,
        Status::Implemented => None,
    };
    let planned = ticket.map_or_else(|| "a later ticket".to_owned(), str::to_owned);
    CliError::new(
        ErrorKind::Unsupported,
        codes::NOT_IMPLEMENTED,
        format!(
            "`glint {}` is not implemented yet (planned in {planned}); nothing was changed",
            command.name()
        ),
    )
    .with_detail("plannedIn", ticket.map_or(Value::Null, Value::from))
}

fn version() -> Success {
    let version = env!("CARGO_PKG_VERSION");
    Success {
        data: json!({ "version": version }),
        text: format!("glint {version}"),
    }
}

fn status_label(status: Status) -> &'static str {
    match status {
        Status::Implemented => "implemented",
        Status::Planned(_) => "not-implemented",
    }
}

fn help(topic: &[String]) -> Success {
    let selected: Vec<&Command> = COMMANDS
        .iter()
        .filter(|c| {
            c.path
                .iter()
                .copied()
                .take(topic.len())
                .eq(topic.iter().map(String::as_str))
        })
        .collect();
    let exact = selected
        .iter()
        .find(|c| c.path.len() == topic.len() && !topic.is_empty());

    let mut text = String::new();
    match (topic.first(), exact) {
        (_, Some(command))
            if command.path.len() > 1 || !GROUPS.iter().any(|(g, _)| *g == command.path[0]) =>
        {
            text.push_str(&format!(
                "usage: {}\n\n{}\n",
                command.usage(),
                command.summary
            ));
            if let Status::Planned(ticket) = command.status {
                text.push_str(&format!(
                    "\nNot implemented yet (planned in {}).\n",
                    ticket.unwrap_or("a later ticket")
                ));
            }
        }
        (None, _) => {
            text.push_str(
                "usage: glint [--json] [--require-core] <command> [args]\n       glint --version | --help\n\n\
                 Commands and flags are proposed until documented as stable.\n\
                 `--json` prints one JSON document on stdout (schema version 1).\n\
                 `--require-core` fails (exit 6) instead of using the store directly when no \
                 Glint core runs.\n\n",
            );
            push_command_list(&mut text, &selected);
            text.push_str("\nExit codes:\n  0  ok\n");
            for kind in ErrorKind::ALL {
                text.push_str(&format!("  {}  {}\n", kind.exit_code(), kind.as_str()));
            }
        }
        (Some(group), _) => {
            let summary = GROUPS
                .iter()
                .find(|(g, _)| g == group)
                .map_or("", |(_, s)| *s);
            text.push_str(&format!(
                "usage: glint {group} <command> [args]\n\n{summary}\n\n"
            ));
            push_command_list(&mut text, &selected);
        }
    }

    let commands: Vec<Value> = selected
        .iter()
        .map(|c| {
            json!({
                "name": c.name(),
                "usage": c.usage(),
                "summary": c.summary,
                "status": status_label(c.status),
                "plannedIn": match c.status {
                    Status::Planned(ticket) => ticket.map_or(Value::Null, Value::from),
                    Status::Implemented => Value::Null,
                },
            })
        })
        .collect();
    let exit_codes: Vec<Value> = std::iter::once(json!({ "code": 0, "kind": "ok" }))
        .chain(
            ErrorKind::ALL
                .iter()
                .map(|k| json!({ "code": k.exit_code(), "kind": k.as_str() })),
        )
        .collect();
    Success {
        data: json!({
            "topic": topic.join(" "),
            "commands": commands,
            "exitCodes": exit_codes,
        }),
        text,
    }
}

fn push_command_list(text: &mut String, commands: &[&Command]) {
    let width = commands.iter().map(|c| c.name().len()).max().unwrap_or(0);
    for command in commands {
        let marker = match command.status {
            Status::Implemented => "",
            Status::Planned(_) => "  [not implemented]",
        };
        text.push_str(&format!(
            "  {:width$}  {}{marker}\n",
            command.name(),
            command.summary
        ));
    }
}

fn platform_name(platform: Platform) -> &'static str {
    match platform {
        Platform::Windows => "windows",
        Platform::Linux => "linux",
        Platform::Macos => "macos",
        _ => "unknown",
    }
}

/// The local theme that the argument `input` names, read with the theme source
/// grammar (SRC-002): `~/` is the home directory, and URLs, SSH forms and
/// network paths are refused before anything is opened, so a pasted source is
/// never mistaken for a file. Any other text is a path, as in every shell
/// command; a name without `./` in front needs no prefix here, because
/// registry names have their own command.
///
/// # Errors
///
/// Exit 2 with the `GLINT_SOURCE_URL_*` code for a refused form, exit 3 for a
/// remote source, which `glint theme install` fetches.
fn local_source(input: &str) -> Result<ThemeSource, CliError> {
    let mut options = ParseOptions::new();
    if let Some(home) = std::env::home_dir().filter(|home| home.is_absolute()) {
        options = options.with_home_dir(home);
    }
    let path = match parse_theme_source_with(input, &options) {
        Ok(ThemeSource::LocalArchive { path } | ThemeSource::LocalDirectory { path }) => path,
        Ok(ThemeSource::Registry { .. }) => PathBuf::from(input),
        Ok(remote) => {
            return Err(source_error(&SourceError::Unsupported {
                kind: remote.kind(),
                note: "`glint theme install` downloads themes",
            }));
        }
        Err(error) => {
            let plain_name = matches!(
                error.code(),
                SourceUrlErrorCode::AmbiguousSource
                    | SourceUrlErrorCode::InvalidRegistryName
                    | SourceUrlErrorCode::InvalidVersion
                    | SourceUrlErrorCode::OptionLike
                    | SourceUrlErrorCode::SurroundingWhitespace
            );
            // Opening a network path is already the harm.
            let exists = error.code() != SourceUrlErrorCode::NetworkPath
                && fs::symlink_metadata(input).is_ok();
            if !plain_name && !exists {
                return Err(source_url_error(&error));
            }
            PathBuf::from(input)
        }
    };
    Ok(local_path(&path))
}

/// The theme at `path`: a directory or an archive.
fn local_path(path: &Path) -> ThemeSource {
    let path = path.to_path_buf();
    if path.is_dir() {
        ThemeSource::LocalDirectory { path }
    } else {
        ThemeSource::LocalArchive { path }
    }
}

/// Exit 2 for a source string that is refused.
fn source_url_error(error: &SourceUrlError) -> CliError {
    let code = error.code().as_str();
    let display = error.to_string();
    let message = display
        .strip_prefix(code)
        .and_then(|rest| rest.strip_prefix(": "))
        .unwrap_or(&display);
    CliError::new(ErrorKind::Usage, code, message)
}

/// `glint theme validate [PATH]`: stage a theme directory or `.glint`
/// archive through the same `glint-sources` / `glint-package` pipeline the
/// installer uses, then discard the staging copy.
fn theme_validate(input: &str) -> Result<Success, CliError> {
    let source = local_source(input)?;
    let staging_root = default_staging_root();
    fs::create_dir_all(&staging_root).map_err(|error| {
        io_error(&error, "create the staging directory")
            .with_detail("path", staging_root.display().to_string())
    })?;
    let staged = LocalSource::new()
        .stage(&source, &staging_root)
        .map_err(|error| source_error(&error))?;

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
        "checked": ["archive-structure", "file-integrity", "manifest-schema", "capability-ids", "surface-definitions", "referenced-files", "design-tokens", "surface-entrypoints", "executable-content", "remote-references", "active-content"],
        "notChecked": ["publisher", "host-version-compatibility", "surface-build-output", "forbidden-apis"],
    });
    let text = format!(
        "valid: {} {} ({})\n  source   {} {}\n  sha256   {}\n  files    {} ({} bytes uncompressed)\n  \
         signing  unsigned: nothing says who published it{}\n\
         Checked package structure, manifest and design tokens only; host compatibility and build output \
         checks are planned in CRT-003.",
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
    Ok(Success { data, text })
}

/// Ask `question` on the terminal; only a yes counts. `--json` and a call
/// without a terminal cannot ask, so there `needs_yes` says what `--yes` would
/// confirm.
fn confirm(
    question: &str,
    needs_yes: &str,
    json: bool,
    terminal: Terminal,
) -> Result<bool, CliError> {
    if json || !terminal.interactive {
        return Err(CliError::new(
            ErrorKind::Usage,
            codes::CONFIRMATION_REQUIRED,
            format!(
                "{needs_yes}; confirm with `--yes` (required with --json or without a terminal)"
            ),
        ));
    }
    let mut stderr = io::stderr();
    let _ = write!(stderr, "{question} [y/N] ");
    let _ = stderr.flush();
    let mut answer = String::new();
    io::stdin()
        .lock()
        .read_line(&mut answer)
        .map_err(|error| io_error(&error, "read the confirmation"))?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes" | "YES" | "Yes"))
}

fn io_error(error: &io::Error, what: &str) -> CliError {
    CliError::new(
        ErrorKind::Failure,
        codes::IO,
        format!("could not {what}: {error}"),
    )
    .with_failure(InstallerFailure::of_io(error))
}

/// Map a `glint-sources` error to a CLI error, keeping the most specific
/// underlying code and the whole code chain in `details`.
pub fn source_error(error: &SourceError) -> CliError {
    let source_code = error.code();
    let mut code = source_code.as_str().to_owned();
    let mut cli_error_details = vec![("sourceCode", Value::from(source_code.as_str()))];
    if let Some(package) = error.package_error() {
        code = package.code().as_str().to_owned();
        cli_error_details.push(("packageCode", Value::from(code.clone())));
        if let Some(manifest) = package.manifest_error() {
            code = manifest.code().as_str().to_owned();
            cli_error_details.push(("manifestCode", Value::from(code.clone())));
            cli_error_details.push(("pointer", Value::from(manifest.pointer())));
        }
        if let Some(surface) = package.surface_error() {
            code = surface.code().as_str().to_owned();
            cli_error_details.push(("surfaceCode", Value::from(code.clone())));
            cli_error_details.push(("pointer", Value::from(surface.pointer())));
        }
        if let PackageError::InvalidIntegrity(integrity) = package {
            cli_error_details.push(("pointer", Value::from(integrity.pointer())));
        }
        if let [first, ..] = package.token_errors() {
            code = first.code().as_str().to_owned();
            cli_error_details.push(("tokenCode", Value::from(code.clone())));
            cli_error_details.push(("pointer", Value::from(first.pointer())));
            let problems = package.token_errors().iter().map(|problem| {
                json!({
                    "code": problem.code().as_str(),
                    "pointer": problem.pointer(),
                    "message": problem.message(),
                })
            });
            cli_error_details.push(("tokenProblems", problems.collect()));
        }
    }
    // The library display starts with its own code; the CLI shows codes
    // separately, so drop that prefix from the message.
    let display = error.to_string();
    let message = display
        .strip_prefix(source_code.as_str())
        .and_then(|rest| rest.strip_prefix(": "))
        .unwrap_or(&display);
    let mut cli_error = CliError::new(ErrorKind::Failure, &code, message);
    for (key, value) in cli_error_details {
        cli_error = cli_error.with_detail(key, value);
    }
    cli_error.with_failure(InstallerFailure::of_source(error))
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::path::PathBuf;

    use glint_sources::{SourceError, SourceKind};

    use super::{PackageError, Terminal, execute, local_source, source_error};
    use crate::cli::{Action, parse};
    use crate::error::{ErrorKind, codes};

    fn exec(
        line: &str,
        interactive: bool,
    ) -> Result<crate::output::Success, crate::error::CliError> {
        let args: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        let parsed = parse(&args);
        execute(
            parsed.action.unwrap(),
            parsed.json,
            Terminal { interactive },
        )
    }

    #[test]
    fn every_failure_class_has_a_source() {
        let cases = [
            (
                SourceError::NotFound(PathBuf::from("x")),
                ErrorKind::NotFound,
            ),
            (
                SourceError::PermissionDenied(PathBuf::from("x")),
                ErrorKind::PermissionDenied,
            ),
            (
                SourceError::Unsupported {
                    kind: SourceKind::Git,
                    note: "test",
                },
                ErrorKind::Unsupported,
            ),
            (
                SourceError::PackageRejected(PackageError::NotZip),
                ErrorKind::InvalidPackage,
            ),
            (
                SourceError::PackageRejected(PackageError::Io {
                    context: "read",
                    source: io::Error::from(io::ErrorKind::PermissionDenied),
                }),
                ErrorKind::PermissionDenied,
            ),
            (
                SourceError::PackageRejected(PackageError::Io {
                    context: "copy",
                    source: io::Error::from(io::ErrorKind::StorageFull),
                }),
                ErrorKind::FilesystemFull,
            ),
            (
                SourceError::PackageRejected(PackageError::MissingManifest),
                ErrorKind::InvalidManifest,
            ),
            (
                SourceError::Io {
                    context: "read",
                    source: io::Error::other("disk"),
                },
                ErrorKind::Failure,
            ),
        ];
        for (error, kind) in cases {
            assert_eq!(source_error(&error).kind, kind, "{error}");
        }
        let not_zip = source_error(&SourceError::PackageRejected(PackageError::NotZip));
        assert_eq!(not_zip.code, "GLINT_PACKAGE_NOT_ZIP");
        assert_eq!(
            not_zip.details["sourceCode"],
            "GLINT_SOURCE_PACKAGE_REJECTED"
        );
    }

    #[test]
    fn path_arguments_follow_the_source_grammar() {
        let path = |input: &str| {
            local_source(input)
                .unwrap()
                .local_path()
                .unwrap()
                .to_path_buf()
        };
        // Plain names need no `./`, and a missing one is reported as missing.
        for input in [
            "./a.glint",
            "a.glint",
            "themes/a",
            "a/b/c.glint",
            ".",
            "-a.glint",
        ] {
            assert_eq!(path(input), PathBuf::from(input));
        }
        let home = std::env::home_dir().unwrap();
        assert_eq!(path("~/a.glint"), home.join("a.glint"));

        let refused = [
            ("file:///etc/passwd", "GLINT_SOURCE_URL_DISALLOWED_SCHEME"),
            ("javascript:alert(1)", "GLINT_SOURCE_URL_DISALLOWED_SCHEME"),
            ("ext::sh -c id", "GLINT_SOURCE_URL_DISALLOWED_SCHEME"),
            ("git@github.com:a/b.git", "GLINT_SOURCE_URL_SSH_SHORTHAND"),
            (
                "https://u:t@x.example/a.git",
                "GLINT_SOURCE_URL_CREDENTIALS",
            ),
            (r"\\server\share\a.glint", "GLINT_SOURCE_URL_NETWORK_PATH"),
            ("//server/share/a.glint", "GLINT_SOURCE_URL_NETWORK_PATH"),
            ("~//etc/a.glint", "GLINT_SOURCE_URL_INVALID_LOCAL_PATH"),
            ("", "GLINT_SOURCE_URL_EMPTY"),
        ];
        for (input, code) in refused {
            let error = local_source(input).unwrap_err();
            assert_eq!((error.kind, error.code.as_str()), (ErrorKind::Usage, code));
            assert!(!error.message.contains(code), "{}", error.message);
        }
        for input in ["https://x.example/a.git", "https://x.example/a.glint"] {
            let error = local_source(input).unwrap_err();
            assert_eq!(error.kind, ErrorKind::Unsupported, "{input}");
            assert_eq!(error.code, "GLINT_SOURCE_UNSUPPORTED");
        }
    }

    #[test]
    fn interactive_chooser_only_on_a_terminal() {
        let error = exec("theme", false).unwrap_err();
        assert_eq!(
            (error.kind, error.code.as_str()),
            (ErrorKind::Usage, codes::MISSING_SUBCOMMAND)
        );
        // `tests/theme_chooser.rs` runs it on one.
        let error = exec("theme --json", true).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Usage);
    }

    #[test]
    fn unimplemented_commands_never_succeed() {
        for command in crate::cli::COMMANDS {
            if matches!(command.status, crate::cli::Status::Implemented) {
                continue;
            }
            let mut line = command.name();
            for arg in command.args.iter().filter(|a| a.required) {
                line.push_str(&format!(" {}", arg.name.to_lowercase()));
            }
            let error = exec(&line, true).unwrap_err();
            assert_eq!(error.kind, ErrorKind::Unsupported, "{line}");
            assert_eq!(error.code, codes::NOT_IMPLEMENTED, "{line}");
        }
    }

    #[test]
    fn help_is_a_success() {
        assert!(matches!(parse(&[]).action, Ok(Action::Help(_))));
        let success = exec("--help", false).unwrap();
        assert!(success.text.contains("theme validate"));
        assert_eq!(success.data["exitCodes"][4]["kind"], "invalid-package");
    }
}
