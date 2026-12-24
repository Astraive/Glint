//! The `glint://<package>/` origin of one installed package (RND-001).

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use glint_package::{PackageError, PackageLimits, archive_files, validate_entry_name};
use sha2::{Digest, Sha256};

use crate::lockdown::RESPONSE_HEADERS;
use crate::policy::{CONTENT_SECURITY_POLICY, RefusalReason};

/// The URL scheme of theme assets. Adapters register it as a secure,
/// standard scheme, so that every package gets an origin of its own.
pub const SCHEME: &str = "glint";

/// Serves the files of one installed, immutable package and nothing else.
#[derive(Debug)]
pub struct AssetOrigin {
    base_url: String,
    root: PathBuf,
    files: BTreeMap<String, FileIdentity>,
}

#[derive(Debug)]
struct FileIdentity {
    size: u64,
    sha256: [u8; 32],
}

/// Why a package cannot be served.
#[derive(Debug)]
#[non_exhaustive]
pub enum OriginError {
    /// The stored archive is no longer the one with this digest.
    Changed,
    /// The stored archive cannot be read.
    Io(io::Error),
    /// The stored archive is not a readable package.
    Package(PackageError),
}

impl fmt::Display for OriginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Changed => f.write_str("the stored package no longer matches its digest"),
            Self::Io(error) => write!(f, "cannot read the stored package: {error}"),
            Self::Package(error) => write!(f, "cannot list the stored package: {error}"),
        }
    }
}

impl std::error::Error for OriginError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Changed => None,
            Self::Io(error) => Some(error),
            Self::Package(error) => Some(error),
        }
    }
}

/// The complete answer to one asset request, ready for a webview API.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AssetResponse {
    /// HTTP status: 200, 403 (not this package's origin), 404 (no such
    /// asset), 405 (not a read) or 500 (the stored file is damaged).
    pub status: u16,
    /// Content type of the body.
    pub content_type: &'static str,
    /// Empty unless the status is 200 and the method was `GET`.
    pub body: Vec<u8>,
    /// Set for every status but 200.
    pub refusal: Option<RefusalReason>,
}

impl AssetResponse {
    fn refused(status: u16, reason: RefusalReason) -> Self {
        Self {
            status,
            content_type: "text/plain",
            body: Vec::new(),
            refusal: Some(reason),
        }
    }

    /// The reason phrase that belongs to the status.
    pub fn status_text(&self) -> &'static str {
        match self.status {
            200 => "OK",
            403 => "Forbidden",
            404 => "Not Found",
            405 => "Method Not Allowed",
            _ => "Internal Server Error",
        }
    }

    /// Every header the adapter must send, the policy included. `Content-Type`
    /// has to be a real header: with `nosniff`, WebKitGTK judges style sheets
    /// by it alone.
    pub fn headers(&self) -> [(&'static str, &'static str); 8] {
        let [dns, permissions] = RESPONSE_HEADERS;
        [
            ("Content-Type", self.content_type),
            ("Content-Security-Policy", CONTENT_SECURITY_POLICY),
            ("X-Content-Type-Options", "nosniff"),
            ("Referrer-Policy", "no-referrer"),
            ("Cross-Origin-Resource-Policy", "same-origin"),
            ("Cache-Control", "no-store"),
            dns,
            permissions,
        ]
    }
}

impl AssetOrigin {
    /// Opens the origin of an installed release: `digest`, `archive` and
    /// `root` are the installer's `InstalledPackage` fields `digest`,
    /// `archive_path` and `path`.
    ///
    /// The archive is hashed again, and only its own regular files are
    /// servable, whatever else lies in or beside `root`.
    ///
    /// # Errors
    ///
    /// Returns an [`OriginError`] when the archive cannot be read or is not
    /// the one that was installed.
    pub fn open(
        digest: &str,
        archive: &Path,
        root: impl Into<PathBuf>,
    ) -> Result<Self, OriginError> {
        if hex(&hash_file(archive).map_err(OriginError::Io)?) != digest {
            return Err(OriginError::Changed);
        }
        let files = archive_files(archive, &PackageLimits::default())
            .map_err(OriginError::Package)?
            .into_iter()
            .map(|file| {
                let identity = FileIdentity {
                    size: file.size,
                    sha256: file.sha256,
                };
                (file.path, identity)
            })
            .collect();
        Ok(Self {
            // A leading letter keeps an all-digit host from being read as an
            // IPv4 address; 128 bits of the digest fit a DNS label.
            base_url: format!("{SCHEME}://p{}/", &digest[..32]),
            root: root.into(),
            files,
        })
    }

