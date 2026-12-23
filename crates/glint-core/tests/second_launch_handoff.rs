//! COR-012: a second launch hands its intent to the running core and changes
//! nothing itself. Everything runs in this process over the real local IPC;
//! `apps/daemon/tests/handoff.rs` does the same with the real program.

mod support;

use std::ffi::OsString;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use glint_core::{
    CoreIpc, HandoffError, InstanceLock, IntentError, LaunchIntent, MANAGER_LINK, ManagerProgram,
    RuntimeOptions, ShutdownReason, ShutdownSignal, describe, hand_over, headless_runtime,
    operation_channel,
};
use glint_ipc::ErrorCode as IpcCode;
use support::{Home, write_theme};

const WAIT: Duration = Duration::from_secs(30);

fn parse(args: &[&str]) -> Result<Option<LaunchIntent>, IntentError> {
    let args: Vec<OsString> = args.iter().map(OsString::from).collect();
    LaunchIntent::parse(&args)
}

/// A packed theme with this ID, named `NAME.glint`.
fn package(home: &Home, id: &str) -> PathBuf {
    let source = home.tmp.path().join(id);
    write_theme(&source, id, "1.0.0", &["panel"], &[]);
    let archive = home.tmp.path().join(format!("{id}.glint"));
    glint_package::pack_directory(&source, &archive).unwrap();
    archive
}

/// Runs `launch` while a core serves `home`, then stops the core. The core
/// holds its lock for `boot` before it can be reached.
fn with_core<T: Send + 'static>(
    home: &Home,
    ipc: &CoreIpc,
    boot: Duration,
    launch: impl FnOnce() -> T + Send + 'static,
) -> T {
    let mut runtime = headless_runtime(RuntimeOptions::with_paths(home.paths.clone()));
    ipc.publish_ready(runtime.start().unwrap());
    let signal = ShutdownSignal::new();
    let stop = signal.clone();
    let launched = thread::spawn(move || {
        let result = catch_unwind(AssertUnwindSafe(launch));
        stop.trigger(ShutdownReason::Requested);
        result
    });
    thread::sleep(boot);
    let (operations, inbox) = operation_channel();
    let server = ipc
        .serve_with_operations(&home.paths, &signal, operations)
        .unwrap();
    runtime.run_serving(&signal, &inbox).unwrap();
    ipc.close("stopped");
    server.stop();
    launched
        .join()
        .unwrap()
        .unwrap_or_else(|panic| resume_unwind(panic))
}

#[test]
fn the_running_core_imports_what_a_second_launch_opened() {
    let home = Home::new();
    let archive = package(&home, "dev.example.opened");
    let intent = parse(&[archive.to_str().unwrap()]).unwrap().unwrap();
    assert_eq!(intent, LaunchIntent::Import(archive));
    let ipc = CoreIpc::new();
    let paths = home.paths.clone();
    let hub = ipc.hub().clone();
    // The core needs half a second before it can be reached: the launch waits.
    let answers = with_core(&home, &ipc, Duration::from_millis(500), move || {
        let first = hand_over(&paths, &intent, WAIT).unwrap();
        // The answer comes after the change is published.
        assert_eq!(hub.snapshot().1.state.unwrap().installed_packages, 1);
        let again = hand_over(&paths, &intent, WAIT).unwrap();
        let used = hand_over(
            &paths,
            &LaunchIntent::Use("dev.example.opened@1.0.0".into()),
            WAIT,
        )
        .unwrap();
        [describe(&first), describe(&again), describe(&used)]
    });
    assert_eq!(
        answers,
        [
            "imported dev.example.opened 1.0.0",
            "dev.example.opened 1.0.0 was already installed",
            "using dev.example.opened 1.0.0",
        ]
    );
}

