//! `glint-daemon`: the Glint core process (COR-001, COR-002).
//!
//! Thin wiring only: argument parsing, the stdin control channel and exit
//! codes. The lifecycle lives in `glint-core`. In the MVP the daemon and
//! shell services share this one process (ADR 0001). The capability adapter
//! for this session is selected at start and asked again while serving
//! (CAP-007). On Windows the theme's surfaces open as real windows (WIN-004);
//! elsewhere, and with the environment variable `GLINT_SURFACES=off`, the core
//! runs without any and never touches the desktop.
//!
//! Every lifecycle event is printed to stdout as one line,
//! `glint-daemon: <event>`. The process runs until it reads `shutdown` on
//! stdin or stdin closes, then shuts down cleanly (COR-002): surfaces
//! closed, state flushed, the single-instance lock released.
//!
//! Once ready the core serves local IPC (COR-003, ADR 0010) on a per-user
//! named pipe or Unix socket and prints `glint-daemon: ipc listening
//! <endpoint>`. Clients read state, subscribe to a snapshot plus ordered
//! deltas, or send `shutdown`, which takes the same clean path as the
//! stdin `shutdown` line. Clients may also send the typed theme operations
//! (CLI-006: `theme-list`, `theme-import`, `theme-use`, `theme-remove`,
//! `theme-export`, `safe-mode`); the core runs them one at a time on the
//! daemon, the only holder of the installer, and prints `glint-daemon:
//! operation <name>: <summary>`. If the endpoint cannot be served the core
//! shuts down again and exits with code 1.
//!
//! A launch may carry one intent (COR-012): `PACKAGE.glint` to import it,
//! `--manager` to open the manager or `--use THEME`. Anything else is refused
//! with exit code 2. When a core already runs, the launch sends it the intent
//! over IPC as a typed request, prints `glint-daemon: handed-over <answer>` and
//! exits with code 0, or 1 when the core refuses or stays silent. When none
//! runs, this process becomes the core and then does the same with itself; its
//! stdin is then nobody's control channel, so closing it does not stop it.
//!
//! Only one core runs per user (per data root). A second launch without an
//! intent stops before opening the database, asks the running instance for its
//! status over IPC, prints `glint-daemon: already-running pid=<pid> ipc=<state>`
//! (the running core's lifecycle state, or `unreachable`) and exits with
//! code 9.
//!
//! `--stop` asks the running core to stop and waits for it. `--uninstall` does
//! that too, and then undoes what Glint did to the desktop: its entry for the
//! sign-in goes, an apply that was cut short is rolled back, and slideshows
//! give the wallpapers from before back. Themes and settings stay.
//!
//! The installed program is built with the feature `packaged` (COR-008): the
//! desktop starts it, so nobody's stdin controls it, it has no console window,
//! and at each start it makes its entry for the sign-in follow `app.startup`.
//!
//! Ctrl+C, a closed console window or terminal, the end of the session and
//! SIGTERM take the same clean path (COR-010) and print `shutdown
//! session-ending`. When it is not done after a few seconds, the process gives
//! the reserved screen edges back and ends with code 1; the OS then releases
//! both locks, and every state write is an already-committed transaction.

#![forbid(unsafe_code)]
#![cfg_attr(feature = "packaged", windows_subsystem = "windows")]

use std::io::{self, BufRead, Write};
use std::process::ExitCode;
use std::time::Duration;

use glint_core::{
    CoreError, CoreIpc, ErrorCode, GlintPaths, HANDOFF_WAIT, HandoffError, HeadlessBackend,
    LaunchIntent, ManagerProgram, PathSource, PlatformRegistry, PlatformSession, ReadyReport,
    RuntimeOptions, SHUTDOWN_LIMIT, ShutdownReason, ShutdownSignal, Startup, StopRequests,
    SurfaceBackend, UserConfig, describe, hand_over, native_runtime, operation_channel, probe_ipc,
    stop_running_core,
};
use glint_platform::{CapabilityError, LoginItem};
use glint_system::wallpaper::SlideshowControl;
use glint_windows::{GlobalShortcut, PANIC_SHORTCUT, RECOVERY_SHORTCUT};

