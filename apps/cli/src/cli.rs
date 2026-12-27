//! The proposed command tree and a small, dependency-free argument parser.
//!
//! Command and flag names follow `docs/plan/06-engineering/cli-and-developer-experience.md`
//! and stay *proposed* until documented as stable. Every command in the tree
//! parses its arguments, so a malformed call is a usage error (exit 2) even
//! when the command itself is not implemented yet (exit 3).

use std::ffi::OsStr;

use crate::error::{CliError, ErrorKind, codes};

/// Whether a command does real work yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Implemented in this binary.
    Implemented,
    /// Recognised but not implemented; the ticket that owns it, if one is
    /// scheduled.
    #[expect(dead_code, reason = "every command does its work now")]
    Planned(Option<&'static str>),
}

/// One positional argument.
#[derive(Debug)]
pub struct Arg {
    /// Placeholder shown in usage, e.g. `PATH`.
    pub name: &'static str,
    /// Whether the argument must be given.
    pub required: bool,
}

/// One option that takes a value, e.g. `-o PATH`.
#[derive(Debug)]
pub struct Opt {
    /// Long name without dashes.
    pub long: &'static str,
    /// Optional one-letter alias.
    pub short: Option<char>,
    /// Placeholder for the value.
    pub value: &'static str,
}

/// One boolean flag, e.g. `--include-sensitive`.
#[derive(Debug)]
pub struct Flag {
    /// Long name without dashes.
    pub long: &'static str,
}

/// One command (a leaf of the tree).
#[derive(Debug)]
pub struct Command {
    /// Words that select the command, e.g. `["theme", "export"]`.
    pub path: &'static [&'static str],
    /// One-line description.
    pub summary: &'static str,
    /// Positional arguments, required ones first.
    pub args: &'static [Arg],
    /// Options that take a value.
    pub options: &'static [Opt],
    /// Boolean flags.
    pub flags: &'static [Flag],
    /// Implementation status.
    pub status: Status,
}

impl Command {
    /// The command words joined by spaces, e.g. `theme export`.
    pub fn name(&self) -> String {
        self.path.join(" ")
    }

    /// One-line usage, e.g. `glint theme export ID [-o PATH]`.
    pub fn usage(&self) -> String {
        let mut out = format!("glint {}", self.name());
        for opt in self.options {
            let flag = match opt.short {
                Some(short) => format!("-{short}"),
                None => format!("--{}", opt.long),
            };
            out.push_str(&format!(" [{flag} {}]", opt.value));
        }
        for flag in self.flags {
            out.push_str(&format!(" [--{}]", flag.long));
        }
        for arg in self.args {
            if arg.required {
                out.push_str(&format!(" {}", arg.name));
            } else {
                out.push_str(&format!(" [{}]", arg.name));
            }
        }
        out
    }
}

/// Command groups: words that only prefix other commands. `theme` is also a
/// command of its own (the interactive chooser).
pub const GROUPS: &[(&str, &str)] = &[
    (
        "theme",
        "Browse, install and manage themes; create and package them",
    ),
    ("profile", "Create, compose, list and switch theme profiles"),
    ("registry", "Manage theme registries"),
    ("permissions", "See and take back what themes may do"),
];

const ID: Arg = Arg {
    name: "ID",
    required: true,
};
const OPTIONAL_PATH: Arg = Arg {
    name: "PATH",
    required: false,
};
const OPTIONAL_THEME: Arg = Arg {
    name: "THEME",
    required: false,
};
const OUTPUT: Opt = Opt {
    long: "output",
    short: Some('o'),
    value: "PATH",
};
const PLATFORM: Opt = Opt {
    long: "platform",
    short: None,
    value: "PLATFORM",
};
const MONITORS: Opt = Opt {
    long: "monitors",
    short: None,
    value: "MONITORS",
};

const REGISTRY: Opt = Opt {
    long: "registry",
    short: None,
    value: "NAME",
};

/// `--include-sensitive` and its confirmation `--yes` (CLI-003).
const SENSITIVE_FLAGS: &[Flag] = &[
    Flag {
        long: "include-sensitive",
    },
    Flag { long: "yes" },
];

