//! A small D-Bus client: method calls with text arguments, replies of any type
//! and signals. That is all the providers need, so Glint takes no D-Bus
//! library. Written after the
//! [specification](https://dbus.freedesktop.org/doc/dbus-specification.html).
//!
//! A peer is another process of the system. Every length it sends is checked
//! against the message, whose size and nesting have limits.

use std::collections::VecDeque;
use std::fmt;
use std::io::{ErrorKind, Read, Write};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::time::{Duration, Instant};

/// A service that answers later than this counts as hung.
const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_MESSAGE: usize = 4 * 1024 * 1024;
const MAX_DEPTH: u8 = 32;
/// Values in one message. Each takes more memory than the byte it can come from.
const MAX_VALUES: usize = 50_000;
/// Signals kept while a call waits for its reply.
const MAX_WAITING: usize = 256;

const CALL: u8 = 1;
const REPLY: u8 = 2;
const ERROR: u8 = 3;
const SIGNAL: u8 = 4;
/// Flag of a call: the bus must not start the service for it.
const NO_AUTO_START: u8 = 2;

/// Why a call failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DbusError {
    /// No bus answers at that address.
    NoBus(String),
    /// The connection ended, or the other side broke the protocol.
    Broken(String),
    /// No answer in time.
    Timeout,
    /// The service or the bus answered with this error name.
    Refused(String),
}

impl fmt::Display for DbusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoBus(why) => write!(f, "no message bus: {why}"),
            Self::Broken(why) => write!(f, "the message bus connection broke: {why}"),
            Self::Timeout => f.write_str("no answer over the message bus in time"),
            Self::Refused(name) => write!(f, "the message bus answered {name}"),
        }
    }
}

type Result<T> = std::result::Result<T, DbusError>;

fn broken(why: impl fmt::Display) -> DbusError {
    DbusError::Broken(why.to_string())
}

/// A received value. Numbers are widened and variants unwrapped.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Value {
    Bool(bool),
    Int(i64),
    Uint(u64),
    Double(f64),
    /// Text, an object path or a signature.
    Text(String),
    /// An array or a struct.
    List(Vec<Value>),
    Dict(Vec<(Value, Value)>),
}

impl Value {
    pub(crate) fn bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }
    pub(crate) fn uint(&self) -> Option<u64> {
        match self {
            Self::Uint(value) => Some(*value),
            _ => None,
        }
    }
    pub(crate) fn double(&self) -> Option<f64> {
        match self {
            Self::Double(value) => Some(*value),
            _ => None,
        }
    }
    pub(crate) fn text(&self) -> Option<&str> {
        match self {
            Self::Text(value) => Some(value),
            _ => None,
        }
    }
    pub(crate) fn list(&self) -> &[Value] {
        match self {
            Self::List(values) => values,
            _ => &[],
        }
    }
    pub(crate) fn dict(&self) -> &[(Value, Value)] {
        match self {
            Self::Dict(entries) => entries,
            _ => &[],
        }
    }
    /// The entry with the text key `key`.
    pub(crate) fn get(&self, key: &str) -> Option<&Value> {
        self.dict()
            .iter()
            .find_map(|(name, value)| (name.text() == Some(key)).then_some(value))
    }
}

struct Message {
    kind: u8,
    reply_to: Option<u64>,
    error: Option<String>,
    body: Vec<Value>,
}

/// One connection to a bus.
pub(crate) struct Connection {
    stream: UnixStream,
    serial: u32,
    signals: VecDeque<Message>,
    /// Flags of every call.
    flags: u8,
}

impl Connection {
    /// Connects to `address`, in the form of `DBUS_SESSION_BUS_ADDRESS`.
    pub(crate) fn open(address: &str) -> Result<Self> {
        let mut last = DbusError::NoBus("it has no local address".to_owned());
        for target in address.split(';').filter_map(target) {
            let stream = target
                .and_then(|target| UnixStream::connect_addr(&target))
                .map_err(|error| DbusError::NoBus(error.to_string()));
            match stream {
                Ok(stream) => return Self::greet(stream),
                Err(error) => last = error,
            }
        }
        Err(last)
    }