/// Clean shutdown.
const EXIT_OK: u8 = 0;
/// Boot failed, or shutdown left something unreleased.
const EXIT_FAILURE: u8 = 1;
/// How long a forced end waits for Explorer to take the edges back.
const RELEASE_LIMIT: Duration = Duration::from_millis(300);
/// Bad arguments.
const EXIT_USAGE: u8 = 2;
/// Another Glint core already runs for this user; nothing was opened.
const EXIT_ALREADY_RUNNING: u8 = 9;

const USAGE: &str = "usage: glint-daemon [--once | PACKAGE.glint | --manager | --use THEME | --stop | --uninstall]\n\n\
  Runs the Glint core (daemon and shell services in one process) and shows\n\
  the theme's surfaces where this system has a host for them.\n\
  Serves local IPC for this user. Reads `shutdown` from stdin (or takes an\n\
  IPC `shutdown` request), or stops when stdin closes.\n\
  Exit codes: 0 clean shutdown, 1 failure, 2 usage, 9 already running.\n\n\
  --once          shut down right after boot (smoke test)\n\
  PACKAGE.glint   import this theme package without activating it\n\
  --manager       open the Glint manager\n\
  --use THEME     activate an installed theme\n\n\
  When a core already runs, it does the last three and this launch ends.\n\n\
  --stop          stop the running core and wait until it has stopped\n\
  --uninstall     stop it, then undo what Glint did to the desktop and to the\n\
                  sign-in; themes and settings stay\n\n\
  GLINT_SURFACES=off in the environment: open no windows.\n";

struct Args {
    /// Stop a core that runs already.
    stop: bool,
    /// Undo what Glint did to the desktop.
    leave: bool,
    /// Shut down right after boot.
    once: bool,
    intent: Option<LaunchIntent>,
}

fn parse_args() -> Result<Option<Args>, String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        return Ok(None);
    }
    let mut parsed = Args {
        stop: false,
        leave: false,
        once: false,
        intent: None,
    };
    match args.as_slice() {
        [only] if only == "--once" => parsed.once = true,
        [only] if only == "--stop" => parsed.stop = true,
        [only] if only == "--uninstall" => {
            (parsed.stop, parsed.leave, parsed.once) = (true, true, true);
        }
        _ => parsed.intent = LaunchIntent::parse(&args).map_err(|error| error.to_string())?,
    }
    Ok(Some(parsed))
}

fn say(line: impl std::fmt::Display) {
    let mut out = io::stdout().lock();
    // A closed stdout must not stop a clean shutdown.
    let _ = writeln!(out, "glint-daemon: {line}");
    let _ = out.flush();
}

fn report_error(error: &CoreError) {
    say(format_args!("error {error}"));
}

/// Fire `signal` when stdin asks for shutdown or, when it is the control
/// channel of a parent, closes.
fn watch_stdin(signal: ShutdownSignal, controlled: bool) {
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            match line {
                Ok(line) if line.trim() == "shutdown" => {
                    signal.trigger(ShutdownReason::Requested);
                    return;
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        if controlled {
            signal.trigger(ShutdownReason::ControlChannelClosed);
        }
    });
}

/// Sends the intent to the core that owns `paths`, which may be this process,
/// and prints the answer. `None` when no core runs.
fn deliver(paths: &GlintPaths, intent: &LaunchIntent) -> Option<ExitCode> {
    match hand_over(paths, intent, HANDOFF_WAIT) {
        Ok(answer) => {
            say(format_args!("handed-over {}", describe(&answer)));
            Some(ExitCode::from(EXIT_OK))
        }
        Err(HandoffError::NoCore) => None,
        Err(error) => {
            say(format_args!("error {error}"));
            Some(ExitCode::from(EXIT_FAILURE))
        }
    }
}