#[test]
fn the_core_checks_what_it_is_given_and_answers_with_its_own_error() {
    let home = Home::new();
    let fake = home.tmp.path().join("fake.glint");
    std::fs::write(&fake, "#!/bin/sh\necho hostile\n").unwrap();
    let paths = home.paths.clone();
    let missing = home.tmp.path().join("missing.glint");
    let ipc = CoreIpc::new();
    let hub = ipc.hub().clone();
    with_core(&home, &ipc, Duration::ZERO, move || {
        for intent in [
            LaunchIntent::Import(fake),
            LaunchIntent::Import(missing),
            // A path that the parser never lets through is refused again.
            LaunchIntent::Import("relative.glint".into()),
            LaunchIntent::Use("dev.example.absent".into()),
            // This core has no manager.
            LaunchIntent::OpenManager,
        ] {
            let error = hand_over(&paths, &intent, WAIT).unwrap_err();
            let HandoffError::Refused(error) = error else {
                panic!("{intent:?}: {error}");
            };
            assert_eq!(error.code(), IpcCode::OperationFailed, "{intent:?}");
        }
        assert_eq!(hub.snapshot().1.state.unwrap().installed_packages, 0);
    });
}

#[test]
fn a_manager_that_is_not_installed_is_a_typed_error() {
    let home = Home::new();
    let manager = ManagerProgram::new(home.tmp.path().join("no-manager"));
    let ipc = CoreIpc::new().with_manager(manager);
    let paths = home.paths.clone();
    let error = with_core(&home, &ipc, Duration::ZERO, move || {
        hand_over(&paths, &LaunchIntent::OpenManager, WAIT).unwrap_err()
    });
    let HandoffError::Refused(error) = error else {
        panic!("{error}");
    };
    assert_eq!(
        error.operation().unwrap().code,
        "GLINT_CORE_MANAGER_UNAVAILABLE"
    );
}

#[test]
fn a_core_that_stays_silent_is_reported_after_a_bounded_wait() {
    let home = Home::new();
    home.paths.ensure_dirs().unwrap();
    // Holds the data root like a core that hangs while it boots.
    let lock = InstanceLock::acquire(&home.paths).unwrap();
    let wait = Duration::from_millis(400);
    let started = Instant::now();
    let error = hand_over(&home.paths, &LaunchIntent::OpenManager, wait).unwrap_err();
    assert!(started.elapsed() >= wait);
    assert!(started.elapsed() < Duration::from_secs(20));
    assert_eq!(error.code(), "GLINT_CORE_HANDOFF_UNREACHABLE");
    assert!(error.to_string().contains("nothing was changed"), "{error}");
    drop(lock);

    // Without a core there is nobody to wait for, and none is started here.
    let error = hand_over(&home.paths, &LaunchIntent::OpenManager, WAIT).unwrap_err();
    assert_eq!(error, HandoffError::NoCore);
    assert!(!home.paths.database_file().exists());
}

#[test]
fn only_three_exact_intents_are_accepted() {
    assert_eq!(parse(&[]).unwrap(), None);
    for manager in ["--manager", MANAGER_LINK] {
        assert_eq!(parse(&[manager]).unwrap(), Some(LaunchIntent::OpenManager));
    }
    for theme in [
        "default",
        "dev.example.midnight",
        "dev.example.midnight@1.2.3-rc.1+b",
    ] {
        assert_eq!(
            parse(&["--use", theme]).unwrap(),
            Some(LaunchIntent::Use(theme.into()))
        );
    }
    let long = "a".repeat(201);
    for hostile in [
        &[""][..],
        &["--use"],
        &["--use", ""],
        &["--use", "--manager"],
        &["--use", "a; calc.exe"],
        &["--use", "../../etc/passwd"],
        &["--use", &long],
        &["--exec=calc.exe"],
        &["-c", "calc.exe"],
        &["--manager", "--exec"],
        &["theme.glint", "other.glint"],
        &["glint-app:manager/../import"],
        &["glint-app:import?path=/tmp/x.glint"],
        &["glint://p00000000000000000000000000000000/index.html"],
        &["https://example.com/theme.glint"],
        &["file:///tmp/theme.glint"],
        &["javascript:alert(1)"],
        &["\\\\server\\share\\theme.glint"],
        &["//server/share/theme.glint"],
        &["official/mono"],
        &["./setup.exe"],
        &["./theme.glint\nshutdown"],
        &["$(touch pwned).glint"],
    ] {
        let error = parse(hostile).expect_err(&format!("{hostile:?} was accepted"));
        assert!(
            error
                .to_string()
                .starts_with("GLINT_CORE_INTENT_REJECTED: "),
            "{error}"
        );
    }
}
