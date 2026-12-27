//! The preview's pages over HTTP, for this computer only.
//!
//! Small on purpose: one request per connection, `GET` and `POST`, nothing that
//! depends on the network. Two kinds of host names reach it, and a request for
//! any other is refused, so a web page elsewhere cannot use it by pointing a name
//! at this computer:
//!
//! - `127.0.0.1:PORT`, the stage, below the secret part of the address. It may
//!   only be asked to do something by its own page (`Origin`).
//! - `p<digest>.localhost:PORT`, the files of one theme; `p<digest>-N.localhost`
//!   for a surface that was loaded again after a crash.

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use glint_platform::Accessibility;
use glint_renderer::CONTENT_SECURITY_POLICY;
use glint_surfaces::DismissTrigger;
use serde::Deserialize;
use serde_json::Value;

use crate::PlatformProfile;
use crate::engine::{Asset, EngineHandle, SCRIPT_PATH};

/// How long a browser may take to send its request or to take the answer.
const PATIENCE: Duration = Duration::from_secs(5);
const MAX_HEAD: usize = 16 * 1024;
/// A bridge request with the JSON around it, in which each byte may be escaped.
const MAX_BODY: usize = 512 * 1024;
/// How often a stream says that it is still there.
const HEARTBEAT: Duration = Duration::from_secs(5);

const STAGE_PAGE: &str = include_str!("stage/index.html");
const STAGE_SCRIPT: &str = include_str!("stage/stage.js");
const STAGE_STYLE: &str = include_str!("stage/stage.css");

/// Answers requests until `stop` is set and one more connection arrives.
pub(crate) fn serve(
    listener: &TcpListener,
    key: &str,
    engine: &EngineHandle,
    stop: &Arc<AtomicBool>,
) {
    let Ok(address) = listener.local_addr() else {
        return;
    };
    let port = address.port();
    for stream in listener.incoming() {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let Ok(stream) = stream else { continue };
        let (key, engine) = (key.to_owned(), engine.clone());
        thread::spawn(move || {
            // A browser that goes away is nobody's problem.
            let _ = answer(stream, port, &key, &engine);
        });
    }
}

struct Request {
    method: String,
    target: String,
    host: String,
    origin: String,
    /// Which site a browser says the request comes from; empty from others.
    site: String,
    body: Vec<u8>,
}

fn read_request(stream: &mut TcpStream) -> io::Result<Option<Request>> {
    let mut head = Vec::new();
    let mut buffer = [0; 4096];
    let end = loop {
        if let Some(end) = head.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
            break end;
        }
        let read = stream.read(&mut buffer)?;
        if read == 0 || head.len() > MAX_HEAD {
            return Ok(None);
        }
        head.extend_from_slice(&buffer[..read]);
    };
    let mut body = head.split_off(end + 4);
    let Ok(head) = String::from_utf8(head) else {
        return Ok(None);
    };
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(target)) = (first.next(), first.next()) else {
        return Ok(None);
    };
    let headers: Vec<(&str, &str)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim(), value.trim()))
        .collect();
    let header = |wanted: &str| {
        headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(wanted))
            .map_or("", |(_, value)| *value)
    };
    let length: usize = header("Content-Length").parse().unwrap_or(0);
    if length > MAX_BODY {
        return Ok(None);
    }
    while body.len() < length {
        let read = stream.read(&mut buffer)?;
        if read == 0 {
            return Ok(None);
        }
        body.extend_from_slice(&buffer[..read]);
    }
    body.truncate(length);
    Ok(Some(Request {
        method: method.to_owned(),
        target: target.to_owned(),
        host: header("Host").to_owned(),
        origin: header("Origin").to_owned(),
        site: header("Sec-Fetch-Site").to_owned(),
        body,
    }))
}

