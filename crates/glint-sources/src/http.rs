//! Glint's one HTTPS client (REG-001, SRC-005): bounded `GET` requests for
//! registry indexes, previews and theme archives.
//!
//! Every request, and every address a server redirects to, obeys the URL rules
//! of the [`url`](crate::url) module: `https` only, no credentials, no IP or
//! local host names. A name that resolves to a private, loopback or link-local
//! address is refused as well, which also covers DNS rebinding. Certificates
//! are checked with the operating system's own trust.
//!
//! `HTTPS_PROXY`, `ALL_PROXY` and `NO_PROXY` are honoured. Behind a proxy the
//! proxy looks names up, so the check of the address is the proxy's.
//!
//! A request sends its address, `User-Agent: glint/<version>` and, to ask
//! whether something changed, the `ETag` of the copy Glint has. No cookies, no
//! account, nothing about the computer or its installed themes. Errors name
//! the host only: a URL can hold a signed token.

use std::fmt;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use std::time::Duration;

use sha2::{Digest, Sha256};
use ureq::http::{StatusCode, Uri, header};
use ureq::tls::{Certificate, RootCerts, TlsConfig};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::{Agent, Body, Proxy};

use crate::url::https_url;

/// How long connecting, and each wait for more data, may take.
const STEP_TIMEOUT: Duration = Duration::from_secs(20);
/// How many redirects are followed.
const MAX_REDIRECTS: usize = 5;

/// Why a request failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HttpErrorKind {
    /// The address, or one it redirects to, is not a public `https` address.
    Refused,
    /// The server could not be reached: no network, unknown host, refused
    /// connection.
    Offline,
    /// The server did not answer, or not all of it, in time.
    Timeout,
    /// The server has nothing at that address.
    NotFound,
    /// The server asks for a sign-in, or forbids the address.
    AuthRequired,
    /// The answer is larger than allowed.
    TooLarge,
    /// The transfer failed in another way: an untrusted certificate, an error
    /// status, a connection that broke off.
    Failed,
    /// The answer could not be stored.
    Local,
}

/// A failed request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpError {
    kind: HttpErrorKind,
    detail: String,
}

impl HttpError {
    fn new(kind: HttpErrorKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
        }
    }

    /// Why it failed.
    pub fn kind(&self) -> HttpErrorKind {
        self.kind
    }
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.detail)
    }
}

impl std::error::Error for HttpError {}

/// The answer to [`HttpClient::get`].
#[derive(Debug)]
pub enum Answer {
    /// The copy with the given `ETag` is still the current one.
    NotModified,
    /// The current content.
    Content(Content),
}

/// A response body that has not been read yet.
#[derive(Debug)]
pub struct Content {
    body: Body,
    etag: Option<String>,
    host: String,
}

/// How much [`Content::copy_to`] stored, and what it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Copied {
    /// Size in bytes.
    pub size: u64,
    /// SHA-256 of the bytes.
    pub sha256: [u8; 32],
}

impl Content {
    /// The server's `ETag`, to ask with next time.
    pub fn etag(&self) -> Option<&str> {
        self.etag.as_deref()
    }

    /// Store the whole body in `out`, hashing it on the way.
    ///
    /// # Errors
    ///
    /// [`HttpErrorKind::TooLarge`] as soon as it is clear that the body has
    /// more than `max` bytes, before it is downloaded when the server says so;
    /// [`HttpErrorKind::Failed`] when it ends early. `out` then holds a part.
    pub fn copy_to(self, out: &mut dyn Write, max: u64) -> Result<Copied, HttpError> {
        let host = self.host;
        let too_large = || {
            HttpError::new(
                HttpErrorKind::TooLarge,
                format!("the answer of {host} is larger than the {max} bytes allowed"),
            )
        };
        let expected = self.body.content_length();
        if expected.is_some_and(|length| length > max) {
            return Err(too_large());
        }
        let mut reader = self.body.into_reader();
        let mut hash = Sha256::new();
        let mut size = 0_u64;
        let mut buffer = vec![0_u8; 64 * 1024];
        loop {
            let count = reader
                .read(&mut buffer)
                .map_err(|error| failure(&host, &ureq::Error::from(error)))?;
            if count == 0 {
                break;
            }
            size += count as u64;
            if size > max {
                return Err(too_large());
            }
            hash.update(&buffer[..count]);
            out.write_all(&buffer[..count]).map_err(|error| {
                HttpError::new(
                    HttpErrorKind::Local,
                    format!("could not store the download: {error}"),
                )
            })?;
        }
        if expected.is_some_and(|length| length != size) {
            return Err(HttpError::new(
                HttpErrorKind::Failed,
                format!("the connection to {host} broke off"),
            ));
        }
        Ok(Copied {
            size,
            sha256: hash.finalize().into(),
        })
    }

