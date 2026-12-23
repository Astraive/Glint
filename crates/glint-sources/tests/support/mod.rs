//! A fixture for remote sources: an HTTP proxy on this computer that answers
//! for the hosts in [`HOSTS`] itself, over real TLS. Nothing leaves the
//! computer, and the code under test uses the addresses, certificates and
//! redirects of real servers.
//!
//! The certificates in `tls/` were made for this fixture with OpenSSL and are
//! valid for a hundred years. `server-key.pem` is no secret: only a client
//! that is told to trust `root.pem` accepts the server, and the key of that
//! authority was deleted, so it can never vouch for anything else.
//!
//! Shared with `glint-registry` and the CLI.

#![allow(dead_code)]

pub mod repository;

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};

/// The hosts the certificate is for. The fixture answers for any other host
/// with the same certificate, which a client must refuse.
pub const HOSTS: &[&str] = &[
    "github.com",
    "raw.githubusercontent.com",
    "gitlab.com",
    "library.example",
    "downloads.example",
];

/// The certificate authority to trust, as PEM.
pub const ROOT: &str = include_str!("tls/root.pem");
const SERVER: &[u8] = include_bytes!("tls/server.pem");
const SERVER_KEY: &[u8] = include_bytes!("tls/server-key.pem");

/// What to answer.
#[derive(Clone)]
pub enum Reply {
    /// 200 with a body, and an `ETag` that `If-None-Match` is compared to.
    Body(Vec<u8>, Option<String>),
    /// An empty answer with this status.
    Status(u16),
    /// 302 to this address.
    Redirect(String),
    /// 200 that says it has more bytes than it sends before it closes.
    Truncated(Vec<u8>),
    /// 200 with a body that has no announced length and does not end.
    Endless,
    /// Nothing, until the client gives up.
    Silence,
    /// 200 with this body to a `POST`.
    Posted(Vec<u8>),
}

impl Reply {
    pub fn body(bytes: impl Into<Vec<u8>>) -> Self {
        Reply::Body(bytes.into(), None)
    }

    pub fn tagged(bytes: impl Into<Vec<u8>>, etag: &str) -> Self {
        Reply::Body(bytes.into(), Some(format!("\"{etag}\"")))
    }
}

/// A Git repository to serve with the real `git upload-pack`.
#[derive(Clone)]
struct Git {
    dir: PathBuf,
    /// The `Authorization` header to insist on.
    authorization: Option<String>,
}

#[derive(Default)]
struct State {
    /// `host/path` of every repository.
    repositories: Mutex<HashMap<String, Git>>,
    /// `host/path[?query]` to its answer; everything else is 404.
    routes: Mutex<HashMap<String, Reply>>,
    /// Answers that count before those, once.
    once: Mutex<HashMap<String, Reply>>,
    /// The head and body of every request, with `host/path[?query]` in front.
    requests: Mutex<Vec<(String, String)>>,
    stopped: AtomicBool,
}

pub struct Internet {
    address: SocketAddr,
    tls: Arc<ServerConfig>,
    state: Arc<State>,
    listener: Option<JoinHandle<()>>,
    /// [`ROOT`] as DER.
    pub root_der: Vec<u8>,
}

impl Internet {
    pub fn new() -> Self {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let tls = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from_pem_slice(SERVER).unwrap()],
                PrivateKeyDer::from_pem_slice(SERVER_KEY).unwrap(),
            )
            .unwrap();
        let mut internet = Self {
            address: ([127, 0, 0, 1], 0).into(),
            tls: Arc::new(tls),
            state: Arc::default(),
            listener: None,
            root_der: CertificateDer::from_pem_slice(ROOT.as_bytes())
                .unwrap()
                .to_vec(),
        };
        internet.connect();
        internet
    }

    /// Listen, on the port of before after a [`disconnect`](Self::disconnect).
    pub fn connect(&mut self) {
        let listener = TcpListener::bind(self.address).unwrap();
        self.address = listener.local_addr().unwrap();
        self.state.stopped.store(false, Ordering::SeqCst);
        let state = Arc::clone(&self.state);
        let tls = Arc::clone(&self.tls);
        self.listener = Some(thread::spawn(move || {
            for stream in listener.incoming() {
                if state.stopped.load(Ordering::SeqCst) {
                    return;
                }
                let (state, tls) = (Arc::clone(&state), Arc::clone(&tls));
                // A client that hangs up is part of the tests.
                thread::spawn(move || stream.and_then(|stream| serve(stream, tls, &state)));
            }
        }));
    }

    /// Close the port: from now on every connection is refused.
    pub fn disconnect(&mut self) {
        if let Some(listener) = self.listener.take() {
            self.state.stopped.store(true, Ordering::SeqCst);
            let _ = TcpStream::connect(self.address);
            listener.join().unwrap();
        }
    }

    /// The proxy's address.
    pub fn proxy(&self) -> String {
        format!("http://{}", self.address)
    }

    /// Answer `https://<address>` with `reply` from now on.
    pub fn serve(&self, address: &str, reply: Reply) {
        self.state
            .routes
            .lock()
            .unwrap()
            .insert(address.to_owned(), reply);
    }

    /// Answer the next request for `https://<address>` with `reply`.
    pub fn serve_once(&self, address: &str, reply: Reply) {
        let mut once = self.state.once.lock().unwrap();
        once.insert(address.to_owned(), reply);
    }

    /// Be a Git server for `https://<address>` with the repository in `dir`,
    /// for those who send `authorization` if there is one.
    pub fn serve_git(&self, address: &str, dir: &Path, authorization: Option<&str>) {
        let git = Git {
            dir: dir.to_owned(),
            authorization: authorization.map(str::to_owned),
        };
        let mut repositories = self.state.repositories.lock().unwrap();
        repositories.insert(address.to_owned(), git);
    }

    /// The addresses requested so far, in order; clears the list.
    pub fn requests(&self) -> Vec<String> {
        self.heads().into_iter().map(|(target, _)| target).collect()
    }

    /// Like [`requests`](Self::requests), with each request's head and body.
    pub fn heads(&self) -> Vec<(String, String)> {
        std::mem::take(&mut self.state.requests.lock().unwrap())
    }
}