    fn greet(mut stream: UnixStream) -> Result<Self> {
        stream.set_write_timeout(Some(TIMEOUT)).map_err(broken)?;
        // The bus takes the user from the socket (EXTERNAL without a name).
        stream
            .write_all(b"\0AUTH EXTERNAL\r\nDATA\r\n")
            .map_err(broken)?;
        let deadline = Instant::now() + TIMEOUT;
        for expected in ["DATA", "OK"] {
            let line = read_line(&mut stream, deadline)?;
            if line.split(' ').next() != Some(expected) {
                return Err(DbusError::NoBus("it refused this user".to_owned()));
            }
        }
        stream.write_all(b"BEGIN\r\n").map_err(broken)?;
        let mut connection = Self {
            stream,
            serial: 0,
            signals: VecDeque::new(),
            flags: 0,
        };
        connection.bus("Hello", &[])?;
        Ok(connection)
    }

    /// From now on a service that does not run is an error; without this the
    /// bus starts one that it can start.
    pub(crate) fn only_running(mut self) -> Self {
        self.flags = NO_AUTO_START;
        self
    }

    /// A handle that ends the connection from another thread.
    pub(crate) fn closer(&self) -> Result<UnixStream> {
        self.stream.try_clone().map_err(broken)
    }

    /// Calls the bus itself.
    pub(crate) fn bus(&mut self, member: &str, args: &[&str]) -> Result<Vec<Value>> {
        const BUS: &str = "org.freedesktop.DBus";
        self.call(BUS, "/org/freedesktop/DBus", BUS, member, args)
    }

    /// Every property of one interface of an object.
    pub(crate) fn properties(
        &mut self,
        service: &str,
        path: &str,
        interface: &str,
    ) -> Result<Value> {
        let reply = self.call(
            service,
            path,
            "org.freedesktop.DBus.Properties",
            "GetAll",
            &[interface],
        )?;
        reply
            .into_iter()
            .next()
            .ok_or_else(|| broken("an empty answer"))
    }

    /// Calls a method whose arguments are all text and returns its results.
    pub(crate) fn call(
        &mut self,
        service: &str,
        path: &str,
        interface: &str,
        member: &str,
        args: &[&str],
    ) -> Result<Vec<Value>> {
        self.serial += 1;
        let serial = self.serial;
        let mut message = encode_call(serial, service, path, interface, member, args);
        message[2] = self.flags;
        self.stream.write_all(&message).map_err(broken)?;
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let message = self.receive(Some(deadline))?;
            match message.kind {
                REPLY if message.reply_to == Some(u64::from(serial)) => return Ok(message.body),
                ERROR if message.reply_to == Some(u64::from(serial)) => {
                    return Err(DbusError::Refused(message.error.unwrap_or_default()));
                }
                SIGNAL if self.signals.len() < MAX_WAITING => self.signals.push_back(message),
                _ => {}
            }
        }
    }

    /// Waits for the next signal, as long as it takes.
    pub(crate) fn wait_for_signal(&mut self) -> Result<()> {
        if self.signals.pop_front().is_some() {
            return Ok(());
        }
        loop {
            if self.receive(None)?.kind == SIGNAL {
                return Ok(());
            }
        }
    }

    /// Asks for the signals of `rules`. The bus also signals to a new
    /// connection that it has a name now, which is no news.
    pub(crate) fn subscribe(&mut self, rules: &[String]) -> Result<()> {
        for rule in rules {
            self.bus("AddMatch", &[rule])?;
        }
        self.signals.clear();
        Ok(())
    }

    /// Takes the signals that are already here, so that a burst of them is one
    /// change. It ends after `quiet` without one, at the latest after a second.
    pub(crate) fn drain_signals(&mut self, quiet: Duration) -> Result<()> {
        self.signals.clear();
        let end = Instant::now() + Duration::from_secs(1);
        loop {
            match self.receive(Some(end.min(Instant::now() + quiet))) {
                Ok(_) => {}
                Err(DbusError::Timeout) => return Ok(()),
                Err(error) => return Err(error),
            }
        }
    }

    /// The next message. A timeout loses nothing: it only counts before the
    /// first byte; after that a message has [`TIMEOUT`] to arrive.
    fn receive(&mut self, deadline: Option<Instant>) -> Result<Message> {
        let mut first = [0; 1];
        read_exact(&mut self.stream, &mut first, deadline)?;
        let deadline = Some(Instant::now() + TIMEOUT);
        let mut head = [0; 16];
        head[0] = first[0];
        read_exact(&mut self.stream, &mut head[1..], deadline)
            .map_err(|_| broken("half a message"))?;
        let little = match head[0] {
            b'l' => true,
            b'B' => false,
            _ => return Err(broken("an unknown byte order")),
        };
        let number = |at: usize| {
            let bytes = [head[at], head[at + 1], head[at + 2], head[at + 3]];
            let value = if little {
                u32::from_le_bytes(bytes)
            } else {
                u32::from_be_bytes(bytes)
            };
            value as usize
        };
        let (body, fields) = (number(4), number(12));
        if body > MAX_MESSAGE || fields > MAX_MESSAGE {
            return Err(broken("a message that is too large"));
        }
        let start = (16 + fields).next_multiple_of(8);
        let mut bytes = vec![0; start + body];
        bytes[..16].copy_from_slice(&head);
        read_exact(&mut self.stream, &mut bytes[16..], deadline)
            .map_err(|_| broken("half a message"))?;
        decode(&bytes, little, start).ok_or_else(|| broken("a malformed message"))
    }
}

