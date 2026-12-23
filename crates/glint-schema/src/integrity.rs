//! `package-integrity.json` (PKG-006): the optional list of a package's files
//! with their digests.
//!
//! *Proposed* v1 format, documented in `docs/architecture/package-integrity.md`
//! and `schemas/glint-package-integrity-v1.schema.json`. It says which bytes
//! belong together, not who wrote them: whoever changes a package can write a
//! new list, so it is no signature.

use std::collections::BTreeMap;
use std::fmt;

use serde_json::Value;

use crate::strict_json;

/// Largest accepted `package-integrity.json`, in bytes (4 MiB), enough for the
/// most files a package may have.
pub const MAX_PACKAGE_INTEGRITY_BYTES: usize = 4 * 1024 * 1024;

/// The only `schemaVersion` of `package-integrity.json` this crate understands.
pub const SUPPORTED_PACKAGE_INTEGRITY_SCHEMA_VERSION: u32 = 1;

const DIGEST_PREFIX: &str = "sha256:";

/// A parsed `package-integrity.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PackageIntegrity {
    /// How many files the package has, not counting `package-integrity.json`.
    pub file_count: u64,
    /// SHA-256 of every file, by its path in the package.
    pub files: BTreeMap<String, [u8; 32]>,
}

/// Why a `package-integrity.json` cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrityError {
    pointer: String,
    message: String,
}

impl IntegrityError {
    fn new(pointer: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            pointer: pointer.into(),
            message: message.into(),
        }
    }

    /// JSON Pointer to the offending value; empty for the document itself.
    pub fn pointer(&self) -> &str {
        &self.pointer
    }

    /// What is wrong with it.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for IntegrityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.pointer.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "{}: {}", self.pointer, self.message)
        }
    }
}

impl std::error::Error for IntegrityError {}

/// Parse a `package-integrity.json` document. Every field is required, and
/// nothing besides them is accepted except the `$schema` editor hint.
///
/// # Errors
///
/// Returns the first problem found.
pub fn parse_package_integrity(bytes: &[u8]) -> Result<PackageIntegrity, IntegrityError> {
    if bytes.len() > MAX_PACKAGE_INTEGRITY_BYTES {
        return Err(IntegrityError::new(
            "",
            format!("larger than {MAX_PACKAGE_INTEGRITY_BYTES} bytes"),
        ));
    }
    let text =
        std::str::from_utf8(bytes).map_err(|_| IntegrityError::new("", "not valid UTF-8 text"))?;
    let value = strict_json::parse(text)
        .map_err(|error| IntegrityError::new("", error.message().to_owned()))?;
    let Value::Object(mut root) = value else {
        return Err(IntegrityError::new("", "must be a JSON object"));
    };
    let mut take = |key: &str| {
        root.remove(key)
            .ok_or_else(|| IntegrityError::new("", format!("`{key}` is missing")))
    };

    // The version first: a later format may have other fields.
    if take("schemaVersion")?.as_u64() != Some(SUPPORTED_PACKAGE_INTEGRITY_SCHEMA_VERSION.into()) {
        return Err(IntegrityError::new(
            "/schemaVersion",
            format!("must be {SUPPORTED_PACKAGE_INTEGRITY_SCHEMA_VERSION}"),
        ));
    }
    let file_count = take("fileCount")?
        .as_u64()
        .ok_or_else(|| IntegrityError::new("/fileCount", "must be a whole number"))?;
    let Value::Object(entries) = take("files")? else {
        return Err(IntegrityError::new("/files", "must be an object"));
    };
    if let Some(key) = root.keys().find(|key| *key != "$schema") {
        return Err(IntegrityError::new("", format!("unknown field `{key}`")));
    }

    let mut files = BTreeMap::new();
    for (path, value) in entries {
        let digest = value.as_str().and_then(parse_digest).ok_or_else(|| {
            IntegrityError::new(
                format!("/files/{}", path.replace('~', "~0").replace('/', "~1")),
                "must be `sha256:` and 64 lowercase hexadecimal digits",
            )
        })?;
        files.insert(path, digest);
    }
    Ok(PackageIntegrity { file_count, files })
}

fn parse_digest(text: &str) -> Option<[u8; 32]> {
    let hex = text.strip_prefix(DIGEST_PREFIX)?.as_bytes();
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    if hex.len() != 64 {
        return None;
    }
    let mut digest = [0u8; 32];
    for (byte, pair) in digest.iter_mut().zip(hex.chunks_exact(2)) {
        *byte = (digit(pair[0])? << 4) | digit(pair[1])?;
    }
    Some(digest)
}
