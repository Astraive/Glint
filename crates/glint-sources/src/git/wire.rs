//! Talking to a Git server: protocol version 2 over `https`.
//!
//! Three requests: what the server can do, which commit a name means, and the
//! objects. <https://git-scm.com/docs/protocol-v2> describes them.

use std::io::{self, Write};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ureq::http::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderName};

use super::cache::Store;
use super::pack::unpack;
use super::{Credentials, Oid, protocol};
use crate::http::{Answer, Content, HttpClient, HttpErrorKind, host_of};
use crate::{SourceError, SourceErrorCode};

/// How long an answer about names may take, and how long it may be.
const NAMES_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_NAMES_BYTES: u64 = 1024 * 1024;
/// The same for objects.
const PACK_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const MAX_PACK_BYTES: u64 = 256 * 1024 * 1024;

const DISCOVERY: &str = "/info/refs?service=git-upload-pack";
const GIT_PROTOCOL: HeaderName = HeaderName::from_static("git-protocol");

/// A repository on a server that was asked what it can do.
#[derive(Debug)]
pub(super) struct Remote<'a> {
    http: &'a HttpClient,
    /// Its address, after redirects.
    base: String,
    authorization: Option<String>,
    /// The server can send a commit without its history, and directories
    /// without their files.
    shallow: bool,
    filter: bool,
}

impl<'a> Remote<'a> {
    pub(super) fn open(
        http: &'a HttpClient,
        url: &str,
        credentials: Option<&Credentials>,
    ) -> Result<Self, SourceError> {
        let authorization = credentials.map(|Credentials { username, password }| {
            format!(
                "Basic {}",
                STANDARD.encode(format!("{username}:{password}"))
            )
        });
        let mut headers = vec![(GIT_PROTOCOL, "version=2")];
        if let Some(value) = &authorization {
            headers.push((AUTHORIZATION, value.as_str()));
        }
        let address = format!("{}{DISCOVERY}", url.trim_end_matches('/'));
        let content = content(http.send(&address, &headers, None, NAMES_TIMEOUT)?);
        let base = content
            .url()
            .strip_suffix(DISCOVERY)
            .ok_or_else(|| protocol("the server redirects to something that is no repository"))?
            .to_owned();
        let answer = match content.read(MAX_NAMES_BYTES) {
            // Only version 0 lists every branch and tag here.
            Err(error) if error.kind() == HttpErrorKind::TooLarge => return Err(too_old()),
            answer => answer?,
        };
        let lines = lines(&answer).map_err(|why| {
            protocol(format!("there is no Git repository at this address: {why}"))
        })?;
        // Some servers begin with the name of the service.
        let lines: Vec<&str> = lines
            .into_iter()
            .skip_while(|line| *line == "# service=git-upload-pack")
            .collect();
        let Some(("version 2", offers)) = lines.split_first().map(|(first, rest)| (*first, rest))
        else {
            return Err(too_old());
        };
        let offer = |name: &str| {
            offers.iter().find_map(|line| match line.split_once('=') {
                Some((known, value)) if known == name => Some(value),
                None if *line == name => Some(""),
                _ => None,
            })
        };
        if offer("object-format").is_some_and(|format| format != "sha1") {
            return Err(protocol(
                "the repository uses SHA-256 object IDs, which Glint cannot read yet",
            ));
        }
        let fetch = offer("fetch").ok_or_else(too_old)?;
        let can = |feature| fetch.split(' ').any(|known| known == feature);
        // The repository moved to another host: the sign-in is not for that one.
        let authorization = authorization.filter(|_| host_of(&base) == host_of(url));
        Ok(Self {
            http,
            base,
            authorization,
            shallow: can("shallow"),
            filter: can("filter"),
        })
    }