    /// [`copy_to`](Self::copy_to) into memory.
    ///
    /// # Errors
    ///
    /// Those of [`copy_to`](Self::copy_to).
    pub fn read(self, max: u64) -> Result<Vec<u8>, HttpError> {
        let mut bytes = Vec::new();
        self.copy_to(&mut bytes, max)?;
        Ok(bytes)
    }
}

/// The client. See the [module docs](self) for what it allows.
#[derive(Debug, Clone)]
pub struct HttpClient {
    agent: Agent,
}

impl Default for HttpClient {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpClient {
    /// A client with the system's certificates and the environment's proxy.
    pub fn new() -> Self {
        Self::build(RootCerts::PlatformVerifier, Proxy::try_from_env())
    }

    /// A client that reaches everything through the HTTP proxy `proxy` and
    /// trusts only the certificate authority `root_der`. Tests use it for a
    /// server of their own; every other rule stays in force.
    ///
    /// # Errors
    ///
    /// [`HttpErrorKind::Refused`] when `proxy` is not a proxy address.
    pub fn through_proxy(proxy: &str, root_der: &[u8]) -> Result<Self, HttpError> {
        let proxy = Proxy::new(proxy)
            .map_err(|_| HttpError::new(HttpErrorKind::Refused, "not a proxy address"))?;
        let root = Certificate::from_der(root_der).to_owned();
        Ok(Self::build(RootCerts::new_with_certs(&[root]), Some(proxy)))
    }

    fn build(roots: RootCerts, proxy: Option<Proxy>) -> Self {
        let tls = TlsConfig::builder()
            .root_certs(roots)
            .unversioned_rustls_crypto_provider(Arc::new(
                rustls::crypto::aws_lc_rs::default_provider(),
            ))
            .build();
        // Redirects are followed by `get`, which checks each address.
        let config = Agent::config_builder()
            .https_only(true)
            .http_status_as_error(false)
            .max_redirects(0)
            .tls_config(tls)
            .proxy(proxy)
            .user_agent(concat!("glint/", env!("CARGO_PKG_VERSION")))
            .timeout_connect(Some(STEP_TIMEOUT))
            .timeout_recv_response(Some(STEP_TIMEOUT))
            .timeout_per_read(Some(STEP_TIMEOUT))
            .build();
        Self {
            agent: Agent::with_parts(
                config,
                DefaultConnector::default(),
                PublicResolver::default(),
            ),
        }
    }