/// The manager that is installed next to this program.
fn manager() -> Option<ManagerProgram> {
    let name = format!("glint-desktop{}", std::env::consts::EXE_SUFFIX);
    let program = std::env::current_exe().ok()?.with_file_name(name);
    Some(ManagerProgram::new(program))
}

/// The entry that starts Glint when the user signs in to `session` (COR-008).
/// None for a home of its own: that core is not the one to start.
fn login_item(paths: &GlintPaths, session: &PlatformSession) -> Option<Box<dyn LoginItem>> {
    if paths.source() != PathSource::Os {
        return None;
    }
    glint_windows::login_item(session)
        .or_else(|| glint_linux::login_item(session))
        .or_else(|| glint_macos::login_item(session))
}

/// Says what became of the entry; true unless that failed.
fn report_login_item(
    item: &dyn LoginItem,
    done: &str,
    result: Result<bool, CapabilityError>,
) -> bool {
    match result {
        Ok(true) => say(format_args!("{done}: {}", item.place())),
        Ok(false) => {}
        Err(error) => {
            say(format_args!("error {error}"));
            return false;
        }
    }
    true
}

/// Makes the entry for the sign-in follow `app.startup`. Settings that could
/// not be read say nothing about it.
fn follow_startup_setting(session: &PlatformSession, ready: &ReadyReport) {
    if matches!(ready.config.user_config, UserConfig::Rejected { .. }) {
        return;
    }
    let Some(item) = login_item(&ready.paths, session) else {
        return;
    };
    match ready.config.settings.app.startup {
        Startup::Manual => {
            report_login_item(&*item, "no longer starts at sign-in", item.remove());
        }
        Startup::UserSession => match std::env::current_exe() {
            Ok(program) => {
                report_login_item(&*item, "starts at sign-in", item.register(&program));
            }
            Err(error) => say(format_args!("error no path to start at sign-in: {error}")),
        },
        // A newer setting that this version does not know.
        _ => {}
    }
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(Some(args)) => args,
        Ok(None) => {
            print!("{USAGE}");
            return ExitCode::from(EXIT_OK);
        }
        Err(message) => {
            eprint!("glint-daemon: {message}\n\n{USAGE}");
            return ExitCode::from(EXIT_USAGE);
        }
    };

    let mut left = true;
    if args.stop {
        let paths = match GlintPaths::resolve() {
            Ok(paths) => paths,
            Err(error) => {
                say(format_args!("error {error}"));
                return ExitCode::from(EXIT_FAILURE);
            }
        };
        match stop_running_core(&paths, HANDOFF_WAIT) {
            Ok(true) => say("the core stopped"),
            Ok(false) => say("no core runs"),
            Err(error) => {
                say(format_args!("error {error}"));
                return ExitCode::from(EXIT_FAILURE);
            }
        }
        if args.leave {
            // Before anything that could fail.
            if let Some(item) = login_item(&paths, &PlatformSession::current()) {
                left = report_login_item(&*item, "no longer starts at sign-in", item.remove());
            }
        }
        // Without a database Glint never ran here.
        if !args.leave || !paths.database_file().exists() {
            return ExitCode::from(if left { EXIT_OK } else { EXIT_FAILURE });
        }
    }

    // Whatever is left of the desktop's changes needs no windows to go.
    let shows = !args.leave && !surfaces_off();
    let core = move || {
        // A core that stops while a launch talks to it leaves its place free.
        for _ in 0..3 {
            if let Some(code) = run(&args) {
                return if left {
                    code
                } else {
                    ExitCode::from(EXIT_FAILURE)
                };
            }
        }
        say("error the running core kept stopping; try again");
        ExitCode::from(EXIT_FAILURE)
    };
    if shows {
        glint_macos::with_application(core)
    } else {
        core()
    }
}