/// The socket of one address, or `None` for a transport Glint does not use.
fn target(address: &str) -> Option<std::io::Result<SocketAddr>> {
    address
        .strip_prefix("unix:")?
        .split(',')
        .find_map(|pair| match pair.split_once('=')? {
            ("path", path) => Some(SocketAddr::from_pathname(
                String::from_utf8_lossy(&unescape(path)).as_ref(),
            )),
            ("abstract", name) => Some(SocketAddr::from_abstract_name(unescape(name))),
            _ => None,
        })
}

fn unescape(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, tail @ ..] = rest {
        rest = tail;
        if *first == b'%'
            && let Some(hex) = tail.get(..2)
            && let Some(byte) = std::str::from_utf8(hex)
                .ok()
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
        {
            bytes.push(byte);
            rest = &tail[2..];
        } else {
            bytes.push(*first);
        }
    }
    bytes
}

fn read_line(stream: &mut UnixStream, deadline: Instant) -> Result<String> {
    let mut line = Vec::new();
    while !line.ends_with(b"\r\n") {
        let mut byte = [0; 1];
        read_exact(stream, &mut byte, Some(deadline))?;
        line.push(byte[0]);
        if line.len() > 1024 {
            return Err(broken("no message bus is at this address"));
        }
    }
    line.truncate(line.len() - 2);
    String::from_utf8(line).map_err(broken)
}

fn read_exact(stream: &mut UnixStream, buffer: &mut [u8], deadline: Option<Instant>) -> Result<()> {
    let mut filled = 0;
    while filled < buffer.len() {
        let left = match deadline {
            Some(deadline) => {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(DbusError::Timeout);
                }
                Some(left)
            }
            None => None,
        };
        stream.set_read_timeout(left).map_err(broken)?;
        match stream.read(&mut buffer[filled..]) {
            Ok(0) => return Err(broken("the bus closed it")),
            Ok(count) => filled += count,
            Err(error) => match error.kind() {
                ErrorKind::Interrupted => {}
                ErrorKind::WouldBlock | ErrorKind::TimedOut => return Err(DbusError::Timeout),
                _ => return Err(broken(error)),
            },
        }
    }
    Ok(())
}

fn encode_call(
    serial: u32,
    service: &str,
    path: &str,
    interface: &str,
    member: &str,
    args: &[&str],
) -> Vec<u8> {
    fn pad(bytes: &mut Vec<u8>, to: usize) {
        bytes.resize(bytes.len().next_multiple_of(to), 0);
    }
    fn length(bytes: &mut Vec<u8>, length: usize) {
        // Never near the limit: Glint writes these texts itself.
        bytes.extend(u32::try_from(length).unwrap_or(u32::MAX).to_le_bytes());
    }
    fn text(bytes: &mut Vec<u8>, text: &str) {
        pad(bytes, 4);
        length(bytes, text.len());
        bytes.extend(text.as_bytes());
        bytes.push(0);
    }

    let mut body = Vec::new();
    for arg in args {
        text(&mut body, arg);
    }
    let mut fields = Vec::new();
    for (code, kind, value) in [
        (1, b'o', path),
        (2, b's', interface),
        (3, b's', member),
        (6, b's', service),
    ] {
        pad(&mut fields, 8);
        fields.extend([code, 1, kind, 0]);
        text(&mut fields, value);
    }
    if !args.is_empty() {
        pad(&mut fields, 8);
        let count = u8::try_from(args.len()).unwrap_or(u8::MAX);
        fields.extend([8, 1, b'g', 0, count]);
        fields.extend(args.iter().map(|_| b's'));
        fields.push(0);
    }
    let mut message = vec![b'l', CALL, 0, 1];
    length(&mut message, body.len());
    message.extend(serial.to_le_bytes());
    length(&mut message, fields.len());
    message.extend(fields);
    pad(&mut message, 8);
    message.extend(body);
    message
}

