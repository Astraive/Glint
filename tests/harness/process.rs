//! Running the built `glint` and `glint-daemon` programs in a sandbox.

use std::env::consts::EXE_SUFFIX;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::Sandbox;

const READY: &str = "glint-daemon: ipc listening";
const TIMEOUT: Duration = Duration::from_secs(60);

/// Cargo exposes a binary's path only to its own package, so find it beside
/// this test (`target/<profile>/deps/`). Cargo builds both first: they may be
/// missing or stale, and `cargo test --workspace` builds them with the
/// test-only `fake-clock` feature.
fn program(name: &str) -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    let dir = DIR.get_or_init(|| {
        let test = std::env::current_exe().unwrap();
        let dir = test.parent().unwrap().parent().unwrap().to_owned();
        let status = Command::new(env!("CARGO"))
            .args(["build", "--locked", "-p", "glint-cli"])
            .args(["-p", "glint-daemon-app"])
            .args(dir.ends_with("release").then_some("--release"))
            .current_dir(crate::tests_dir())
            .status()
            .unwrap();
        assert!(status.success(), "building the Glint programs failed");
        dir
    });
    let program = dir.join(format!("{name}{EXE_SUFFIX}"));
    assert!(program.is_file(), "{} is missing", program.display());
    program
}

impl Sandbox {
    /// A command confined to this sandbox: Glint's state in `home/`, the
    /// working directory in `work/` and every variable that names one of the
    /// user's directories pointing at the empty `user/`.
    fn command(&self, name: &str) -> Command {
        let mut command = Command::new(program(name));
        command
            .current_dir(self.work())
            .env("GLINT_HOME", self.home())
            // Windows on the desktop of whoever runs the tests.
            .env("GLINT_SURFACES", "off");
        for variable in [
            "HOME",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_CACHE_HOME",
            "XDG_STATE_HOME",
            "XDG_RUNTIME_DIR",
        ] {
            command.env(variable, self.user());
        }
        command
    }

    /// Run `glint ARGS --json`; panics unless it succeeds with one JSON
    /// document on stdout and nothing on stderr.
    pub fn glint(&self, args: &[&str]) -> Value {
        let output = self
            .command("glint")
            .args(args)
            .arg("--json")
            .output()
            .unwrap();
        let stdout = String::from_utf8(output.stdout).unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success() && stderr.is_empty(),
            "glint {args:?}: {}\n{stdout}\n{stderr}",
            output.status
        );
        serde_json::from_str(&stdout).unwrap()
    }
}

/// A running `glint-daemon`, killed if the test ends without
/// [`stop`](Self::stop).
pub struct Core {
    child: Child,
}

impl Core {
    /// Start the core in the sandbox and wait until it serves IPC.
    pub fn start(sandbox: &Sandbox) -> Self {
        let child = sandbox
            .command("glint-daemon")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut core = Self { child };
        let stdout = core.child.stdout.take().unwrap();
        let (sender, ready) = mpsc::channel();
        // Keeps reading after the ready line so the core never blocks on a
        // full pipe.
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if line.starts_with(READY) {
                    let _ = sender.send(());
                }
            }
        });
        ready
            .recv_timeout(TIMEOUT)
            .expect("the core did not start serving IPC");
        core
    }

    /// Ask for a clean shutdown and check that it was one.
    pub fn stop(mut self) {
        writeln!(self.child.stdin.take().unwrap(), "shutdown").unwrap();
        let deadline = Instant::now() + TIMEOUT;
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(Instant::now() < deadline, "the core did not shut down");
            thread::sleep(Duration::from_millis(20));
        };
        assert!(status.success(), "glint-daemon: {status}");
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        // Already reaped after `stop`; both calls are then harmless.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