    /// The commit that `reference` names: a branch, a tag, or either with its
    /// whole name; the default branch without one.
    pub(super) fn resolve(&self, reference: Option<&str>) -> Result<Oid, SourceError> {
        let reference = reference.unwrap_or("HEAD");
        // A tag wins over a branch of the same name, as in Git.
        let names = if reference == "HEAD" || reference.starts_with("refs/") {
            vec![reference.to_owned()]
        } else {
            vec![
                format!("refs/tags/{reference}"),
                format!("refs/heads/{reference}"),
            ]
        };
        let mut request = Request::new("ls-refs");
        request.line("peel");
        for name in &names {
            request.line(&format!("ref-prefix {name}"));
        }
        let answer = self
            .post(&request.end(), NAMES_TIMEOUT)?
            .read(MAX_NAMES_BYTES)?;
        let lines = lines(&answer).map_err(protocol)?;
        let found = names.iter().find_map(|name| {
            lines.iter().find_map(|line| {
                let mut words = line.split(' ');
                let id = words.next()?;
                if words.next()? != name {
                    return None;
                }
                // What an annotated tag is about, not the tag.
                let peeled = words.find_map(|word| word.strip_prefix("peeled:"));
                Oid::parse(peeled.unwrap_or(id))
            })
        });
        found.ok_or_else(|| SourceError::Git {
            code: SourceErrorCode::GitRefNotFound,
            detail: if reference == "HEAD" {
                "the repository has no default branch; name a branch, tag or commit with #ref"
                    .to_owned()
            } else {
                format!(
                    "the repository has no branch or tag {reference:?}; a commit needs all 40 \
                     digits of its ID"
                )
            },
        })
    }

    /// Download the objects `ids` into `store`. With `commit` they are a
    /// commit, which comes with every directory but, if the server can, without
    /// history and files.
    pub(super) fn fetch(
        &self,
        ids: &[Oid],
        commit: bool,
        store: &Store,
    ) -> Result<(), SourceError> {
        let mut request = Request::new("fetch");
        request.line("no-progress");
        request.line("ofs-delta");
        for id in ids {
            request.line(&format!("want {id}"));
        }
        if commit && self.shallow {
            request.line("deepen 1");
        }
        if commit && self.filter {
            request.line("filter blob:none");
        }
        request.line("done");
        let content = self.post(&request.end(), PACK_TIMEOUT)?;
        let mut out = PackReader::default();
        let copied = content.copy_to(&mut out, MAX_PACK_BYTES);
        if let Some(message) = out.error {
            return Err(refused(&message));
        }
        copied?;
        if !out.waiting.is_empty() || !out.in_pack {
            return Err(protocol("the server sent no pack"));
        }
        unpack(&out.pack, store)
    }

    fn post(&self, body: &[u8], timeout: Duration) -> Result<Content, SourceError> {
        let mut headers = vec![
            (GIT_PROTOCOL, "version=2"),
            (CONTENT_TYPE, "application/x-git-upload-pack-request"),
            (ACCEPT, "application/x-git-upload-pack-result"),
        ];
        if let Some(value) = &self.authorization {
            headers.push((AUTHORIZATION, value.as_str()));
        }
        let address = format!("{}/git-upload-pack", self.base);
        Ok(content(self.http.send(
            &address,
            &headers,
            Some(body),
            timeout,
        )?))
    }
}

fn content(answer: Answer) -> Content {
    match answer {
        Answer::Content(content) => content,
        Answer::NotModified => unreachable!("only a request with an ETag is answered so"),
    }
}

fn too_old() -> SourceError {
    protocol("the server does not speak version 2 of the Git protocol")
}

/// What a server says instead of an answer. It comes from outside, so only a
/// short piece of plain text is repeated.
fn refused(message: &str) -> SourceError {
    let message: String = message
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect();
    SourceError::Git {
        // The one a user can cause: a commit that is not there (any more).
        code: if message.contains("not our ref") {
            SourceErrorCode::GitRefNotFound
        } else {
            SourceErrorCode::GitProtocol
        },
        detail: format!("the server refused: {message}"),
    }
}

/// The next packet at the start of `bytes` and what follows it; `None` when it
/// is not whole yet. A packet is four hexadecimal digits of length, those four
/// included, and its content. Lengths below four mark the end of a part.
#[allow(clippy::type_complexity)]
fn packet(bytes: &[u8]) -> Result<Option<(Option<&[u8]>, &[u8])>, String> {
    let Some((digits, _)) = bytes.split_at_checked(4) else {
        return Ok(None);
    };
    let length = std::str::from_utf8(digits)
        .ok()
        .filter(|digits| digits.bytes().all(|digit| digit.is_ascii_hexdigit()))
        .and_then(|digits| usize::from_str_radix(digits, 16).ok())
        .ok_or("the answer is not in Git's format")?;
    if length < 4 {
        return Ok(Some((None, &bytes[4..])));
    }
    Ok(bytes
        .split_at_checked(length)
        .map(|(packet, rest)| (Some(&packet[4..]), rest)))
}

