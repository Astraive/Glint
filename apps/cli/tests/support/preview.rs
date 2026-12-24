//! A running `glint theme preview` or `glint theme dev`, asked over HTTP.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

pub struct Running {
    child: Child,
    output: BufReader<ChildStdout>,
    pub data: Value,
}

impl Running {
    /// Starts `glint theme ARGS --json` in `folder` and waits for its answer.
    pub fn start(folder: &Path, args: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_glint"))
            .arg("theme")
            .args(args)
            .arg("--json")
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut text = String::new();
        // The envelope is printed with one member per line and ends with `}`.
        while text.is_empty() || !text.ends_with("\n}\n") {
            let read = output.read_line(&mut text).unwrap();
            assert_ne!(read, 0, "{args:?} ended: {text}");
        }
        let envelope: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(envelope["ok"], true, "{envelope}");
        assert_eq!(envelope["command"], format!("theme {}", args[0]));
        Self {
            child,
            output,
            data: envelope["data"].clone(),
        }
    }

    pub fn state(&self) -> Value {
        let url = self.data["url"].as_str().unwrap();
        let (host, path) = url
            .strip_prefix("http://")
            .and_then(|rest| rest.split_once('/'))
            .unwrap();
        let mut stream = TcpStream::connect(host).unwrap();
        write!(stream, "GET /{path}state HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        serde_json::from_str(answer.split_once("\r\n\r\n").unwrap().1).unwrap()
    }

    /// The state after the next build, whether it worked or not.
    pub fn after(&self, change: impl FnOnce()) -> Value {
        let before = self.state()["revision"].as_u64().unwrap();
        change();
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            let state = self.state();
            if state["revision"].as_u64().unwrap() > before {
                return state;
            }
            assert!(Instant::now() < end, "nothing happened: {state}");
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// The number of a surface's frame, new for each load.
    pub fn frame(state: &Value, surface: &str) -> u64 {
        let frames = state["desktops"][0]["frames"].as_array().unwrap();
        frames
            .iter()
            .find(|frame| frame["surface"] == surface)
            .unwrap_or_else(|| panic!("no frame {surface}: {state}"))["id"]
            .as_u64()
            .unwrap()
    }

    /// Presses Enter; the command ends by itself and prints nothing more.
    pub fn stop(mut self) {
        self.child.stdin.take().unwrap().write_all(b"\n").unwrap();
        assert!(self.child.wait().unwrap().success());
        let mut rest = String::new();
        self.output.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "");
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