fn write(
    stream: &mut TcpStream,
    status: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> io::Result<()> {
    let mut head = format!("HTTP/1.1 {status}\r\nConnection: close\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn refuse(stream: &mut TcpStream, status: &str) -> io::Result<()> {
    write(stream, status, &[("Content-Type", "text/plain")], b"")
}

fn answer(mut stream: TcpStream, port: u16, key: &str, engine: &EngineHandle) -> io::Result<()> {
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let Some(request) = read_request(&mut stream)? else {
        return refuse(&mut stream, "400 Bad Request");
    };
    let Some(name) = request.host.strip_suffix(&format!(":{port}")) else {
        return refuse(&mut stream, "403 Forbidden");
    };
    if let Some(theme) = name.strip_suffix(".localhost") {
        return theme_page(&mut stream, &request, theme, port, engine);
    }
    if name != "127.0.0.1" {
        return refuse(&mut stream, "403 Forbidden");
    }
    let path = request
        .target
        .strip_prefix('/')
        .and_then(|rest| rest.strip_prefix(key))
        .and_then(|rest| rest.strip_prefix('/'));
    let Some(path) = path.map(str::to_owned) else {
        return refuse(&mut stream, "404 Not Found");
    };
    match request.method.as_str() {
        "GET" => stage_page(stream, &path, port, engine),
        "POST" if request.origin == format!("http://127.0.0.1:{port}") => {
            let done = perform(&path, &request.body, engine).is_some();
            refuse(&mut stream, if done { "200 OK" } else { "400 Bad Request" })
        }
        "POST" => refuse(&mut stream, "403 Forbidden"),
        _ => refuse(&mut stream, "405 Method Not Allowed"),
    }
}

/// The value of `name` in a query.
fn query<'a>(target: &'a str, name: &str) -> Option<&'a str> {
    let (_, query) = target.split_once('?')?;
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(found, _)| *found == name)
        .map(|(_, value)| value)
}

fn theme_page(
    stream: &mut TcpStream,
    request: &Request,
    theme: &str,
    port: u16,
    engine: &EngineHandle,
) -> io::Result<()> {
    if request.method != "GET" {
        return refuse(stream, "405 Method Not Allowed");
    }
    let target = request.target.strip_prefix('/').unwrap_or_default();
    let path = target.split('?').next().unwrap_or_default().to_owned();
    let frame = query(target, "frame").and_then(|frame| frame.parse().ok());
    // Each time a frame's script is read, the frame gets a new page on the bridge
    // and the one before is over. No other site may cause that.
    if path == SCRIPT_PATH && !matches!(request.site.as_str(), "" | "same-origin") {
        return refuse(stream, "403 Forbidden");
    }
    let theme = theme.to_owned();
    // The one difference to a native host: the stage frames the page.
    let policy = CONTENT_SECURITY_POLICY.replace(
        "frame-ancestors 'none'",
        &format!("frame-ancestors http://127.0.0.1:{port}"),
    );
    match engine.ask(move |engine| engine.asset(&theme, &path, frame)) {
        Some(Asset::File(answer)) => {
            let status = format!("{} {}", answer.status, answer.status_text());
            let headers = answer.headers().map(|(name, value)| match name {
                "Content-Security-Policy" => (name, policy.as_str()),
                _ => (name, value),
            });
            write(stream, &status, &headers, &answer.body)
        }
        Some(Asset::Script(script)) => write(
            stream,
            "200 OK",
            &[
                ("Content-Type", "text/javascript; charset=utf-8"),
                ("Content-Security-Policy", &policy),
                ("X-Content-Type-Options", "nosniff"),
                ("Cross-Origin-Resource-Policy", "same-origin"),
                ("Cache-Control", "no-store"),
            ],
            script.as_bytes(),
        ),
        _ => refuse(stream, "403 Forbidden"),
    }
}