/// The whole proposed command tree.
pub const COMMANDS: &[Command] = &[
    Command {
        path: &["version"],
        summary: "Print the Glint version",
        args: &[],
        options: &[],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["doctor"],
        summary: "Diagnose the installation (redacted by default)",
        args: &[],
        options: &[OUTPUT],
        flags: SENSITIVE_FLAGS,
        status: Status::Implemented,
    },
    Command {
        path: &["status"],
        summary: "Show daemon, shell and active theme state",
        args: &[],
        options: &[],
        flags: SENSITIVE_FLAGS,
        status: Status::Implemented,
    },
    Command {
        path: &["safe-mode"],
        summary: "Activate the bundled default theme in the safe-mode profile",
        args: &[],
        options: &[],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["recover"],
        summary: "Undo a theme change that was interrupted by a crash",
        args: &[],
        options: &[],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["theme"],
        summary: "Choose a theme with the keyboard (terminal only)",
        args: &[],
        options: &[],
        flags: &[Flag { long: "lines" }],
        status: Status::Implemented,
    },
    Command {
        path: &["theme", "browse"],
        summary: "List the themes the registries offer",
        args: &[],
        options: &[
            REGISTRY,
            Opt {
                long: "preview",
                short: None,
                value: "THEME",
            },
        ],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["theme", "search"],
        summary: "Search the themes the registries offer",
        args: &[Arg {
            name: "QUERY",
            required: true,
        }],
        options: &[REGISTRY],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["theme", "info"],
        summary: "Show a theme's metadata, permissions and support",
        args: &[ID],
        options: &[],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["theme", "install"],
        summary: "Install a theme from a registry or an https link",
        args: &[Arg {
            name: "SOURCE",
            required: true,
        }],
        options: &[Opt {
            long: "sha256",
            short: None,
            value: "DIGEST",
        }],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["theme", "import"],
        summary: "Import a local .glint package",
        args: &[Arg {
            name: "PATH",
            required: true,
        }],
        options: &[],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["theme", "use"],
        summary: "Activate an installed theme (`default`: the bundled theme)",
        args: &[ID],
        options: &[],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["theme", "list"],
        summary: "List installed themes",
        args: &[],
        options: &[],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["theme", "update"],
        summary: "Update an installed theme from its source, look for updates, or go back",
        args: &[OPTIONAL_THEME],
        options: &[Opt {
            long: "allow",
            short: None,
            value: "PERMISSION[,PERMISSION]",
        }],
        flags: &[
            Flag { long: "check" },
            Flag { long: "undo" },
            Flag { long: "yes" },
        ],
        status: Status::Implemented,
    },
    Command {
        path: &["theme", "export"],
        summary: "Export an installed theme as a .glint package",
        args: &[ID],
        options: &[OUTPUT],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["theme", "remove"],
        summary: "Remove an installed theme",
        args: &[ID],
        options: &[],
        flags: &[Flag { long: "fallback" }],
        status: Status::Implemented,
    },
    Command {
        path: &["theme", "revert"],
        summary: "Return to the previously active theme",
        args: &[],
        options: &[],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["theme", "create"],
        summary: "Scaffold a new theme",
        args: &[Arg {
            name: "NAME",
            required: true,
        }],
        options: &[Opt {
            long: "template",
            short: None,
            value: "TEMPLATE",
        }],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["theme", "dev"],
        summary: "Preview a theme folder and load what changes again",
        args: &[OPTIONAL_PATH],
        options: &[PLATFORM, MONITORS],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["theme", "preview"],
        summary: "Show a theme on a simulated desktop of any platform",
        args: &[OPTIONAL_PATH],
        options: &[
            PLATFORM,
            MONITORS,
            Opt {
                long: "compare",
                short: None,
                value: "PATH",
            },
        ],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["theme", "build"],
        summary: "Build per-surface entrypoints",
        args: &[OPTIONAL_PATH],
        options: &[],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["theme", "validate"],
        summary: "Validate a theme directory or .glint package (default: .)",
        args: &[OPTIONAL_PATH],
        options: &[],
        flags: &[Flag { long: "strict" }],
        status: Status::Implemented,
    },
    Command {
        path: &["theme", "pack"],
        summary: "Pack a theme directory into a .glint package",
        args: &[OPTIONAL_PATH],
        options: &[OUTPUT],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["profile", "list"],
        summary: "List theme profiles and what each one is made of",
        args: &[],
        options: &[],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["profile", "create"],
        summary: "Create a profile from an installed theme, without activating it",
        args: &[ID],
        options: &[Opt {
            long: "theme",
            short: None,
            value: "THEME",
        }],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["profile", "set-surface"],
        summary: "Take one surface of a profile from another installed theme",
        args: &[
            ID,
            Arg {
                name: "SURFACE",
                required: true,
            },
            OPTIONAL_THEME,
        ],
        options: &[],
        flags: &[Flag { long: "clear" }],
        status: Status::Implemented,
    },
    Command {
        path: &["profile", "use"],
        summary: "Activate a theme profile",
        args: &[ID],
        options: &[],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["profile", "export"],
        summary: "Write a profile to a .glint package for somebody else",
        args: &[ID],
        options: &[OUTPUT],
        flags: &[
            Flag {
                long: "embed-themes",
            },
            Flag { long: "yes" },
        ],
        status: Status::Implemented,
    },
    Command {
        path: &["registry", "list"],
        summary: "List configured registries",
        args: &[],
        options: &[],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["registry", "add"],
        summary: "Add the registry in a Git repository",
        args: &[
            Arg {
                name: "NAME",
                required: true,
            },
            Arg {
                name: "URL",
                required: true,
            },
        ],
        options: &[],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["registry", "sync"],
        summary: "Refresh registry indexes",
        args: &[Arg {
            name: "NAME",
            required: false,
        }],
        options: &[],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["permissions", "list"],
        summary: "List the permissions granted to installed themes",
        args: &[],
        options: &[],
        flags: &[],
        status: Status::Implemented,
    },
    Command {
        path: &["permissions", "revoke"],
        summary: "Take a permission back from a theme, which stays installed",
        args: &[
            Arg {
                name: "THEME",
                required: true,
            },
            Arg {
                name: "PERMISSION",
                required: true,
            },
        ],
        options: &[Opt {
            long: "profile",
            short: None,
            value: "PROFILE",
        }],
        flags: &[],
        status: Status::Implemented,
    },
];