    /// The origin with a trailing slash, for example `glint://p0f3a.../`.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// The URL of a packaged file, such as a surface's `entry`. `None` when
    /// the package has no such file.
    pub fn url(&self, path: &str) -> Option<String> {
        self.files.contains_key(path).then(|| {
            let mut url = self.base_url.clone();
            for byte in path.bytes() {
                if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
                    url.push(char::from(byte));
                } else {
                    url.push_str(&format!("%{byte:02X}"));
                }
            }
            url
        })
    }

    /// Every file and its digest, by name. Two releases show a page alike when
    /// the files that it loads are the same in both.
    pub fn digests(&self) -> impl Iterator<Item = (&str, &[u8; 32])> {
        self.files
            .iter()
            .map(|(name, file)| (name.as_str(), &file.sha256))
    }

    /// Answers one request. Refusals carry no detail that a theme could use to
    /// tell a missing file from a forbidden one.
    pub fn respond(&self, method: &str, url: &str) -> AssetResponse {
        let Some(path) = url.strip_prefix(&self.base_url) else {
            return AssetResponse::refused(403, RefusalReason::of_url(url));
        };
        if !matches!(method, "GET" | "HEAD") {
            return AssetResponse::refused(405, RefusalReason::Method);
        }
        let path = path.split(['?', '#']).next().unwrap_or_default();
        let Some((name, file)) = percent_decode(path)
            .filter(|name| {
                validate_entry_name(name, &PackageLimits::default())
                    .is_ok_and(|(_, is_dir)| !is_dir)
            })
            .and_then(|name| String::from_utf8(name).ok())
            .and_then(|name| self.files.get_key_value(&name))
        else {
            return AssetResponse::refused(404, RefusalReason::NoSuchAsset);
        };
        // `name` is the index's own spelling, so nothing from the URL reaches
        // the file system.
        let Some(body) = read_unchanged(&self.root.join(name), file) else {
            return AssetResponse::refused(500, RefusalReason::DamagedAsset);
        };
        AssetResponse {
            status: 200,
            content_type: content_type(name),
            body: if method == "HEAD" { Vec::new() } else { body },
            refusal: None,
        }
    }
}

/// The file's content, or `None` when it is not what the archive holds.
fn read_unchanged(path: &Path, expected: &FileIdentity) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    File::open(path)
        .ok()?
        .take(expected.size + 1)
        .read_to_end(&mut body)
        .ok()?;
    (Sha256::digest(&body)[..] == expected.sha256).then_some(body)
}

fn hash_file(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(hasher.finalize().to_vec()),
            read => hasher.update(&buffer[..read]),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Decodes `%XX` once. `None` for a malformed escape.
fn percent_decode(path: &str) -> Option<Vec<u8>> {
    let mut bytes = path.bytes();
    let mut decoded = Vec::with_capacity(path.len());
    while let Some(byte) = bytes.next() {
        decoded.push(if byte == b'%' {
            let high = char::from(bytes.next()?).to_digit(16)?;
            let low = char::from(bytes.next()?).to_digit(16)?;
            u8::try_from(high * 16 + low).ok()?
        } else {
            byte
        });
    }
    Some(decoded)
}

/// By extension only: with `nosniff`, an unknown type is never run.
fn content_type(name: &str) -> &'static str {
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    match extension.to_ascii_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "txt" | "md" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    }
}
