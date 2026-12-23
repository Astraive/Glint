//! The bare `glint theme` (CLI-007): keys on a real pseudo-terminal choose and
//! activate a theme, Esc changes nothing, and without a terminal it never
//! waits and never changes anything.
//!
//! The pseudo-terminal tests run on Unix. On Windows the same key handling
//! is unit tested and only the refusal without a terminal runs here.
//!
//! Run with `cargo test -p glint-cli --test theme_chooser`.

mod support;

use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::json;
use support::home::Home;

const FIRST: &str = "dev.example.amber";
const SECOND: &str = "dev.example.basalt";

fn home() -> Home {
    let home = Home::new();
    for id in [FIRST, SECOND] {
        let dir = home.work().join(id);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("panel.html"),
            "<!doctype html><html><head></head><body>panel</body></html>",
        )
        .unwrap();
        let manifest = json!({
            "schemaVersion": 1,
            "kind": "theme",
            "id": id,
            "name": id,
            "version": "1.0.0",
            "author": { "name": "Fixture Author" },
            "license": "MIT",
            "compatibility": { "glint": ">=0.0.0", "platforms": ["windows", "linux", "macos"] },
            "renderer": { "kind": "glint-web", "entrypointVersion": 1 },
            "surfaces": { "panel": { "entry": "panel.html" } },
        });
        fs::write(dir.join("glint.json"), manifest.to_string()).unwrap();
        home.data(&["theme", "import", dir.to_str().unwrap()], "themeImport");
    }
    home.data(&["theme", "use", FIRST], "themeActivation");
    home
}

#[test]
fn without_a_terminal_it_is_refused_and_changes_nothing() {
    let home = home();
    let before = home.state();
    for args in [&["theme"][..], &["theme", "--lines"], &["theme", "--json"]] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_glint"))
            .args(args)
            .env("GLINT_HOME", home.root())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Keys that would choose something, and a pipe that stays open: a
        // chooser that read it would wait for more.
        let mut stdin = child.stdin.take().unwrap();
        let _ = stdin.write_all(b"\x1b[B\r2\n");
        assert_eq!(child.wait().unwrap().code(), Some(2), "{args:?}");
        drop(stdin);
    }
    assert_eq!(home.state(), before);
}

#[cfg(unix)]
mod terminal {
    use std::fs::{File, OpenOptions};
    use std::io::{Read, Write};
    use std::process::{Child, Command};
    use std::sync::mpsc::{self, Receiver};
    use std::thread;
    use std::time::{Duration, Instant};

    use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
    use rustix::termios::{Winsize, tcsetwinsize};

    use super::support::daemon::Daemon;
    use super::support::home::Home;
    use super::{FIRST, SECOND, home};

    const TIMEOUT: Duration = Duration::from_secs(30);

    /// `glint ARGS` with a pseudo-terminal for its input and output.
    struct Session {
        child: Child,
        keyboard: File,
        screen: Receiver<Vec<u8>>,
        seen: String,
    }

    impl Session {
        fn start(home: &Home, args: &[&str], term: &str) -> Self {
            let controller = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
            grantpt(&controller).unwrap();
            unlockpt(&controller).unwrap();
            let name = ptsname(&controller, Vec::new()).unwrap();
            let user = OpenOptions::new()
                .read(true)
                .write(true)
                .open(name.to_str().unwrap())
                .unwrap();
            tcsetwinsize(
                &user,
                Winsize {
                    ws_row: 24,
                    ws_col: 80,
                    ws_xpixel: 0,
                    ws_ypixel: 0,
                },
            )
            .unwrap();
            let child = Command::new(env!("CARGO_BIN_EXE_glint"))
                .args(args)
                .env("GLINT_HOME", home.root())
                .env("TERM", term)
                .stdin(user.try_clone().unwrap())
                .stdout(user.try_clone().unwrap())
                .stderr(user)
                .spawn()
                .unwrap();
            let keyboard = File::from(controller);
            let mut output = keyboard.try_clone().unwrap();
            let (send, screen) = mpsc::channel();
            thread::spawn(move || {
                let mut chunk = [0; 1024];
                // An error here is the other end closing.
                while let Ok(count @ 1..) = output.read(&mut chunk) {
                    if send.send(chunk[..count].to_vec()).is_err() {
                        break;
                    }
                }
            });
            Self {
                child,
                keyboard,
                screen,
                seen: String::new(),
            }
        }