    /// `GET url`, following redirects. With `etag` the server may answer that
    /// the copy with it is current. The request may take `timeout`, reading
    /// the content included.
    ///
    /// # Errors
    ///
    /// An [`HttpError`]; every status but success and "not modified" is one.
    pub fn get(
        &self,
        url: &str,
        etag: Option<&str>,
        timeout: Duration,
    ) -> Result<Answer, HttpError> {
        let mut url = checked(url)?;
        for _ in 0..=MAX_REDIRECTS {
            let host = host_of(&url);
            let mut request = self.agent.get(url.as_str());
            if let Some(etag) = etag {
                request = request.header(header::IF_NONE_MATCH, etag);
            }
            let response = request
                .config()
                .timeout_global(Some(timeout))
                .build()
                .call()
                .map_err(|error| failure(&host, &error))?;
            let status = response.status();
            let text = |name: header::HeaderName| {
                response
                    .headers()
                    .get(name)
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_owned)
            };
            if status == StatusCode::NOT_MODIFIED && etag.is_some() {
                return Ok(Answer::NotModified);
            }
            if status.is_redirection() {
                let target = text(header::LOCATION).ok_or_else(|| {
                    HttpError::new(
                        HttpErrorKind::Failed,
                        format!("{host} answered with a redirect to nowhere"),
                    )
                })?;
                url = redirect(&url, &target)?;
                continue;
            }
            if status.is_success() {
                let etag = text(header::ETAG);
                return Ok(Answer::Content(Content {
                    body: response.into_body(),
                    etag,
                    host,
                }));
            }
            let (kind, what) = match status.as_u16() {
                404 | 410 => (HttpErrorKind::NotFound, "has nothing at this address"),
                401 | 403 => (HttpErrorKind::AuthRequired, "asks for a sign-in"),
                _ => (HttpErrorKind::Failed, "answered with an error"),
            };
            return Err(HttpError::new(
                kind,
                format!("{host} {what} (HTTP {})", status.as_u16()),
            ));
        }
        Err(HttpError::new(
            HttpErrorKind::Failed,
            format!("{} redirects too often", host_of(&url)),
        ))
    }
}

fn checked(url: &str) -> Result<String, HttpError> {
    https_url(url).map_err(|error| HttpError::new(HttpErrorKind::Refused, error.to_string()))
}

/// The host of a [`checked`] URL.
fn host_of(url: &str) -> String {
    url.trim_start_matches("https://")
        .split(['/', '?'])
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// The address that `location` means at `url`: absolute, or a path on the same
/// host. No server Glint talks to needs the other relative forms.
fn redirect(url: &str, location: &str) -> Result<String, HttpError> {
    let host = host_of(url);
    let absolute = if location.starts_with('/') && !location.starts_with("//") {
        format!("https://{host}{location}")
    } else {
        location.to_owned()
    };
    https_url(&absolute).map_err(|error| {
        HttpError::new(
            HttpErrorKind::Refused,
            format!("{host} redirects to an address that is not allowed: {error}"),
        )
    })
}

fn failure(host: &str, error: &ureq::Error) -> HttpError {
    use std::io::ErrorKind as Io;
    let (kind, detail) = match error {
        ureq::Error::Timeout(_) => (
            HttpErrorKind::Timeout,
            format!("{host} did not answer in time"),
        ),
        ureq::Error::Io(io) if io.kind() == Io::TimedOut => (
            HttpErrorKind::Timeout,
            format!("{host} did not answer in time"),
        ),
        ureq::Error::Io(io)
            if matches!(
                io.kind(),
                Io::UnexpectedEof | Io::BrokenPipe | Io::ConnectionAborted | Io::ConnectionReset
            ) =>
        {
            (
                HttpErrorKind::Failed,
                format!("the connection to {host} broke off"),
            )
        }
        ureq::Error::Io(io)
            if io
                .get_ref()
                .is_some_and(|cause| cause.is::<rustls::Error>()) =>
        {
            (
                HttpErrorKind::Failed,
                format!("no secure connection to {host}: {io}"),
            )
        }
        ureq::Error::Rustls(tls) => (
            HttpErrorKind::Failed,
            format!("no secure connection to {host}: {tls}"),
        ),
        ureq::Error::Other(cause) if cause.is::<PrivateAddress>() => (
            HttpErrorKind::Refused,
            format!("{host} is not on the public internet"),
        ),
        ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed
        | ureq::Error::Io(_)
        | ureq::Error::ConnectProxyFailed(_) => (
            HttpErrorKind::Offline,
            format!("{host} could not be reached ({error})"),
        ),
        _ => (
            HttpErrorKind::Failed,
            format!("the request to {host} failed ({error})"),
        ),
    };
    HttpError::new(kind, detail)
}

/// A host name that resolves to addresses on this computer or network only.
#[derive(Debug)]
struct PrivateAddress;

impl fmt::Display for PrivateAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a public address")
    }
}

impl std::error::Error for PrivateAddress {}

/// The system's resolver without private addresses. The addresses it returns
/// are the ones connected to, so a second lookup cannot change them.
#[derive(Debug, Default)]
struct PublicResolver(DefaultResolver);