/// What the user asked for.
#[derive(Debug)]
pub enum Action {
    /// Print help for a command, a group (`theme`) or the whole tree.
    Help(Vec<String>),
    /// Print the version (`--version`, `-V`).
    Version,
    /// Run a command.
    Run(Invocation),
}

/// A parsed command call.
#[derive(Debug)]
pub struct Invocation {
    /// The selected command.
    pub command: &'static Command,
    /// Positional arguments in order.
    pub args: Vec<String>,
    /// Option values by long name.
    pub options: Vec<(&'static str, String)>,
    /// Boolean flags given, by long name.
    pub flags: Vec<&'static str>,
}

impl Invocation {
    /// The value of option `long`, if given.
    pub fn option(&self, long: &str) -> Option<&str> {
        self.options
            .iter()
            .find(|(name, _)| *name == long)
            .map(|(_, value)| value.as_str())
    }

    /// Whether flag `long` was given.
    pub fn flag(&self, long: &str) -> bool {
        self.flags.contains(&long)
    }
}

/// The parse result plus the global output mode, which is known even when
/// parsing fails so usage errors can be reported as JSON.
#[derive(Debug)]
pub struct Parsed {
    /// `--json` was given.
    pub json: bool,
    /// `--require-core` was given (CLI-006).
    pub require_core: bool,
    /// The command words that were recognised (for the JSON `command`
    /// field), or `None` when not even the first word was.
    pub command: Option<String>,
    /// The action, or a usage error.
    pub action: Result<Action, CliError>,
}

/// True when the exact `--json` flag appears before any `--` terminator.
/// This works on raw OS arguments too, before any Unicode decoding.
pub fn wants_json(args: &[impl AsRef<OsStr>]) -> bool {
    args.iter()
        .take_while(|arg| arg.as_ref() != OsStr::new("--"))
        .any(|arg| arg.as_ref() == OsStr::new("--json"))
}

/// Parse the arguments after the program name.
pub fn parse(args: &[String]) -> Parsed {
    let json = wants_json(args);
    let mut help = false;
    let mut version = false;
    let mut require_core = false;
    let mut rest: Vec<&str> = Vec::new();
    let mut terminated = false;
    for arg in args {
        if terminated {
            rest.push(arg);
            continue;
        }
        match arg.as_str() {
            "--json" => {}
            "--require-core" => require_core = true,
            "--help" | "-h" => help = true,
            "--version" | "-V" => version = true,
            "--" => {
                terminated = true;
                rest.push(arg);
            }
            other => rest.push(other),
        }
    }

    // Leading words that are not options select the command.
    let words: Vec<&str> = rest
        .iter()
        .take_while(|word| !word.starts_with('-'))
        .copied()
        .collect();

    if words.first() == Some(&"help") {
        let topic: Vec<String> = words[1..].iter().map(|w| (*w).to_owned()).collect();
        return Parsed {
            json,
            require_core,
            command: Some("help".to_owned()),
            action: resolve_help_topic(&topic).map(Action::Help),
        };
    }

    let Some(command) = longest_match(&words) else {
        let command = words.first().map(|w| (*w).to_owned());
        let action = if help || words.is_empty() && !version {
            // `glint`, `glint --help`, `glint theme --help`.
            resolve_help_topic(&words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>())
                .map(Action::Help)
        } else if version && words.is_empty() {
            Ok(Action::Version)
        } else {
            Err(unknown_or_missing(&words))
        };
        return Parsed {
            json,
            require_core,
            command: command.filter(|w| GROUPS.iter().any(|(g, _)| g == w)),
            action,
        };
    };

    let name = command.name();
    if help {
        return Parsed {
            json,
            require_core,
            command: Some(name),
            action: Ok(Action::Help(
                command.path.iter().map(|w| (*w).to_owned()).collect(),
            )),
        };
    }
    if version {
        return Parsed {
            json,
            require_core,
            command: Some(name),
            action: Err(CliError::usage(format!(
                "`--version` cannot be combined with `{}`",
                command.name()
            ))),
        };
    }
    let action = parse_arguments(command, &rest[command.path.len()..]).map(Action::Run);
    Parsed {
        json,
        require_core,
        command: Some(name),
        action,
    }
}

/// The command whose path is the longest prefix of `words`.
fn longest_match(words: &[&str]) -> Option<&'static Command> {
    let command = COMMANDS
        .iter()
        .filter(|c| c.path.len() <= words.len() && c.path.iter().zip(words).all(|(a, b)| a == b))
        .max_by_key(|c| c.path.len())?;
    // `glint theme frobnicate`: the bare group command takes no positional
    // argument, so an extra word is an unknown subcommand, not an argument.
    if command.path.len() == 1
        && command.args.is_empty()
        && words.len() > 1
        && GROUPS.iter().any(|(g, _)| *g == command.path[0])
    {
        return None;
    }
    Some(command)
}