        /// Wait until the text appears after everything waited for before.
        fn wait_for(&mut self, text: &str) {
            let end = Instant::now() + TIMEOUT;
            loop {
                if let Some(at) = self.seen.find(text) {
                    self.seen.drain(..at + text.len());
                    return;
                }
                let left = end.saturating_duration_since(Instant::now());
                match self.screen.recv_timeout(left) {
                    Ok(bytes) => self.seen.push_str(&String::from_utf8_lossy(&bytes)),
                    Err(error) => panic!("no {text:?} ({error}) in {:?}", self.seen),
                }
            }
        }

        fn press(&mut self, keys: &[u8]) {
            // A person needs longer than the program to read the next key.
            thread::sleep(Duration::from_millis(200));
            self.keyboard.write_all(keys).unwrap();
        }

        /// The exit code, once the program ended by itself.
        fn end(mut self) -> Option<i32> {
            let end = Instant::now() + TIMEOUT;
            loop {
                if let Some(status) = self.child.try_wait().unwrap() {
                    return status.code();
                }
                if Instant::now() > end {
                    let _ = self.child.kill();
                    panic!("still running after {:?}", self.seen);
                }
                thread::sleep(Duration::from_millis(20));
            }
        }
    }

    fn active(home: &Home) -> String {
        let list = home.data(&["theme", "list"], "themeList");
        list["packages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|package| package["active"] == true)
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn arrow_down_and_enter(home: &Home) {
        let mut session = Session::start(home, &["theme"], "xterm");
        session.wait_for("Esc changes nothing.");
        // The active one is marked in words and is where the keyboard starts.
        session.wait_for(&format!("> {FIRST} 1.0.0, active"));
        session.wait_for("official.default, comes with Glint");
        session.press(b"\x1b[B");
        session.wait_for(&format!("> {SECOND} 1.0.0"));
        session.wait_for("official.default, comes with Glint");
        session.press(b"\r");
        session.wait_for(&format!("active: {SECOND} 1.0.0 (profile default)"));
        assert_eq!(session.end(), Some(0));
        assert_eq!(active(home), SECOND);
    }

    #[test]
    fn keys_choose_and_activate_a_theme() {
        arrow_down_and_enter(&home());
    }

    #[test]
    fn the_choice_goes_through_a_running_core() {
        let home = home();
        let mut daemon = Daemon::start(&home.root());
        arrow_down_and_enter(&home);
        daemon.wait_for("operation theme-use");
        let (code, out) = daemon.stop();
        assert_eq!(code, Some(0), "{out}");
    }

    #[test]
    fn esc_changes_nothing() {
        let home = home();
        let before = home.state();
        let mut session = Session::start(&home, &["theme"], "xterm");
        session.wait_for("official.default, comes with Glint");
        session.press(b"\x1b[B");
        session.wait_for("official.default, comes with Glint");
        session.press(b"\x1b");
        session.wait_for("Nothing was changed.");
        assert_eq!(session.end(), Some(0));
        assert_eq!(home.state(), before);
    }

    #[test]
    fn the_line_mode_prints_once_and_reads_a_number() {
        let home = home();
        // Asked for, or because the terminal cannot move its cursor.
        for (args, term, id, number) in [
            (&["theme", "--lines"][..], "xterm", SECOND, "2"),
            (&["theme"][..], "dumb", FIRST, "1"),
        ] {
            let mut session = Session::start(&home, args, term);
            session.wait_for(&format!("1. {FIRST} 1.0.0"));
            session.wait_for(&format!("2. {SECOND} 1.0.0"));
            session.wait_for("Press Enter alone to change nothing.");
            session.press(b"9\n");
            session.wait_for("There is no theme 9.");
            session.wait_for("Press Enter alone to change nothing.");
            assert!(!session.seen.contains('\u{1b}'), "no cursor movement");
            session.press(format!("{number}\n").as_bytes());
            session.wait_for(&format!("active: {id} 1.0.0"));
            assert_eq!(session.end(), Some(0));
            assert_eq!(active(&home), id);
        }
        let before = home.state();
        for leave in [&b"\n"[..], b"\x1b\n"] {
            let mut session = Session::start(&home, &["theme", "--lines"], "xterm");
            session.wait_for("Press Enter alone to change nothing.");
            session.press(leave);
            session.wait_for("Nothing was changed.");
            assert_eq!(session.end(), Some(0));
        }
        assert_eq!(home.state(), before);
    }
}
