//! A private message bus and stand-in services for it. The bus is the real
//! `dbus-daemon`; the services are synthetic, written for these tests, and say
//! nothing about the real NetworkManager, UPower, BlueZ or Plasma.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// A real `dbus-daemon` that only this test uses.
pub struct Bus {
    daemon: Child,
    pub address: String,
}

impl Bus {
    pub fn start() -> Self {
        Self::run("--session")
    }

    /// One that starts the services of the `.service` files in `dir`.
    pub fn with_services(dir: &Path) -> Self {
        let config = dir.join("bus.conf");
        let text = format!(
            "<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN\" \
             \"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\">\n\
             <busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen>\
             <servicedir>{}</servicedir><policy context=\"default\">\
             <allow send_destination=\"*\" eavesdrop=\"true\"/>\
             <allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>\n",
            dir.display()
        );
        std::fs::write(&config, text).unwrap();
        Self::run(&format!("--config-file={}", config.display()))
    }

    fn run(config: &str) -> Self {
        let mut daemon = Command::new("dbus-daemon")
            .args([config, "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("these tests need dbus-daemon");
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        Self {
            daemon,
            address: address.trim().to_owned(),
        }
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

/// A value to send.
#[derive(Clone)]
pub enum V {
    U(u32),
    B(bool),
    D(f64),
    S(String),
    Strings(Vec<String>),
    Map(Vec<(String, V)>),
}

impl From<&str> for V {
    fn from(text: &str) -> Self {
        Self::S(text.to_owned())
    }
}

impl V {
    fn signature(&self) -> &'static str {
        match self {
            Self::U(_) => "u",
            Self::B(_) => "b",
            Self::D(_) => "d",
            Self::S(_) => "s",
            Self::Strings(_) => "as",
            Self::Map(_) => "a{sv}",
        }
    }
}

#[derive(Default)]
struct Out(Vec<u8>);

impl Out {
    fn pad(&mut self, to: usize) {
        self.0.resize(self.0.len().next_multiple_of(to), 0);
    }
    fn u32(&mut self, value: u32) {
        self.pad(4);
        self.0.extend(value.to_le_bytes());
    }
    fn text(&mut self, text: &str) {
        self.u32(text.len() as u32);
        self.0.extend(text.as_bytes());
        self.0.push(0);
    }
    fn signature(&mut self, text: &str) {
        self.0.push(text.len() as u8);
        self.0.extend(text.as_bytes());
        self.0.push(0);
    }
    /// An array whose elements start at a multiple of `align`.
    fn array(&mut self, align: usize, fill: impl FnOnce(&mut Self)) {
        self.u32(0);
        let length_at = self.0.len() - 4;
        self.pad(align);
        let start = self.0.len();
        fill(self);
        let length = (self.0.len() - start) as u32;
        self.0[length_at..length_at + 4].copy_from_slice(&length.to_le_bytes());
    }
    fn map(&mut self, entries: &[(String, V)]) {
        self.array(8, |out| {
            for (key, value) in entries {
                out.pad(8);
                out.text(key);
                out.signature(value.signature());
                out.value(value);
            }
        });
    }
    fn value(&mut self, value: &V) {
        match value {
            V::U(value) => self.u32(*value),
            V::B(value) => self.u32(u32::from(*value)),
            V::D(value) => {
                self.pad(8);
                self.0.extend(value.to_le_bytes());
            }
            V::S(value) => self.text(value),
            V::Strings(values) => self.array(4, |out| values.iter().for_each(|v| out.text(v))),
            V::Map(entries) => self.map(entries),
        }
    }
}

fn message(kind: u8, fields: &[(u8, &str, V)], signature: &str, body: Out) -> Vec<u8> {
    let mut out = Out(vec![b'l', kind, 0, 1]);
    out.u32(body.0.len() as u32);
    out.u32(1);
    out.array(8, |out| {
        for (code, kind, value) in fields {
            out.pad(8);
            out.0.push(*code);
            out.signature(kind);
            out.value(value);
        }
        if !signature.is_empty() {
            out.pad(8);
            out.0.push(8);
            out.signature("g");
            out.signature(signature);
        }
    });
    out.pad(8);
    out.0.extend(body.0);
    out.0
}

/// A method call that arrived.
struct Call {
    serial: u32,
    sender: String,
    path: String,
    interface: String,
    member: String,
    argument: String,
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

/// Reads a message. Only the text fields and one text argument matter here.
fn read(stream: &mut UnixStream) -> Option<(u8, Call)> {
    let mut head = [0; 16];
    stream.read_exact(&mut head).ok()?;
    let (body, fields) = (u32_at(&head, 4) as usize, u32_at(&head, 12) as usize);
    let start = (16 + fields).next_multiple_of(8);
    let mut bytes = head.to_vec();
    bytes.resize(start + body, 0);
    stream.read_exact(&mut bytes[16..]).ok()?;
    let text = |at: usize| {
        let length = u32_at(&bytes, at) as usize;
        String::from_utf8(bytes[at + 4..at + 4 + length].to_vec()).unwrap()
    };
    let mut found = BTreeMap::new();
    let mut at = 16;
    while at < 16 + fields {
        at = at.next_multiple_of(8);
        let (code, kind) = (bytes[at], bytes[at + 2]);
        at += 4;
        match kind {
            b's' | b'o' => {
                let value = text(at);
                at += 5 + value.len();
                found.insert(code, value);
            }
            b'g' => {
                let length = usize::from(bytes[at]);
                let value = String::from_utf8(bytes[at + 1..at + 1 + length].to_vec()).unwrap();
                at += 2 + length;
                found.insert(code, value);
            }
            _ => at += 4,
        }
    }
    let mut take = |code| found.remove(&code).unwrap_or_default();
    let argument = if take(8).starts_with('s') {
        text(start)
    } else {
        String::new()
    };
    Some((
        head[1],
        Call {
            serial: u32_at(&head, 8),
            path: take(1),
            interface: take(2),
            member: take(3),
            sender: take(7),
            argument,
        },
    ))
}

/// The properties of a stand-in, by object path and interface.
pub type Objects = BTreeMap<(String, String), Vec<(String, V)>>;
/// Answers a call that is about more than properties: member and argument.
type Answer = Box<dyn FnMut(&str, &str) -> Option<String> + Send>;

/// A stand-in that owns one name on the bus until it is dropped.
pub struct Service {
    stream: UnixStream,
    objects: Arc<Mutex<Objects>>,
    pub calls: Arc<Mutex<Vec<String>>>,
}

impl Service {
    pub fn start(bus: &Bus, name: &str, objects: Objects, mut answer: Answer) -> Self {
        let mut stream = own(bus, name);
        let objects = Arc::new(Mutex::new(objects));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let service = Self {
            stream: stream.try_clone().unwrap(),
            objects: objects.clone(),
            calls: calls.clone(),
        };
        thread::spawn(move || {
            while let Some((kind, call)) = read(&mut stream) {
                if kind != 1 {
                    continue;
                }
                let mut fields = vec![
                    (5, "u", V::U(call.serial)),
                    (6, "s", V::S(call.sender.clone())),
                ];
                let mut body = Out::default();
                let objects = objects.lock().unwrap();
                let (kind, signature) = match call.member.as_str() {
                    "GetAll" => match objects.get(&(call.path.clone(), call.argument.clone())) {
                        Some(properties) => {
                            body.map(properties);
                            (2, "a{sv}")
                        }
                        None => {
                            let error = "org.freedesktop.DBus.Error.UnknownObject";
                            fields.push((4, "s", V::from(error)));
                            (3, "")
                        }
                    },
                    "GetManagedObjects" => {
                        body.array(8, |out| {
                            for ((path, interface), properties) in objects.iter() {
                                out.pad(8);
                                out.text(path);
                                out.array(8, |out| {
                                    out.pad(8);
                                    out.text(interface);
                                    out.map(properties);
                                });
                            }
                        });
                        (2, "a{oa{sa{sv}}}")
                    }
                    member => {
                        let called = format!("{}.{member}", call.interface);
                        calls.lock().unwrap().push(called);
                        match answer(member, &call.argument) {
                            Some(text) => {
                                body.text(&text);
                                (2, "s")
                            }
                            None => (2, ""),
                        }
                    }
                };
                drop(objects);
                let reply = message(kind, &fields, signature, body);
                if stream.write_all(&reply).is_err() {
                    break;
                }
            }
        });
        service
    }

    /// Changes a property and signals it.
    pub fn set(&self, path: &str, interface: &str, name: &str, value: V) {
        let mut objects = self.objects.lock().unwrap();
        let object = objects
            .get_mut(&(path.to_owned(), interface.to_owned()))
            .unwrap();
        object.retain(|(known, _)| known != name);
        object.push((name.to_owned(), value.clone()));
        drop(objects);
        let mut body = Out::default();
        body.text(interface);
        body.map(&[(name.to_owned(), value)]);
        body.array(4, |_| {});
        let fields = [
            (1, "o", V::from(path)),
            (2, "s", V::from("org.freedesktop.DBus.Properties")),
            (3, "s", V::from("PropertiesChanged")),
        ];
        (&self.stream)
            .write_all(&message(4, &fields, "sa{sv}as", body))
            .unwrap();
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

/// A new connection that owns `name`. Without a [`Service`] it never answers a
/// call, like a program that hangs.
pub fn own(bus: &Bus, name: &str) -> UnixStream {
    let mut stream = connect(&bus.address);
    for (member, signature) in [("Hello", ""), ("RequestName", "su")] {
        let mut body = Out::default();
        if member == "RequestName" {
            body.text(name);
            body.u32(4);
        }
        let bus = "org.freedesktop.DBus";
        let fields = [
            (1, "o", V::from("/org/freedesktop/DBus")),
            (2, "s", V::from(bus)),
            (3, "s", V::from(member)),
            (6, "s", V::from(bus)),
        ];
        stream
            .write_all(&message(1, &fields, signature, body))
            .unwrap();
        while read(&mut stream).unwrap().0 != 2 {}
    }
    stream
}

fn connect(address: &str) -> UnixStream {
    let first = address.split(';').next().unwrap();
    let target = first.strip_prefix("unix:").unwrap();
    let mut stream = target
        .split(',')
        .find_map(|pair| match pair.split_once('=')? {
            ("path", path) => UnixStream::connect(path).ok(),
            ("abstract", name) => {
                UnixStream::connect_addr(&SocketAddr::from_abstract_name(name).unwrap()).ok()
            }
            _ => None,
        })
        .unwrap();
    stream
        .write_all(b"\0AUTH EXTERNAL\r\nDATA\r\nBEGIN\r\n")
        .unwrap();
    // "DATA" and "OK <guid>".
    let (mut lines, mut byte) = (0, [0; 1]);
    while lines < 2 {
        stream.read_exact(&mut byte).unwrap();
        lines += usize::from(byte[0] == b'\n');
    }
    stream
}

/// One object with one interface.
pub fn object(path: &str, interface: &str, properties: &[(&str, V)]) -> Objects {
    let properties = properties
        .iter()
        .map(|(name, value)| ((*name).to_owned(), value.clone()))
        .collect();
    BTreeMap::from([((path.to_owned(), interface.to_owned()), properties)])
}

pub fn no_methods() -> Answer {
    Box::new(|_, _| None)
}

/// Waits for something that another process does.
pub fn eventually(what: &str, mut holds: impl FnMut() -> bool) {
    let start = Instant::now();
    while !holds() {
        assert!(start.elapsed() < Duration::from_secs(20), "{what}");
        thread::sleep(Duration::from_millis(20));
    }
}