fn unknown_or_missing(words: &[&str]) -> CliError {
    match words {
        [group] if GROUPS.iter().any(|(g, _)| g == group) => CliError::new(
            ErrorKind::Usage,
            codes::MISSING_SUBCOMMAND,
            format!("`{group}` needs a subcommand; see `glint {group} --help`"),
        ),
        _ => {
            let shown = words.iter().take(2).copied().collect::<Vec<_>>().join(" ");
            CliError::new(
                ErrorKind::Usage,
                codes::UNKNOWN_COMMAND,
                format!("unknown command `{shown}`; see `glint --help`"),
            )
        }
    }
}

fn resolve_help_topic(topic: &[String]) -> Result<Vec<String>, CliError> {
    if topic.is_empty() {
        return Ok(Vec::new());
    }
    let is_command = COMMANDS
        .iter()
        .any(|c| c.path.iter().copied().eq(topic.iter().map(String::as_str)));
    let is_group = topic.len() == 1 && GROUPS.iter().any(|(g, _)| *g == topic[0]);
    if is_command || is_group {
        Ok(topic.to_vec())
    } else {
        let words: Vec<&str> = topic.iter().map(String::as_str).collect();
        Err(unknown_or_missing(&words))
    }
}

fn parse_arguments(command: &'static Command, rest: &[&str]) -> Result<Invocation, CliError> {
    let mut args = Vec::new();
    let mut options: Vec<(&'static str, String)> = Vec::new();
    let mut flags: Vec<&'static str> = Vec::new();
    let mut iter = rest.iter();
    let mut terminated = false;
    while let Some(&token) = iter.next() {
        if terminated || !token.starts_with('-') || token == "-" {
            args.push(token.to_owned());
            continue;
        }
        if token == "--" {
            terminated = true;
            continue;
        }
        let (flag, inline) = match token.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag, Some(value)),
            _ => (token, None),
        };
        if let Some(known) = command
            .flags
            .iter()
            .find(|f| flag.strip_prefix("--") == Some(f.long))
        {
            if inline.is_some() {
                return Err(CliError::usage(format!(
                    "flag `--{}` takes no value",
                    known.long
                )));
            }
            if flags.contains(&known.long) {
                return Err(CliError::usage(format!(
                    "flag `--{}` given twice",
                    known.long
                )));
            }
            flags.push(known.long);
            continue;
        }
        let opt = command
            .options
            .iter()
            .find(|o| {
                flag.strip_prefix("--") == Some(o.long)
                    || o.short.is_some_and(|s| {
                        flag.len() == 2 && flag.ends_with(s) && !flag.starts_with("--")
                    })
            })
            .ok_or_else(|| {
                CliError::usage(format!(
                    "unknown option `{flag}` for `glint {}`; usage: {}",
                    command.name(),
                    command.usage()
                ))
            })?;
        let value = match inline {
            Some(value) => value.to_owned(),
            None => iter.next().map(|v| (*v).to_owned()).ok_or_else(|| {
                CliError::usage(format!("option `{flag}` needs a {} value", opt.value))
            })?,
        };
        if options.iter().any(|(name, _)| *name == opt.long) {
            return Err(CliError::usage(format!(
                "option `--{}` given twice",
                opt.long
            )));
        }
        options.push((opt.long, value));
    }

    let required = command.args.iter().filter(|a| a.required).count();
    if args.len() < required {
        let missing = &command.args[args.len()];
        return Err(CliError::usage(format!(
            "missing {} argument; usage: {}",
            missing.name,
            command.usage()
        )));
    }
    if args.len() > command.args.len() {
        return Err(CliError::usage(format!(
            "unexpected argument `{}`; usage: {}",
            args[command.args.len()],
            command.usage()
        )));
    }
    Ok(Invocation {
        command,
        args,
        options,
        flags,
    })
}