/// Every line of an answer that is text.
fn lines(answer: &[u8]) -> Result<Vec<&str>, String> {
    let mut found = Vec::new();
    let mut rest = answer;
    while !rest.is_empty() {
        let (line, after) = packet(rest)?.ok_or("the answer ends early")?;
        rest = after;
        let Some(line) = line else { continue };
        let line = std::str::from_utf8(line).map_err(|_| "the answer is not text")?;
        let line = line.trim_end_matches('\n');
        if let Some(message) = line.strip_prefix("ERR ") {
            return Err(format!("the server refused: {message}"));
        }
        found.push(line);
    }
    Ok(found)
}

/// A request in packets.
struct Request(Vec<u8>);

impl Request {
    fn new(command: &str) -> Self {
        let mut request = Self(Vec::new());
        request.line(&format!("command={command}"));
        request.line(concat!("agent=glint/", env!("CARGO_PKG_VERSION")));
        request.line("object-format=sha1");
        request.0.extend(b"0001");
        request
    }

    fn line(&mut self, text: &str) {
        let length = text.len() + 5;
        self.0.extend(format!("{length:04x}{text}\n").bytes());
    }

    fn end(mut self) -> Vec<u8> {
        self.0.extend(b"0000");
        self.0
    }
}

/// Takes the pack out of the answer to `fetch` while it arrives: the part
/// after the line `packfile`, on the first of three channels.
#[derive(Default)]
struct PackReader {
    /// The start of a packet whose end has not arrived.
    waiting: Vec<u8>,
    in_pack: bool,
    pack: Vec<u8>,
    error: Option<String>,
}

impl PackReader {
    fn take(&mut self, content: &[u8]) -> Result<(), String> {
        match content {
            [1, data @ ..] if self.in_pack => self.pack.extend_from_slice(data),
            // Progress.
            [2, ..] if self.in_pack => {}
            [3, message @ ..] if self.in_pack => {
                return Err(String::from_utf8_lossy(message).into_owned());
            }
            _ if self.in_pack => return Err("an unknown channel".to_owned()),
            [b'E', b'R', b'R', b' ', message @ ..] => {
                return Err(String::from_utf8_lossy(message).into_owned());
            }
            // Before it: the answer to `deepen`.
            line => self.in_pack = line.strip_suffix(b"\n").unwrap_or(line) == b"packfile",
        }
        Ok(())
    }

    fn read(&mut self) -> Result<(), String> {
        let bytes = std::mem::take(&mut self.waiting);
        let mut rest = bytes.as_slice();
        while let Some((content, after)) = packet(rest)? {
            if let Some(content) = content {
                self.take(content)?;
            }
            rest = after;
        }
        self.waiting = rest.to_vec();
        Ok(())
    }
}

impl Write for PackReader {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.waiting.extend_from_slice(bytes);
        self.read().map_err(|message| {
            self.error = Some(message);
            io::Error::other("the server refused")
        })?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::{PackReader, Request, lines, refused};
    use crate::SourceErrorCode;

    #[test]
    fn requests_and_answers_are_packets() {
        let mut request = Request::new("ls-refs");
        request.line("peel");
        let bytes = request.end();
        assert!(bytes.starts_with(b"0014command=ls-refs\n"));
        assert!(bytes.ends_with(b"00010009peel\n0000"));

        let answer = b"000eversion 2\n000cagent=x\n0000";
        assert_eq!(lines(answer).unwrap(), ["version 2", "agent=x"]);
        for bad in [
            &b"<!doctype html>"[..],
            b"00",
            b"000eversion",
            b"000aERR no",
        ] {
            assert!(lines(bad).is_err(), "{bad:?}");
        }
    }

    /// However the network cuts the answer into pieces.
    #[test]
    fn a_pack_is_put_together_from_its_channel() {
        let answer = b"0011shallow-info\n0035shallow 0123456789012345678901234567890123456789\n\
            0001000dpackfile\n0008\x01PAC0009\x02slow0008\x01K120000";
        for size in [1, 3, 7, answer.len()] {
            let mut reader = PackReader::default();
            for piece in answer.chunks(size) {
                reader.write_all(piece).unwrap();
            }
            assert_eq!(reader.pack, b"PACK12", "{size}");
            assert!(reader.waiting.is_empty() && reader.in_pack);
        }
        let mut reader = PackReader::default();
        let refusal = b"0025ERR upload-pack: not our ref 0123";
        assert!(reader.write_all(refusal).is_err());
        let error = refused(&reader.error.unwrap());
        assert_eq!(error.code(), SourceErrorCode::GitRefNotFound);
    }
}
