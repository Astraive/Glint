//! COR-012 with the real program: what a second `glint-daemon` does with an
//! opened file, a request for the manager and arguments that are not intents.

mod support;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use glint_storage::GlintPaths;
use support::{Daemon, glint_home, run_once};

const LISTENING: &str = "glint-daemon: ipc listening";

/// The fixture theme as a `.glint` file.
fn package(dir: &Path) -> PathBuf {
    let theme = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/package-fixtures/installable-panel");
    let archive = dir.join("Opened theme.glint");
    glint_package::pack_directory(&theme, &archive).unwrap();
    archive
}

fn stop(mut daemon: Daemon) -> String {
    daemon.stdin().write_all(b"shutdown\n").unwrap();
    let (code, out) = daemon.finish();
    assert_eq!(code, Some(0), "{out}");
    out
}

#[test]
fn a_second_launch_with_a_file_lets_the_running_core_import_it() {
    let home = glint_home();
    let files = tempfile::tempdir().unwrap();
    let archive = package(files.path());
    // It holds the lock but still boots, so the second launch has to wait.
    let mut core = Daemon::spawn(home.path());
    core.wait_for("stage acquire-instance");

    let mut second = Daemon::spawn_with(home.path(), &[archive.to_str().unwrap()]);
    second.wait_for("handed-over imported dev.example.installable");
    let (code, out) = second.finish();
    assert_eq!(code, Some(0), "{out}");
    assert!(!out.contains(LISTENING), "{out}");
    let out = stop(core);
    assert!(out.contains("operation theme-import"), "{out}");
}

#[test]
fn a_launch_with_a_file_becomes_the_core_when_none_runs() {
    let home = glint_home();
    let files = tempfile::tempdir().unwrap();
    let archive = package(files.path());
    let mut core = Daemon::spawn_with(home.path(), &[archive.to_str().unwrap()]);
    core.wait_for("handed-over imported dev.example.installable");
    // Nobody controls it through stdin, so it goes on when that closes; the
    // next launch finds it.
    core.close_stdin();
    let second = run_once(home.path(), &["--use", "dev.example.installable"]);
    let stdout = String::from_utf8_lossy(&second.stdout);
    assert_eq!(second.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("handed-over using dev.example.installable"),
        "{stdout}"
    );
    assert!(!stdout.contains(LISTENING), "{stdout}");

    let paths = GlintPaths::under_root(home.path()).unwrap();
    let mut client = glint_ipc::Client::connect(&paths).unwrap();
    assert!(client.shutdown().unwrap());
    let (code, out) = core.finish();
    assert_eq!(code, Some(0), "{out}");
}

#[test]
fn a_hostile_argument_is_refused_before_anything_starts() {
    let home = glint_home();
    let root = home.path().join("root");
    for hostile in [
        &["https://example.com/theme.glint"][..],
        &["glint-app:import"],
        &["\\\\server\\share\\theme.glint"],
        &["./setup.exe"],
        &["--use", "x & calc.exe"],
        &["--once", "./theme.glint"],
    ] {
        let output = run_once(&root, hostile);
        assert_eq!(output.status.code(), Some(2), "{hostile:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("GLINT_CORE_INTENT_REJECTED"), "{stderr}");
        assert!(!root.exists(), "{hostile:?} started a core");
    }
}

/// `glint-desktop` next to the core is only opened, never given an argument.
/// Another name of this program stands in for it: started without arguments it finds
/// the running core and ends.
#[test]
fn the_core_opens_the_manager_installed_next_to_it() {
    let home = glint_home();
    // Links, not copies: another test's child could still hold a copy open.
    let bin = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let program = |name: &str| {
        let path = bin
            .path()
            .join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        std::fs::hard_link(env!("CARGO_BIN_EXE_glint-daemon"), &path).unwrap();
        path
    };
    let daemon = program("glint-daemon");
    let run = |args: &[&str]| {
        let mut command = Command::new(&daemon);
        command
            .args(args)
            .env("GLINT_HOME", home.path())
            .env("GLINT_SURFACES", "off");
        command
    };
    let mut core = run(&[])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let paths = GlintPaths::under_root(home.path()).unwrap();
    while !paths.ipc_endpoint_file().exists() {
        assert!(core.try_wait().unwrap().is_none(), "the core stopped");
        std::thread::sleep(Duration::from_millis(50));
    }
    // No manager is installed yet.
    let without = run(&["--manager"]).stdin(Stdio::null()).output().unwrap();
    let stdout = String::from_utf8_lossy(&without.stdout);
    assert_eq!(without.status.code(), Some(1), "{stdout}");
    assert!(
        stdout.contains("no manager that can be started"),
        "{stdout}"
    );

    program("glint-desktop");
    let opened = run(&["glint-app:manager"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&opened.stdout);
    assert_eq!(opened.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("handed-over opened the manager"),
        "{stdout}"
    );

    drop(core.stdin.take());
    assert!(core.wait().unwrap().success());
}