#[cfg(test)]
mod tests {
    use super::{Action, COMMANDS, GROUPS, parse};
    use crate::error::{ErrorKind, codes};

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    fn run(line: &str) -> super::Invocation {
        match parse(&args(line)).action {
            Ok(Action::Run(invocation)) => invocation,
            other => panic!("`{line}` did not parse to a command: {other:?}"),
        }
    }

    /// DOC-006: every command that the guides for users and creators show is in
    /// this program, takes these arguments and does something. A command is a
    /// line of a code block, or a piece of inline code, that starts with `glint `.
    #[test]
    fn the_guides_show_only_commands_that_work() {
        let guides = [
            include_str!("../../../docs/user-guide.md"),
            include_str!("../../../docs/publishing.md"),
            include_str!("../../../docs/recipes.md"),
            include_str!("../../../examples/README.md"),
            include_str!("../../../examples/declarative-theme/README.md"),
            include_str!("../../../examples/react-theme/README.md"),
            include_str!("../../../examples/widget/README.md"),
        ];
        let mut seen = std::collections::BTreeSet::new();
        for guide in guides {
            let mut in_block = false;
            for line in guide.lines() {
                if line.trim_start().starts_with("```") {
                    in_block = !in_block;
                    continue;
                }
                let shown: Vec<&str> = if in_block {
                    vec![line.trim()]
                } else {
                    line.split('`').skip(1).step_by(2).collect()
                };
                for command in shown
                    .into_iter()
                    .filter_map(|text| text.strip_prefix("glint "))
                {
                    match parse(&args(command)).action {
                        Ok(Action::Run(invocation)) => {
                            assert_eq!(
                                invocation.command.status,
                                super::Status::Implemented,
                                "glint {command}"
                            );
                            seen.insert(invocation.command.path);
                        }
                        Ok(Action::Help(_) | Action::Version) => {}
                        // Named without what it takes: "`glint theme install` gets it".
                        Err(error) if !in_block => {
                            let named = COMMANDS
                                .iter()
                                .filter(|known| known.status == super::Status::Implemented)
                                .any(|known| known.path.join(" ") == command);
                            assert!(
                                named || GROUPS.iter().any(|(group, _)| *group == command),
                                "glint {command}: {}",
                                error.message
                            );
                        }
                        Err(error) => panic!("glint {command}: {}", error.message),
                    }
                }
            }
        }
        // The guides cover using, mixing, sharing and getting out of trouble.
        assert!(seen.len() >= 20, "{seen:?}");
    }