impl Resolver for PublicResolver {
    fn resolve(
        &self,
        uri: &Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let found = self.0.resolve(uri, config, timeout)?;
        // The user's own proxy may well be on their network.
        if config.proxy().is_some_and(|proxy| proxy.uri() == uri) {
            return Ok(found);
        }
        let mut public = self.empty();
        for address in found.iter().filter(|address| is_public(address.ip())) {
            public.push(*address);
        }
        if public.is_empty() {
            return Err(ureq::Error::Other(Box::new(PrivateAddress)));
        }
        Ok(public)
    }
}

/// Whether `ip` can belong to a server on the public internet.
fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_documentation()
                || a == 0
                || a >= 224
                || (a == 100 && (64..128).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 198 && (18..20).contains(&b)))
        }
        IpAddr::V6(ip) => {
            let segments = ip.segments();
            // An IPv4 address inside (mapped, or translated by NAT64).
            let inner = match segments {
                [0, 0, 0, 0, 0, 0xffff, ..] | [0x64, 0xff9b, 0, 0, 0, 0, ..] => {
                    let [.., a, b, c, d] = ip.octets();
                    Some(Ipv4Addr::new(a, b, c, d))
                }
                _ => None,
            };
            match inner {
                Some(inner) => is_public(IpAddr::V4(inner)),
                // Global unicast is 2000::/3; 2001:db8::/32 is documentation.
                None => is_global_unicast(ip) && segments[..2] != [0x2001, 0xdb8],
            }
        }
    }
}

fn is_global_unicast(ip: Ipv6Addr) -> bool {
    ip.segments()[0] & 0xe000 == 0x2000
}

#[cfg(test)]
mod tests {
    use ureq::Proxy;
    use ureq::config::Config;
    use ureq::unversioned::resolver::Resolver;
    use ureq::unversioned::transport::NextTimeout;

    use super::{HttpErrorKind, PublicResolver, failure, is_public, redirect};

    /// The one name that is sure to resolve without a network.
    #[test]
    fn a_name_for_this_computer_is_refused_unless_it_is_the_proxy() {
        let resolver = PublicResolver::default();
        let uri = "http://localhost:3128".parse().unwrap();
        let error = resolver
            .resolve(&uri, &Config::default(), NextTimeout::default())
            .unwrap_err();
        let error = failure("localhost", &error);
        assert_eq!(error.kind(), HttpErrorKind::Refused, "{error}");

        let proxy = Proxy::new("http://localhost:3128").unwrap();
        let config = Config::builder().proxy(Some(proxy.clone())).build();
        let found = resolver
            .resolve(proxy.uri(), &config, NextTimeout::default())
            .unwrap();
        assert!(!found.is_empty());
    }

    #[test]
    fn only_public_addresses_are_connected_to() {
        for public in [
            "140.82.121.4",
            "1.1.1.1",
            "2606:4700::1111",
            "64:ff9b::101:101",
        ] {
            assert!(is_public(public.parse().unwrap()), "{public}");
        }
        for private in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "198.18.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "fe80::1",
            "fd00::1",
            "ff02::1",
            "::ffff:127.0.0.1",
            "::ffff:192.168.1.1",
            "64:ff9b::7f00:1",
            "2001:db8::1",
        ] {
            assert!(!is_public(private.parse().unwrap()), "{private}");
        }
    }

    #[test]
    fn a_redirect_keeps_every_url_rule() {
        let at = "https://a.example/one?token=1";
        assert_eq!(redirect(at, "/two").unwrap(), "https://a.example/two");
        assert_eq!(
            redirect(at, "https://b.example/two?sig=a%2Fb").unwrap(),
            "https://b.example/two?sig=a%2Fb"
        );
        for refused in [
            "http://a.example/two",
            "HTTP://a.example/two",
            "file:///etc/passwd",
            "ftp://a.example/two",
            "//b.example/two",
            "two",
            "https://127.0.0.1/two",
            "https://[::1]/two",
            "https://localhost/two",
            "https://user:pw@a.example/two",
        ] {
            assert!(redirect(at, refused).is_err(), "{refused}");
        }
    }
}