/// Reads a whole message whose body starts at `body`.
fn decode(bytes: &[u8], little: bool, body: usize) -> Option<Message> {
    let mut reader = Reader {
        bytes: &bytes[..body],
        at: 12,
        little,
        values: MAX_VALUES,
    };
    let fields = reader.value(&mut "a(yv)".as_bytes(), 0)?;
    let field = |code: u64| {
        fields.list().iter().find_map(|field| match field.list() {
            [Value::Uint(found), value] if *found == code => Some(value),
            _ => None,
        })
    };
    let mut signature = field(8)
        .and_then(Value::text)
        .unwrap_or_default()
        .as_bytes();
    let mut reader = Reader {
        bytes,
        at: body,
        little,
        values: MAX_VALUES,
    };
    let mut values = Vec::new();
    while !signature.is_empty() {
        values.push(reader.value(&mut signature, 0)?);
    }
    Some(Message {
        kind: bytes[1],
        reply_to: field(5).and_then(Value::uint),
        error: field(4).and_then(Value::text).map(str::to_owned),
        body: values,
    })
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    little: bool,
    /// How many more it reads.
    values: usize,
}

impl<'a> Reader<'a> {
    fn align(&mut self, to: usize) {
        self.at = self.at.next_multiple_of(to);
    }

    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(count)?;
        let taken = self.bytes.get(self.at..end)?;
        self.at = end;
        Some(taken)
    }

    /// An unsigned number of `size` bytes, which is also its alignment.
    fn number(&mut self, size: usize) -> Option<u64> {
        self.align(size);
        let fold = |number: u64, byte: &u8| number << 8 | u64::from(*byte);
        let bytes = self.take(size)?;
        Some(if self.little {
            bytes.iter().rev().fold(0, fold)
        } else {
            bytes.iter().fold(0, fold)
        })
    }

    fn text(&mut self, length: usize) -> Option<String> {
        let text = std::str::from_utf8(self.take(length)?).ok()?.to_owned();
        (self.take(1)? == [0]).then_some(text)
    }

    /// Reads one value of the first complete type of `signature`, which moves
    /// on to the next one.
    fn value(&mut self, signature: &mut &[u8], depth: u8) -> Option<Value> {
        if depth > MAX_DEPTH {
            return None;
        }
        self.values = self.values.checked_sub(1)?;
        let (kind, rest) = signature.split_first()?;
        *signature = rest;
        Some(match kind {
            b'y' => Value::Uint(self.number(1)?),
            b'b' => Value::Bool(self.number(4)? != 0),
            b'q' => Value::Uint(self.number(2)?),
            b'u' | b'h' => Value::Uint(self.number(4)?),
            b't' => Value::Uint(self.number(8)?),
            // Sign extension: the low bits hold the number.
            b'n' => Value::Int(i64::from(self.number(2)? as u16 as i16)),
            b'i' => Value::Int(i64::from(self.number(4)? as u32 as i32)),
            b'x' => Value::Int(self.number(8)? as i64),
            b'd' => Value::Double(f64::from_bits(self.number(8)?)),
            b's' | b'o' => {
                let length = self.number(4)?;
                Value::Text(self.text(usize::try_from(length).ok()?)?)
            }
            b'g' => {
                let length = self.number(1)?;
                Value::Text(self.text(usize::try_from(length).ok()?)?)
            }
            b'v' => {
                let length = self.number(1)?;
                let inner = self.text(usize::try_from(length).ok()?)?;
                let mut inner = inner.as_bytes();
                let value = self.value(&mut inner, depth + 1)?;
                if !inner.is_empty() {
                    return None;
                }
                value
            }
            b'(' => {
                self.align(8);
                let mut values = Vec::new();
                while *signature.first()? != b')' {
                    values.push(self.value(signature, depth + 1)?);
                }
                *signature = &signature[1..];
                Value::List(values)
            }
            b'a' => self.array(signature, depth)?,
            _ => return None,
        })
    }

    fn array(&mut self, signature: &mut &[u8], depth: u8) -> Option<Value> {
        let length = usize::try_from(self.number(4)?).ok()?;
        let element = *signature;
        let dict = *element.first()? == b'{';
        self.align(match element.first()? {
            b'{' | b'(' | b'x' | b't' | b'd' => 8,
            b'y' | b'g' | b'v' => 1,
            b'n' | b'q' => 2,
            _ => 4,
        });
        let end = self
            .at
            .checked_add(length)
            .filter(|end| *end <= self.bytes.len())?;
        *signature = &element[complete_type(element, 0)?..];
        let (mut values, mut entries) = (Vec::new(), Vec::new());
        while self.at < end {
            let before = self.at;
            if dict {
                self.align(8);
                let mut inner = &element[1..];
                let key = self.value(&mut inner, depth + 1)?;
                let value = self.value(&mut inner, depth + 1)?;
                if inner.first() != Some(&b'}') {
                    return None;
                }
                entries.push((key, value));
            } else {
                values.push(self.value(&mut { element }, depth + 1)?);
            }
            // An element without a size, `()`, would never end.
            if self.at == before {
                return None;
            }
        }
        if self.at != end {
            return None;
        }
        Some(if dict {
            Value::Dict(entries)
        } else {
            Value::List(values)
        })
    }
}