/// Whether this core shows nothing, as `GLINT_SURFACES=off` asks for.
fn surfaces_off() -> bool {
    std::env::var_os("GLINT_SURFACES").is_some_and(|value| value == "off")
}

/// What shows the surfaces of themes in this session.
fn surface_backend(session: &PlatformSession) -> Box<dyn SurfaceBackend> {
    if surfaces_off() {
        return Box::new(HeadlessBackend::new());
    }
    let host = GlintPaths::resolve()
        .ok()
        .and_then(|paths| glint_windows::surface_host(session, &paths.cache_dir().join("webview2")))
        .or_else(|| glint_linux::surface_host(session))
        .or_else(|| glint_macos::surface_host(session));
    match host {
        Some(Ok(host)) => host,
        Some(Err(error)) => {
            say(format_args!("error no surface can be shown: {error}"));
            Box::new(HeadlessBackend::new())
        }
        None => Box::new(HeadlessBackend::new()),
    }
}

/// Has the system's requests to stop shut the core down cleanly (COR-010).
fn stop_requests(session: &PlatformSession, signal: &ShutdownSignal) -> StopRequests {
    let requests = StopRequests::new(signal.clone(), SHUTDOWN_LIMIT, || {
        // Explorer may be what hangs. It clears the edges of a process that is
        // gone by itself, so the end does not wait for it.
        let (released, done) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            glint_windows::release_reservations();
            let _ = released.send(());
        });
        let _ = done.recv_timeout(RELEASE_LIMIT);
        say("error the shutdown is stuck; ending now");
        std::process::exit(EXIT_FAILURE.into());
    });
    let ask = || {
        let requests = requests.clone();
        move || requests.request()
    };
    let watched = match session.os() {
        "windows" => {
            let last = requests.clone();
            glint_windows::watch_session_end(ask(), move || {
                last.wait_finished();
            })
        }
        "macos" => glint_macos::watch_session_end(ask()),
        _ => glint_linux::watch_session_end(ask()),
    };
    if let Err(error) = watched {
        say(format_args!("error {error}"));
    }
    requests
}