    fn usage_code(line: &str) -> String {
        match parse(&args(line)).action {
            Err(error) => {
                assert_eq!(error.kind, ErrorKind::Usage, "{line}");
                error.code
            }
            other => panic!("`{line}` should be a usage error: {other:?}"),
        }
    }

    #[test]
    fn command_paths_are_unique_and_grouped() {
        for (i, a) in COMMANDS.iter().enumerate() {
            assert!(
                COMMANDS[i + 1..].iter().all(|b| a.path != b.path),
                "{}",
                a.name()
            );
            if a.path.len() > 1 {
                assert!(GROUPS.iter().any(|(g, _)| *g == a.path[0]), "{}", a.name());
            }
            let required_after_optional = a
                .args
                .windows(2)
                .any(|pair| !pair[0].required && pair[1].required);
            assert!(!required_after_optional, "{}", a.name());
        }
    }

    #[test]
    fn selects_the_longest_command_and_collects_arguments() {
        let invocation = run("theme export dev.example.midnight -o out.glint");
        assert_eq!(invocation.command.name(), "theme export");
        assert_eq!(invocation.args, ["dev.example.midnight"]);
        assert_eq!(invocation.option("output"), Some("out.glint"));

        let invocation = run("theme export dev.example.midnight --output=out.glint");
        assert_eq!(invocation.option("output"), Some("out.glint"));

        assert_eq!(run("theme").command.name(), "theme");
        assert_eq!(run("theme validate").args, Vec::<String>::new());
        assert_eq!(run("theme validate -- -odd").args, ["-odd"]);
    }

    #[test]
    fn json_flag_is_global_and_known_even_on_usage_errors() {
        let parsed = parse(&args("theme --json frobnicate"));
        assert!(parsed.json);
        assert!(parsed.action.is_err());
        assert!(!parse(&args("theme validate -- --json")).json);
    }

    #[test]
    fn malformed_calls_are_usage_errors() {
        assert_eq!(usage_code("frobnicate"), codes::UNKNOWN_COMMAND);
        assert_eq!(usage_code("theme frobnicate"), codes::UNKNOWN_COMMAND);
        assert_eq!(usage_code("registry"), codes::MISSING_SUBCOMMAND);
        assert_eq!(usage_code("theme import"), codes::USAGE);
        assert_eq!(usage_code("theme list extra"), codes::USAGE);
        assert_eq!(usage_code("theme list --bogus"), codes::USAGE);
        assert_eq!(usage_code("theme export x -o"), codes::USAGE);
        assert_eq!(usage_code("theme export x -o a -o b"), codes::USAGE);
        assert_eq!(usage_code("theme list --version"), codes::USAGE);
        assert_eq!(usage_code("help frobnicate"), codes::UNKNOWN_COMMAND);
        assert_eq!(usage_code("doctor --yes --yes"), codes::USAGE);
        assert_eq!(usage_code("doctor --yes=1"), codes::USAGE);
        assert_eq!(usage_code("theme list --yes"), codes::USAGE);
    }

    #[test]
    fn flags_are_parsed_per_command() {
        let invocation = run("doctor --include-sensitive --yes -o bundle.json");
        assert!(invocation.flag("include-sensitive"));
        assert!(invocation.flag("yes"));
        assert_eq!(invocation.option("output"), Some("bundle.json"));
        assert!(!run("status").flag("include-sensitive"));
        assert!(
            run("doctor")
                .command
                .usage()
                .contains("[--include-sensitive]")
        );
    }

    #[test]
    fn help_and_version() {
        assert!(matches!(parse(&[]).action, Ok(Action::Help(ref t)) if t.is_empty()));
        assert!(matches!(
            parse(&args("--version")).action,
            Ok(Action::Version)
        ));
        assert!(matches!(parse(&args("-V")).action, Ok(Action::Version)));
        assert!(
            matches!(parse(&args("theme --help")).action, Ok(Action::Help(ref t)) if t == &["theme"])
        );
        assert!(
            matches!(parse(&args("registry -h")).action, Ok(Action::Help(ref t)) if t == &["registry"])
        );
        assert!(
            matches!(parse(&args("help theme import")).action, Ok(Action::Help(ref t)) if t.len() == 2)
        );
        assert!(matches!(
            parse(&args("theme import --help")).action,
            Ok(Action::Help(_))
        ));
    }
}
