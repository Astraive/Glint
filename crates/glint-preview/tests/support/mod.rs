//! A preview and a stage without a browser: it reads the event stream, loads the
//! pages of the frames and answers for them, over plain HTTP.

#![allow(dead_code, unused_imports)]

#[path = "../../../glint-package/tests/support/remove_packages.rs"]
mod remove_packages;

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use glint_preview::{CapabilityFixture, Preview, Theme};
use glint_sources::{LocalSource, PackageSource, ThemeSource};
use serde_json::{Value, json};

pub use remove_packages::remove_packages;

pub const ALL: &str = r#""surface.panel", "surface.launcher", "surface.workspace-switcher",
    "system.audio.read", "system.audio.write", "system.brightness.read", "system.brightness.write",
    "system.power.sleep", "system.power.shutdown", "desktop.workspaces.read", "desktop.workspaces.switch""#;

/// A folder with a theme of these surfaces. Each has a page, `NAME.html`, with a
/// script and a style of its own; `shared.css` belongs to all.
pub fn write_theme(folder: &Path, version: &str, surfaces: &[&str]) {
    let entries: Vec<String> = surfaces
        .iter()
        .map(|id| {
            let extra = match *id {
                "panel" => r#", "behavior": { "reserveWorkArea": true }"#,
                "launcher" => r#", "placement": { "width": 400, "height": 300 }"#,
                _ => "",
            };
            format!(r#""{id}": {{ "entry": "{id}.html"{extra} }}"#)
        })
        .collect();
    let manifest = format!(
        r#"{{
  "schemaVersion": 1, "kind": "theme", "id": "dev.example.fixture", "name": "Fixture",
  "version": "{version}", "author": {{ "name": "Fixture Author" }}, "license": "MIT",
  "compatibility": {{ "glint": ">=0.0.0", "platforms": ["windows", "linux", "macos"] }},
  "renderer": {{ "kind": "glint-web", "entrypointVersion": 1 }},
  "optionalCapabilities": [{ALL}],
  "surfaces": {{ {} }}
}}"#,
        entries.join(", ")
    );
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join("glint.json"), manifest).unwrap();
    fs::write(folder.join("shared.css"), "body { margin: 0 }").unwrap();
    for id in surfaces {
        fs::write(
            folder.join(format!("{id}.html")),
            format!("<!doctype html><title>{id}</title><link rel=\"stylesheet\" href=\"shared.css\"><p>{id}</p>"),
        )
        .unwrap();
    }
}

pub fn load(folder: &Path, staging: &Path) -> Theme {
    let source = ThemeSource::LocalDirectory {
        path: folder.to_owned(),
    };
    Theme::staged(LocalSource::new().stage(&source, staging).unwrap()).unwrap()
}

pub struct Answer {
    pub status: u16,
    pub head: String,
    pub body: String,
}

impl Answer {
    pub fn header(&self, name: &str) -> &str {
        self.head
            .lines()
            .filter_map(|line| line.split_once(": "))
            .find(|(found, _)| found.eq_ignore_ascii_case(name))
            .map_or("", |(_, value)| value)
    }
}

/// One request to the server at `port`, whatever `host` says.
pub fn request(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Answer {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let mut text = format!(
        "{method} {path} HTTP/1.1\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (name, value) in headers {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    text.push_str("\r\n");
    text.push_str(body);
    stream.write_all(text.as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    Answer {
        status: head.split(' ').nth(1).unwrap().parse().unwrap(),
        head: head.to_owned(),
        body: body.to_owned(),
    }
}

/// What the stage's script does, without drawing.
pub struct Stage {
    pub preview: Preview,
    pub port: u16,
    pub key: String,
    events: Receiver<(String, Value)>,
    requests: u32,
}

impl Stage {
    pub fn open(themes: Vec<Theme>, fixture: CapabilityFixture) -> Self {
        let preview = Preview::start(themes, fixture).unwrap();
        let rest = preview.url().strip_prefix("http://127.0.0.1:").unwrap();
        let (port, key) = rest.split_once('/').unwrap();
        let (port, key) = (port.parse().unwrap(), key.trim_end_matches('/').to_owned());
        let events = listen(port, &key);
        let stage = Self {
            preview,
            port,
            key,
            events,
            requests: 0,
        };
        // Every page starts again when a stage opens.
        stage.event("state");
        stage
    }

    /// The next event of this kind.
    pub fn event(&self, kind: &str) -> Value {
        loop {
            let (found, data) = self
                .events
                .recv_timeout(Duration::from_secs(20))
                .unwrap_or_else(|_| panic!("no {kind} event"));
            if found == kind {
                return data;
            }
        }
    }

    pub fn state(&self) -> Value {
        self.preview.state()
    }

    pub fn frame(&self, surface: &str) -> Value {
        self.state()["desktops"][0]["frames"]
            .as_array()
            .unwrap()
            .iter()
            .find(|frame| frame["surface"] == surface)
            .unwrap_or_else(|| panic!("no frame {surface}"))
            .clone()
    }

    pub fn get(&self, url: &str) -> Answer {
        let (host, path) = url
            .strip_prefix("http://")
            .and_then(|rest| rest.split_once('/'))
            .unwrap();
        request(self.port, "GET", &format!("/{path}"), &[("Host", host)], "")
    }

    pub fn post(&self, what: &str, body: Value) -> Answer {
        let own = format!("127.0.0.1:{}", self.port);
        let origin = format!("http://{own}");
        request(
            self.port,
            "POST",
            &format!("/{}/{what}", self.key),
            &[("Host", &own), ("Origin", &origin)],
            &body.to_string(),
        )
    }

    /// Loads a frame's page and its first script; the token the script holds.
    pub fn load(&self, frame: &Value) -> String {
        let url = frame["url"].as_str().unwrap();
        let page = self.get(url);
        assert_eq!(page.status, 200, "{url}");
        let script = page.body.split("src=\"").nth(1).unwrap();
        let script = script.split('"').next().unwrap();
        let origin = &url[..url[7..].find('/').unwrap() + 7];
        let script = self.get(&format!("{origin}{script}"));
        assert_eq!(script.status, 200);
        let token = script.body.split("let token = '").nth(1).unwrap();
        token.split('\'').next().unwrap().to_owned()
    }

    /// What the theme in `frame` gets for a request.
    pub fn call(&mut self, frame: &Value, token: &str, method: &str, params: Value) -> Value {
        self.requests += 1;
        let id = format!("test-{}", self.requests);
        let request = json!({ "version": 1, "requestId": id, "method": method, "params": params });
        let text = format!("glint.bridge {token} {request}");
        let sent = self.post("message", json!({ "frame": frame["id"], "text": text }));
        assert_eq!(sent.status, 200);
        loop {
            let event = self.event("frame");
            let text = event["text"].as_str().unwrap();
            let Ok(answer) = serde_json::from_str::<Value>(text) else {
                continue;
            };
            if answer["requestId"] == id.as_str() {
                assert_eq!(event["frame"], frame["id"]);
                return answer;
            }
        }
    }
}

fn listen(port: u16, key: &str) -> Receiver<(String, Value)> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        stream,
        "GET /{key}/events?motion=reduce HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"
    )
    .unwrap();
    let (sender, events) = mpsc::channel();
    thread::spawn(move || {
        let mut kind = String::new();
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else { return };
            if let Some(name) = line.strip_prefix("event: ") {
                kind = name.to_owned();
            } else if let Some(data) = line.strip_prefix("data: ") {
                let data = serde_json::from_str(data).unwrap();
                if sender.send((kind.clone(), data)).is_err() {
                    return;
                }
            }
        }
    });
    events
}