/// Becomes the core, or hands the intent to the one that runs. `None` when
/// that one stopped meanwhile.
fn run(args: &Args) -> Option<ExitCode> {
    let session = PlatformSession::current();
    let adapter = PlatformRegistry::new()
        .with(glint_windows::platform_adapter)
        .with(glint_linux::platform_adapter)
        .with(glint_macos::platform_adapter)
        .select(&session);
    let record = GlintPaths::resolve()
        .ok()
        .map(|paths| paths.data_dir().join("slideshows.json"));
    let (mut preferences, slideshows) = glint_windows::native_adapters(&session, record);
    preferences.extend(glint_linux::native_adapters(&session));
    preferences.extend(glint_macos::native_adapters(&session));

    let ipc = match manager() {
        Some(manager) => CoreIpc::new().with_manager(manager),
        None => CoreIpc::new(),
    };
    let observer = ipc.clone();
    let switched = slideshows.clone();
    let signal = ShutdownSignal::new();
    let requests = stop_requests(&session, &signal);
    let backend: Box<dyn SurfaceBackend> = if args.leave {
        // Nothing is shown while Glint undoes what it did to the desktop.
        Box::new(HeadlessBackend::new())
    } else {
        surface_backend(&session)
    };
    let mut runtime = native_runtime(adapter, preferences, backend, RuntimeOptions::resolve());
    let system = glint_windows::system_backend(&session)
        .or_else(|| glint_linux::system_backend(&session))
        .or_else(|| glint_macos::system_backend(&session));
    if let Some(system) = system {
        runtime = runtime.with_system(system);
    }
    let mut runtime = runtime.with_observer(move |event| {
        say(event);
        observer.observe(event);
        // With its surfaces off, Glint leaves the wallpaper alone as well.
        match event.surfaces_switched() {
            Some(false) => switched.iter().for_each(SlideshowControl::pause),
            Some(true) => switched.iter().for_each(SlideshowControl::resume),
            None => {}
        }
    });
    let surfaces = runtime.panic_switch();
    let paths = match runtime.start() {
        Ok(ready) => {
            ipc.publish_ready(ready);
            if cfg!(feature = "packaged") && !args.leave {
                follow_startup_setting(&session, ready);
            }
            ready.paths.clone()
        }
        Err(error) => {
            if error.code() == ErrorCode::AlreadyRunning
                && let Some(intent) = &args.intent
                && let Ok(paths) = GlintPaths::resolve()
            {
                return deliver(&paths, intent);
            }
            if error.code() == ErrorCode::AlreadyRunning {
                let pid = error
                    .owner()
                    .map_or_else(|| "unknown".to_owned(), |owner| owner.pid.to_string());
                say(format_args!(
                    "already-running pid={pid} ipc={}",
                    running_instance_state()
                ));
                return Some(ExitCode::from(EXIT_ALREADY_RUNNING));
            }
            report_error(&error);
            return Some(ExitCode::from(EXIT_FAILURE));
        }
    };

    let (operations, inbox) = operation_channel();
    let server = match ipc.serve_with_operations(&paths, &signal, operations) {
        Ok(server) => server,
        Err(error) => {
            // A core nobody can reach is not reported as running.
            report_error(&error);
            let _ = runtime.shutdown(ShutdownReason::Requested);
            return Some(ExitCode::from(EXIT_FAILURE));
        }
    };
    say(format_args!("ipc listening {}", server.endpoint()));

    // This process has the data root to itself now.
    let mut left = true;
    if let Some(slideshows) = slideshows {
        if let Err(error) = slideshows.continue_saved() {
            say(format_args!("error the slideshow did not go on: {error}"));
        }
        if args.leave
            && let Err(error) = slideshows.stop()
        {
            say(format_args!("error a wallpaper did not come back: {error}"));
            left = false;
        }
    }

    // Kept until the core stops. Without them the surfaces can still be closed
    // by stopping the core, and `glint safe-mode` turns safe mode on.
    let recover = surfaces.clone();
    let _shortcuts = [
        (
            GlobalShortcut::register(PANIC_SHORTCUT, move || surfaces.press()),
            format!("{PANIC_SHORTCUT} switches all surfaces off and on"),
        ),
        (
            GlobalShortcut::register(RECOVERY_SHORTCUT, move || recover.recover()),
            format!("{RECOVERY_SHORTCUT} goes back to the default theme"),
        ),
    ]
    .map(|(shortcut, purpose)| {
        match &shortcut {
            Ok(_) => say(purpose),
            Err(error) => say(error),
        }
        shortcut
    });

    if args.once {
        signal.trigger(ShutdownReason::Requested);
    } else {
        let controlled = args.intent.is_none() && !cfg!(feature = "packaged");
        watch_stdin(signal.clone(), controlled);
    }
    if let Some(intent) = args.intent.clone() {
        let paths = paths.clone();
        // Through the same endpoint and checks as from another process.
        std::thread::spawn(move || deliver(&paths, &intent));
    }
    let outcome = runtime.run_serving(&signal, &inbox);
    // Subscribers receive every shutdown delta, then `closed`.
    ipc.close("the core stopped");
    server.stop();
    requests.finished();
    Some(match outcome {
        Ok(report) if report.is_clean() && left => ExitCode::from(EXIT_OK),
        Ok(report) => {
            report.errors.iter().for_each(report_error);
            ExitCode::from(EXIT_FAILURE)
        }
        Err(error) => {
            report_error(&error);
            ExitCode::from(EXIT_FAILURE)
        }
    })
}

/// The running instance's lifecycle state over IPC, or `unreachable`.
fn running_instance_state() -> String {
    GlintPaths::resolve()
        .ok()
        .and_then(|paths| probe_ipc(&paths).ok())
        .map_or_else(|| "unreachable".to_owned(), |status| status.lifecycle)
}