impl Drop for Internet {
    fn drop(&mut self) {
        self.disconnect();
    }
}

/// Everything up to the empty line that ends a request's head.
fn read_head(stream: &mut impl Read) -> io::Result<String> {
    let mut head = Vec::new();
    let mut byte = [0_u8];
    while !head.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte)?;
        head.push(byte[0]);
    }
    String::from_utf8(head).map_err(io::Error::other)
}

fn serve(mut stream: TcpStream, tls: Arc<ServerConfig>, state: &State) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    stream.set_write_timeout(Some(Duration::from_secs(30)))?;
    let connect = read_head(&mut stream)?;
    let host = connect
        .strip_prefix("CONNECT ")
        .and_then(|rest| rest.split(':').next())
        .ok_or_else(|| io::Error::other("only CONNECT is served"))?
        .to_owned();
    stream.write_all(b"HTTP/1.1 200 Connected\r\n\r\n")?;

    let connection = ServerConnection::new(tls).map_err(io::Error::other)?;
    let mut stream = StreamOwned::new(connection, stream);
    let head = read_head(&mut stream)?;
    let length = header(&head, "content-length").and_then(|length| length.parse().ok());
    let mut body = vec![0; length.unwrap_or(0)];
    stream.read_exact(&mut body)?;
    let path = head.split(' ').nth(1).unwrap_or_default();
    let target = format!("{host}{path}");
    let request = format!("{head}{}", String::from_utf8_lossy(&body));
    let once = state.once.lock().unwrap().remove(&target);
    let reply = once.or_else(|| state.routes.lock().unwrap().get(&target).cloned());
    let git = state
        .repositories
        .lock()
        .unwrap()
        .iter()
        .find_map(|(address, git)| {
            let service = target.strip_prefix(address)?;
            Some((git.clone(), service.to_owned()))
        });
    state.requests.lock().unwrap().push((target, request));
    let reply = match (reply, git) {
        (Some(reply), _) => reply,
        (None, Some((git, service))) => upload_pack(&git, &service, &head, &body)?,
        (None, None) => Reply::Status(404),
    };

    match reply {
        Reply::Posted(bytes) if head.starts_with("POST ") => {
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
                bytes.len()
            )?;
            stream.write_all(&bytes)?;
        }
        Reply::Posted(_) => stream.write_all(b"HTTP/1.1 405 Fixture\r\n\r\n")?,
        Reply::Body(bytes, etag) => {
            let known = header(&head, "if-none-match");
            if etag.is_some() && known == etag {
                stream.write_all(b"HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n")?;
            } else {
                let etag = etag.map_or_else(String::new, |etag| format!("ETag: {etag}\r\n"));
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n{etag}\r\n",
                    bytes.len()
                )?;
                stream.write_all(&bytes)?;
            }
        }
        Reply::Status(status) => write!(
            stream,
            "HTTP/1.1 {status} Fixture\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
        )?,
        Reply::Redirect(location) => write!(
            stream,
            "HTTP/1.1 302 Found\r\nConnection: close\r\nLocation: {location}\r\n\
             Content-Length: 0\r\n\r\n"
        )?,
        Reply::Truncated(bytes) => {
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
                bytes.len() + 1000
            )?;
            stream.write_all(&bytes)?;
        }
        Reply::Endless => {
            stream.write_all(
                b"HTTP/1.1 200 OK\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n",
            )?;
            // Ends when the client hangs up.
            loop {
                stream.write_all(b"1000\r\n")?;
                stream.write_all(&[0; 0x1000])?;
                stream.write_all(b"\r\n")?;
            }
        }
        Reply::Silence => {
            let mut byte = [0];
            let _ = stream.read(&mut byte);
        }
    }
    stream.conn.send_close_notify();
    stream.flush()?;
    // Let the client read everything before the socket goes away.
    stream.sock.shutdown(std::net::Shutdown::Write)?;
    let _ = stream.sock.read(&mut [0; 64]);
    Ok(())
}

/// The two services of a Git server, answered by `git upload-pack`.
fn upload_pack(git: &Git, service: &str, head: &str, body: &[u8]) -> io::Result<Reply> {
    if git.authorization.is_some() && header(head, "authorization") != git.authorization {
        return Ok(Reply::Status(401));
    }
    let advertise = service == "/info/refs?service=git-upload-pack";
    if !advertise && service != "/git-upload-pack" {
        return Ok(Reply::Status(404));
    }
    let mut command = repository::git(&git.dir);
    if let Some(version) = header(head, "git-protocol") {
        command.env("GIT_PROTOCOL", version);
    }
    command.args(["upload-pack", "--stateless-rpc"]);
    if advertise {
        command.arg("--advertise-refs");
    }
    let mut child = command
        .arg(".")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    child.stdin.take().expect("piped").write_all(body)?;
    let answer = child.wait_with_output()?.stdout;
    Ok(if advertise {
        Reply::body([b"001e# service=git-upload-pack\n0000", answer.as_slice()].concat())
    } else {
        Reply::Posted(answer)
    })
}

/// The value of the header `name` (lowercase) in a request's head.
pub fn header(head: &str, name: &str) -> Option<String> {
    head.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case(name)
            .then(|| value.trim().to_owned())
    })
}
