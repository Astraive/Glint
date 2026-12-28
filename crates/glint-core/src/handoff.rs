//! Handing a second launch over to the running core (COR-012).
//!
//! A launch may carry one intent: a `.glint` file that was opened, "open the
//! manager" or "use this theme". Whoever starts it, only one core runs per data
//! root, so [`hand_over`] sends the intent to that core as the typed request
//! the CLI would send. The arguments come from anyone who can make the desktop
//! open something, so [`LaunchIntent::parse`] accepts three exact forms and
//! refuses the rest. Nothing of them is ever run.

use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use glint_ipc::{
    Client, ClientOptions, Endpoint, ErrorCode as IpcCode, GlintRequest, IpcError, ResponseBody,
};
use glint_sources::{ThemeSource, parse_theme_source};
use glint_storage::GlintPaths;

use crate::error::ErrorCode;
use crate::instance::{InstanceProbe, probe_instance};
use crate::ipc::OPERATION_DEADLINE;

/// How long a second launch waits for a core that is still booting.
pub const HANDOFF_WAIT: Duration = Duration::from_secs(15);

/// The one link a launch may carry. It only opens the manager, because any web
/// page can offer a link: importing or activating by link is refused.
pub const MANAGER_LINK: &str = "glint-app:manager";

const HANDOFF_RETRY: Duration = Duration::from_millis(100);
const MAX_THEME_REFERENCE: usize = 200;

/// What a launch asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LaunchIntent {
    /// Import a `.glint` archive, without activating it.
    Import(PathBuf),
    /// Open the manager.
    OpenManager,
    /// Activate an installed theme: `ID`, `ID@VERSION`, a digest or `default`.
    Use(String),
}

/// A launch argument that is not an intent. Nothing was sent anywhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntentError(String);

impl fmt::Display for IntentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", ErrorCode::IntentRejected, self.0)
    }
}

impl std::error::Error for IntentError {}

impl LaunchIntent {
    /// Reads the arguments of a launch: `PACKAGE.glint`, `--manager`,
    /// [`MANAGER_LINK`] or `--use THEME`; `None` without arguments.
    ///
    /// # Errors
    ///
    /// [`IntentError`] for anything else, such as another link, a network path,
    /// another kind of file or more than one intent.
    pub fn parse(args: &[OsString]) -> Result<Option<Self>, IntentError> {
        let reject = |why: &str| Err(IntentError(why.to_owned()));
        let Some(args) = args
            .iter()
            .map(|arg| arg.to_str())
            .collect::<Option<Vec<_>>>()
        else {
            return reject("the argument is not valid Unicode");
        };
        match args[..] {
            [] => Ok(None),
            ["--manager" | MANAGER_LINK] => Ok(Some(Self::OpenManager)),
            ["--use", theme] => {
                let valid =
                    |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '@' | '+');
                if theme.is_empty()
                    || theme.len() > MAX_THEME_REFERENCE
                    || theme.starts_with('-')
                    || !theme.chars().all(valid)
                {
                    return reject("not a theme ID, an ID@VERSION, a digest or `default`");
                }
                Ok(Some(Self::Use(theme.to_owned())))
            }
            [option] if option.starts_with('-') => reject("unknown option"),
            [source] => match parse_theme_source(source) {
                Ok(ThemeSource::LocalArchive { path }) => match std::path::absolute(path) {
                    Ok(path) => Ok(Some(Self::Import(path))),
                    Err(_) => reject("the path cannot be made absolute"),
                },
                Ok(_) => reject("only a local .glint file can be opened"),
                Err(error) => Err(IntentError(format!(
                    "not a local .glint file ({})",
                    error.code()
                ))),
            },
            _ => reject("one intent at a time"),
        }
    }

    /// The typed request, the same one the CLI and the manager send.
    ///
    /// # Errors
    ///
    /// [`IntentError`] when the path cannot be sent as text.
    pub fn request(&self) -> Result<GlintRequest, IntentError> {
        Ok(match self {
            Self::Import(path) => GlintRequest::ThemeImport {
                path: path
                    .to_str()
                    .ok_or_else(|| IntentError("the path is not valid Unicode".to_owned()))?
                    .to_owned(),
                reviewed: None,
                origin: None,
            },
            Self::OpenManager => GlintRequest::ManagerOpen,
            Self::Use(theme) => GlintRequest::ThemeUse {
                theme: theme.clone(),
            },
        })
    }
}

/// Why a launch was not handed over.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum HandoffError {
    /// The intent cannot be sent.
    Intent(IntentError),
    /// No core runs on this data root (any more). The caller may become it.
    NoCore,
    /// A core holds the data root but did not answer in time.
    Unreachable {
        /// How long this launch tried.
        waited: Duration,
        /// The last connection error.
        last: IpcError,
    },
    /// The core answered with a typed error.
    Refused(IpcError),
}

impl HandoffError {
    /// The stable code, or the core's own when it refused.
    pub fn code(&self) -> &str {
        match self {
            Self::Intent(_) => ErrorCode::IntentRejected.as_str(),
            Self::NoCore => ErrorCode::HandoffNoCore.as_str(),
            Self::Unreachable { .. } => ErrorCode::HandoffUnreachable.as_str(),
            Self::Refused(error) => error.code().as_str(),
        }
    }
}