fn stage_page(
    mut stream: TcpStream,
    path: &str,
    port: u16,
    engine: &EngineHandle,
) -> io::Result<()> {
    // Frames stay on theme origins of this server, whoever navigates them.
    let policy = format!(
        "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; \
         frame-src http://*.localhost:{port}; base-uri 'none'; form-action 'none'; \
         frame-ancestors 'none'"
    );
    let page = |stream: &mut TcpStream, content_type: &str, body: &[u8]| {
        let headers = [
            ("Content-Type", content_type),
            ("Content-Security-Policy", policy.as_str()),
            ("X-Content-Type-Options", "nosniff"),
            ("Referrer-Policy", "no-referrer"),
            ("Cross-Origin-Opener-Policy", "same-origin"),
            ("Cross-Origin-Resource-Policy", "same-origin"),
            ("Cache-Control", "no-store"),
        ];
        write(stream, "200 OK", &headers, body)
    };
    match path.split('?').next().unwrap_or_default() {
        "" => page(
            &mut stream,
            "text/html; charset=utf-8",
            STAGE_PAGE.as_bytes(),
        ),
        "stage.js" => page(
            &mut stream,
            "text/javascript; charset=utf-8",
            STAGE_SCRIPT.as_bytes(),
        ),
        "stage.css" => page(
            &mut stream,
            "text/css; charset=utf-8",
            STAGE_STYLE.as_bytes(),
        ),
        "state" => {
            let state = engine
                .ask(|engine| engine.state())
                .unwrap_or_default()
                .to_string();
            page(&mut stream, "application/json", state.as_bytes())
        }
        "events" => {
            let needs = Accessibility {
                reduced_motion: query(path, "motion") == Some("reduce"),
                more_contrast: query(path, "contrast") == Some("more"),
                ..Accessibility::default()
            };
            let light = query(path, "scheme") == Some("light");
            events(stream, needs, light, engine)
        }
        _ => refuse(&mut stream, "404 Not Found"),
    }
}

/// The stream that tells the stage what to show, until one side ends it.
fn events(
    mut stream: TcpStream,
    needs: Accessibility,
    light: bool,
    engine: &EngineHandle,
) -> io::Result<()> {
    stream.write_all(
        b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/event-stream\r\n\
          X-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\n\r\n",
    )?;
    let (sender, inbox) = mpsc::channel();
    engine.ask(move |engine| engine.open_stage(sender, needs, light));
    loop {
        match inbox.recv_timeout(HEARTBEAT) {
            Ok(event) => stream.write_all(event.as_bytes())?,
            // Fails when nobody listens any more.
            Err(RecvTimeoutError::Timeout) => stream.write_all(b":\n\n")?,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
        stream.flush()?;
    }
}

#[derive(Deserialize)]
struct Message {
    frame: u64,
    text: String,
}

#[derive(Deserialize)]
struct Needs {
    motion: bool,
    contrast: bool,
    text: u16,
}

#[derive(Deserialize)]
struct Crash {
    frame: u64,
}

#[derive(Deserialize)]
struct Toggle {
    desktop: usize,
    surface: String,
}

#[derive(Deserialize)]
struct Dismiss {
    desktop: usize,
    trigger: String,
}

/// What the stage asks for. `None` when it is no such thing.
fn perform(path: &str, body: &[u8], engine: &EngineHandle) -> Option<()> {
    let value: Value = serde_json::from_slice(body).ok()?;
    match path {
        "message" => {
            let Message { frame, text } = serde_json::from_value(value).ok()?;
            engine.ask(move |engine| engine.message(frame, &text))
        }
        "dropped" => {
            let texts = value.as_u64()?;
            engine.ask(move |engine| engine.dropped(texts))
        }
        "crash" => {
            let Crash { frame } = serde_json::from_value(value).ok()?;
            engine.ask(move |engine| engine.crashed(frame, Instant::now()))
        }
        "toggle" => {
            let Toggle { desktop, surface } = serde_json::from_value(value).ok()?;
            engine.ask(move |engine| engine.show(desktop, &surface, None))
        }
        "dismiss" => {
            let Dismiss { desktop, trigger } = serde_json::from_value(value).ok()?;
            let trigger = DismissTrigger::from_name(&trigger)?;
            engine.ask(move |engine| engine.dismiss(desktop, trigger))
        }
        "platform" => {
            let platform = PlatformProfile::find(value.as_str()?).ok()?;
            engine.ask(move |engine| engine.set_platform(platform))
        }
        "simulate" => {
            let simulate = value.as_bool()?;
            engine.ask(move |engine| engine.set_actions(simulate))
        }
        "needs" => {
            let Needs {
                motion,
                contrast,
                text,
            } = serde_json::from_value(value).ok()?;
            let needs = Accessibility {
                reduced_motion: motion,
                more_contrast: contrast,
                text_percent: text,
                ..Accessibility::default()
            };
            engine.ask(move |engine| engine.set_needs(needs))
        }
        "step" => engine.ask(|engine| engine.next_reading()),
        _ => None,
    }
}