/// The length of the first complete type of `signature`.
fn complete_type(signature: &[u8], depth: u8) -> Option<usize> {
    if depth > MAX_DEPTH {
        return None;
    }
    Some(match signature.first()? {
        b'a' => 1 + complete_type(&signature[1..], depth + 1)?,
        open @ (b'(' | b'{') => {
            let close = if *open == b'(' { b')' } else { b'}' };
            let mut at = 1;
            while *signature.get(at)? != close {
                at += complete_type(&signature[at..], depth + 1)?;
            }
            at + 1
        }
        _ => 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_name_a_local_socket() {
        let path = |address: &str| {
            let target = target(address)?.ok()?;
            target
                .as_pathname()
                .map(|path| path.to_str().unwrap().to_owned())
        };
        assert_eq!(
            path("unix:path=/run/bus,guid=00").as_deref(),
            Some("/run/bus")
        );
        assert_eq!(
            path("unix:guid=00,path=/tmp/a%20b").as_deref(),
            Some("/tmp/a b")
        );
        let hidden = target("unix:abstract=/tmp/bus").unwrap().unwrap();
        assert_eq!(hidden.as_abstract_name(), Some(b"/tmp/bus".as_slice()));
        assert!(target("tcp:host=localhost,port=1").is_none());
        assert!(matches!(
            Connection::open("unix:path=/nonexistent/bus"),
            Err(DbusError::NoBus(_))
        ));
    }

    /// `(a{sv})` with one entry per type, and its big-endian twin.
    #[test]
    fn hostile_messages_are_refused_and_not_read_past_their_end() {
        let call = encode_call(7, "a.b", "/a", "a.b", "Call", &["one", "two"]);
        let fields = u32::from_le_bytes(call[12..16].try_into().unwrap()) as usize;
        let body = (16 + fields).next_multiple_of(8);
        let message = decode(&call, true, body).unwrap();
        assert_eq!(
            message.body,
            [Value::Text("one".into()), Value::Text("two".into())]
        );
        for end in body..call.len() {
            assert!(decode(&call[..end], true, body).is_none(), "{end}");
        }
        // Any single damaged byte: refused or read as something else, but
        // never a panic, and never endless.
        for at in 12..call.len() {
            for value in [0, 1, b'a', b'(', b'{', b'v', 0x7f, 0xff] {
                let mut damaged = call.clone();
                damaged[at] = value;
                let _ = decode(&damaged, true, body);
                let _ = decode(&damaged, false, body);
            }
        }
        let mut deep = "a".repeat(200);
        deep.push('y');
        let mut reader = Reader {
            bytes: &[0; 4096],
            at: 0,
            little: true,
            values: MAX_VALUES,
        };
        assert_eq!(reader.value(&mut deep.as_bytes(), 0), None);
        let mut reader = Reader {
            bytes: &[8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            at: 0,
            little: true,
            values: MAX_VALUES,
        };
        assert_eq!(reader.value(&mut "a()".as_bytes(), 0), None);
        // An array of small values that would take 32 times its size.
        let count = u32::try_from(MAX_VALUES).unwrap();
        for (count, fits) in [(count - 1, true), (count, false)] {
            let mut bytes = count.to_le_bytes().to_vec();
            bytes.resize(4 + count as usize, 7);
            let mut reader = Reader {
                bytes: &bytes,
                at: 0,
                little: true,
                values: MAX_VALUES,
            };
            let value = reader.value(&mut "ay".as_bytes(), 0);
            assert_eq!(value.is_some(), fits, "{count}");
        }
    }
}