impl fmt::Display for HandoffError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Intent(error) => write!(f, "{error}"),
            Self::NoCore => write!(f, "{}: no core is running", self.code()),
            Self::Unreachable { waited, last } => write!(
                f,
                "{}: Glint is running but did not answer within {} s, so nothing was \
                 changed. Try again, or quit it first ({last})",
                self.code(),
                waited.as_secs()
            ),
            Self::Refused(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for HandoffError {}

/// Sends `intent` to the core that owns `paths` and returns its answer. A core
/// that is booting, busy or about to stop is tried again for up to `wait`. A
/// request is repeated only when the core said that it did nothing.
///
/// # Errors
///
/// [`HandoffError`]. This never starts a core.
pub fn hand_over(
    paths: &GlintPaths,
    intent: &LaunchIntent,
    wait: Duration,
) -> Result<ResponseBody, HandoffError> {
    let request = intent.request().map_err(HandoffError::Intent)?;
    send(paths, &request, wait)
}

/// Asks the core that runs on `paths` to stop and waits until it has given its
/// place up, each at most `wait` long. `Ok(false)` when none runs.
///
/// # Errors
///
/// [`HandoffError`]. The core is never ended by force.
pub fn stop_running_core(paths: &GlintPaths, wait: Duration) -> Result<bool, HandoffError> {
    match send(paths, &GlintRequest::Shutdown, wait) {
        Ok(_) => {}
        Err(HandoffError::NoCore) => return Ok(false),
        Err(error) => return Err(error),
    }
    let started = Instant::now();
    while !matches!(probe_instance(paths), Ok(InstanceProbe::Free)) {
        if started.elapsed() >= wait {
            return Err(HandoffError::Unreachable {
                waited: wait,
                last: IpcError::new(IpcCode::Timeout, "the core did not finish stopping"),
            });
        }
        std::thread::sleep(HANDOFF_RETRY);
    }
    Ok(true)
}

fn send(
    paths: &GlintPaths,
    request: &GlintRequest,
    wait: Duration,
) -> Result<ResponseBody, HandoffError> {
    let started = Instant::now();
    loop {
        // Its own answer can take as long as the core lets an operation run.
        let options = ClientOptions::default()
            .with_name("glint-launch")
            .with_timeout(OPERATION_DEADLINE + Duration::from_secs(5));
        let connected =
            Endpoint::read(paths).and_then(|endpoint| Client::connect_with(&endpoint, options));
        let last = match connected {
            Ok(mut client) => match client.request(request.clone()) {
                Ok(body) => return Ok(body),
                Err(error) if matches!(error.code(), IpcCode::NotReady | IpcCode::ShuttingDown) => {
                    error
                }
                Err(error) => return Err(HandoffError::Refused(error)),
            },
            Err(error)
                if matches!(
                    error.code(),
                    IpcCode::Unavailable | IpcCode::Busy | IpcCode::Timeout | IpcCode::ShuttingDown
                ) =>
            {
                error
            }
            Err(error) => return Err(HandoffError::Refused(error)),
        };
        if matches!(probe_instance(paths), Ok(InstanceProbe::Free)) {
            return Err(HandoffError::NoCore);
        }
        if started.elapsed() >= wait {
            return Err(HandoffError::Unreachable { waited: wait, last });
        }
        std::thread::sleep(HANDOFF_RETRY);
    }
}

/// What the core did, in a few words for the person who launched Glint.
pub fn describe(answer: &ResponseBody) -> String {
    match answer {
        ResponseBody::ThemeImported(reply) if reply.already_installed => {
            format!(
                "{} {} was already installed",
                reply.package.id, reply.package.version
            )
        }
        ResponseBody::ThemeImported(reply) => {
            format!("imported {} {}", reply.package.id, reply.package.version)
        }
        ResponseBody::ThemeActivated(reply) => {
            format!("using {} {}", reply.package.id, reply.package.version)
        }
        ResponseBody::ManagerOpened { started: true } => "opened the manager".to_owned(),
        ResponseBody::ManagerOpened { started: false } => "the manager is already open".to_owned(),
        _ => "done".to_owned(),
    }
}

/// The manager program that the core starts when asked to open it. The path is
/// the host's own and it gets no argument, so a request cannot choose either.
#[derive(Debug)]
pub struct ManagerProgram {
    path: PathBuf,
    running: Mutex<Option<Child>>,
}

impl ManagerProgram {
    /// The program at `path`.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            running: Mutex::new(None),
        }
    }

    /// Starts it, unless the one started before still runs. Returns whether it
    /// was started.
    ///
    /// # Errors
    ///
    /// The OS error when it cannot be started, for example because this
    /// installation has no manager.
    pub fn open(&self) -> std::io::Result<bool> {
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(child) = running.as_mut()
            && child.try_wait()?.is_none()
        {
            return Ok(false);
        }
        *running = Some(
            Command::new(&self.path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?,
        );
        Ok(true)
    }
}
