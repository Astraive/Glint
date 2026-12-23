//! Themes straight from a Git repository (SRC-003 to SRC-007), without the
//! Git program.
//!
//! [`GitSource`] resolves a branch or tag to a commit, downloads one directory
//! of that commit and packs it like a local theme directory. It is the reading
//! half of a Git client and nothing more: `https` through Glint's bounded
//! [`HttpClient`], protocol version 2, a history of depth one, and only the
//! files of the asked directory where the server supports a filter.
//!
//! # What a repository cannot do
//!
//! There is no working tree, no `.git` directory, no configuration, and nothing
//! that starts a program. Hooks, filters and `.gitattributes` are therefore
//! data like any other file. A submodule, a symbolic link or a Git LFS pointer
//! in the theme is refused with its own code, because what the author sees is
//! not what is in the commit. Names are checked before anything is written,
//! and the packed theme passes the same strict reader as every other source.
//!
//! # Cache
//!
//! Objects are kept per repository in the cache directory, named by their
//! object ID and checked against it whenever they are read, so a damaged one
//! is downloaded again. A lock file per repository lets one process at a time
//! use it; repositories that were not used for a while, or longest when there
//! is too much, are removed.

mod cache;
mod pack;
mod wire;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glint_package::{
    PROJECT_DIR_NAMES, PackageError, PackageLimits, PathRejection, is_excluded_name,
    pack_directory_with_limits, validate_entry_name,
};

use self::cache::{Cache, Store};
use self::wire::Remote;
use crate::artifact::{Download, RemoteOrigin, stage_with};
use crate::http::{HttpClient, HttpErrorKind, host_of};
use crate::{
    PackageSource, SourceError, SourceErrorCode, SourceKind, StagedPackage, ThemeSource, to_hex,
};

/// Rounds of asking for objects that are missing: the commit with its
/// directories, the files, and once more after a damaged cache.
const MAX_ROUNDS: usize = 3;
/// Limit on all directories of a theme together, with the entries that are not
/// part of it. The usual ones have a few kilobytes.
const MAX_DIRECTORY_BYTES: u64 = 64 * 1024 * 1024;
/// How the first line of a Git LFS pointer begins.
const LFS_POINTER: &[u8] = b"version https://git-lfs.github.com/spec/";

/// The name and password (or token) for a Git server.
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    /// The user name; many servers take any with a token.
    pub username: String,
    /// The password or token.
    pub password: String,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Credentials(..)")
    }
}

/// Looks up the credentials for a host, given as `host` or `host:port`, in the
/// system's credential manager. Asked only after that host wanted a sign-in.
pub type CredentialLookup = Arc<dyn Fn(&str) -> Option<Credentials> + Send + Sync>;

/// A Git object ID (SHA-1).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Oid([u8; 20]);

impl Oid {
    /// Exactly 40 hexadecimal digits.
    fn parse(text: &str) -> Option<Self> {
        let digits = text.as_bytes();
        if digits.len() != 40 || !digits.iter().all(u8::is_ascii_hexdigit) {
            return None;
        }
        let mut id = [0; 20];
        for (byte, pair) in id.iter_mut().zip(text.as_bytes().chunks(2)) {
            *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
        }
        Some(Self(id))
    }
}

impl fmt::Display for Oid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&to_hex(&self.0))
    }
}

impl fmt::Debug for Oid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// The type of a Git object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Commit,
    Tree,
    Blob,
    Tag,
}

impl Kind {
    const ALL: [Kind; 4] = [Kind::Commit, Kind::Tree, Kind::Blob, Kind::Tag];

    fn as_str(self) -> &'static str {
        match self {
            Kind::Commit => "commit",
            Kind::Tree => "tree",
            Kind::Blob => "blob",
            Kind::Tag => "tag",
        }
    }
}

/// A theme from Git, packed: the archive, and the commit it is from.
#[derive(Debug)]
pub struct GitDownload {
    /// The deterministic archive of the directory.
    pub archive: Download,
    /// Where it came from, with the resolved commit.
    pub origin: RemoteOrigin,
}

/// Resolver for [`ThemeSource::Git`]. See the [module docs](self).
#[derive(Clone)]
pub struct GitSource {
    http: HttpClient,
    credentials: Option<CredentialLookup>,
    cache: Cache,
    limits: PackageLimits,
}

impl fmt::Debug for GitSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitSource")
            .field("cache", &self.cache)
            .finish_non_exhaustive()
    }
}

impl GitSource {
    /// A resolver that asks servers with `http` and keeps what it downloads
    /// below the directory `cache`, which it creates.
    pub fn new(http: HttpClient, cache: PathBuf) -> Self {
        Self {
            http,
            credentials: None,
            cache: Cache::new(cache),
            limits: PackageLimits::default(),
        }
    }

    /// Where to look when a server wants a sign-in. Without it, or when it has
    /// nothing for the host, such a repository is
    /// [`SourceErrorCode::AuthRequired`].
    #[must_use]
    pub fn with_credentials(mut self, lookup: CredentialLookup) -> Self {
        self.credentials = Some(lookup);
        self
    }

    /// The commit that `reference` (a branch, a tag or a whole commit ID; the
    /// default branch without one) names now, in lowercase hexadecimal.
    ///
    /// # Errors
    ///
    /// [`SourceErrorCode::GitRefNotFound`], and those of the network.
    pub fn resolve(&self, url: &str, reference: Option<&str>) -> Result<String, SourceError> {
        if let Some(commit) = reference.and_then(Oid::parse) {
            return Ok(commit.to_string());
        }
        self.connect(url)?
            .resolve(reference)
            .map(|id| id.to_string())
    }

    /// Download the directory `subpath` (the root without one) of the
    /// repository `url` at `reference` and pack it into a private file in
    /// `dir`.
    ///
    /// # Errors
    ///
    /// Those of the network, the `GLINT_SOURCE_GIT_*` codes, and
    /// [`SourceErrorCode::PackageRejected`] when the directory is no theme.
    /// Nothing is left in `dir` then.
    pub fn download(
        &self,
        url: &str,
        reference: Option<&str>,
        subpath: Option<&str>,
        dir: &Path,
    ) -> Result<GitDownload, SourceError> {
        let found = self.download_locked(url, reference, subpath, dir);
        // Also after a refusal, which leaves what it had downloaded.
        self.cache.evict();
        found
    }

    /// [`download`](Self::download) while the repository's cache is locked.
    fn download_locked(
        &self,
        url: &str,
        reference: Option<&str>,
        subpath: Option<&str>,
        dir: &Path,
    ) -> Result<GitDownload, SourceError> {
        let store = self.cache.open(url)?;
        let mut checkout = Checkout {
            source: self,
            url,
            remote: None,
            store: &store,
        };
        let commit = match reference.and_then(Oid::parse) {
            Some(commit) => commit,
            None => checkout.remote()?.resolve(reference)?,
        };
        let files = checkout.list(commit, subpath)?;
        Ok(GitDownload {
            archive: self.pack(&store, &files, dir)?,
            origin: RemoteOrigin::Git {
                url: url.to_owned(),
                reference: reference.map(str::to_owned),
                subpath: subpath.map(str::to_owned),
                commit: commit.to_string(),
            },
        })
    }

    fn connect(&self, url: &str) -> Result<Remote<'_>, SourceError> {
        match Remote::open(&self.http, url, None) {
            Err(SourceError::Download(error)) if error.kind() == HttpErrorKind::AuthRequired => {
                let host = host_of(url);
                let found = self.credentials.as_ref().and_then(|lookup| lookup(&host));
                match found {
                    Some(credentials) => Remote::open(&self.http, url, Some(&credentials)),
                    None => Err(SourceError::Download(error)),
                }
            }
            other => other,
        }
    }

    /// Write `files` into a private directory and pack that.
    fn pack(&self, store: &Store, files: &[File], dir: &Path) -> Result<Download, SourceError> {
        let io = |context| move |source| SourceError::Io { context, source };
        let tree = tempfile::Builder::new()
            .prefix("git-")
            .tempdir_in(dir)
            .map_err(io("create a directory for the theme"))?;
        let mut total = 0_u64;
        for file in files {
            let (_, content) = store
                .read(file.id)
                .filter(|(kind, _)| *kind == Kind::Blob)
                .ok_or_else(|| protocol(format!("the file {} is damaged", file.path)))?;
            if content.starts_with(LFS_POINTER) {
                return Err(SourceError::Git {
                    code: SourceErrorCode::GitLfsPointer,
                    detail: format!(
                        "{} is only a pointer to a file in Git LFS, which Glint does not fetch; \
                         the author can commit the file itself or publish a .glint",
                        file.path
                    ),
                });
            }
            total += content.len() as u64;
            if total > self.limits.max_total_uncompressed {
                return Err(PackageError::TotalTooLarge {
                    limit: self.limits.max_total_uncompressed,
                }
                .into());
            }
            let target = tree.path().join(&file.path);
            let parent = target.parent().expect("a file is in a directory");
            fs::create_dir_all(parent).map_err(io("create a directory of the theme"))?;
            fs::File::create_new(&target)
                .and_then(|mut out| out.write_all(&content))
                .map_err(io("write a file of the theme"))?;
        }
        let archive = tempfile::Builder::new()
            .prefix("git-")
            .suffix(".glint")
            .tempfile_in(dir)
            .map_err(io("create a file for the archive"))?
            .into_temp_path();
        let packed = pack_directory_with_limits(tree.path(), &archive, &self.limits)?;
        Ok(Download::new(archive, packed.sha256_hex()))
    }
}

impl PackageSource for GitSource {
    fn supports(&self, kind: SourceKind) -> bool {
        kind == SourceKind::Git
    }

    fn stage(
        &self,
        source: &ThemeSource,
        staging_root: &Path,
    ) -> Result<StagedPackage, SourceError> {
        let ThemeSource::Git {
            url,
            reference,
            subpath,
        } = source
        else {
            return Err(SourceError::Unsupported {
                kind: source.kind(),
                note: "this resolver reads Git repositories only",
            });
        };
        let found = self.download(url, reference.as_deref(), subpath.as_deref(), staging_root)?;
        stage_with(
            found.archive.path(),
            &found.origin,
            &self.limits,
            staging_root,
        )
    }
}

/// A file of the theme.
struct File {
    /// Below the theme's directory, with `/`.
    path: String,
    id: Oid,
}

/// An entry of a directory.
struct Entry<'a> {
    mode: &'a [u8],
    name: &'a [u8],
    id: Oid,
}

/// What one download needs to share.
struct Checkout<'a> {
    source: &'a GitSource,
    url: &'a str,
    /// Connected when it is first needed: a commit that is cached whole needs
    /// no network.
    remote: Option<Remote<'a>>,
    store: &'a Store,
}

/// Why [`Checkout::walk`] ended early.
enum Stop {
    /// These objects are not cached: directories, or files.
    Missing {
        trees: bool,
        ids: Vec<Oid>,
    },
    Failed(SourceError),
}

impl From<SourceError> for Stop {
    fn from(error: SourceError) -> Self {
        Stop::Failed(error)
    }
}

impl From<PackageError> for Stop {
    fn from(error: PackageError) -> Self {
        Stop::Failed(error.into())
    }
}

impl<'a> Checkout<'a> {
    fn remote(&mut self) -> Result<&mut Remote<'a>, SourceError> {
        if self.remote.is_none() {
            self.remote = Some(self.source.connect(self.url)?);
        }
        Ok(self.remote.as_mut().expect("just connected"))
    }

    /// The files of the theme in `subpath` at `commit`, all in the cache.
    fn list(&mut self, commit: Oid, subpath: Option<&str>) -> Result<Vec<File>, SourceError> {
        for round in 0..=MAX_ROUNDS {
            let (trees, ids) = match self.walk(commit, subpath) {
                Ok(files) => return Ok(files),
                Err(Stop::Failed(error)) => return Err(error),
                Err(Stop::Missing { trees, ids }) => (trees, ids),
            };
            if round == MAX_ROUNDS {
                break;
            }
            let store = self.store;
            let remote = self.remote()?;
            if trees {
                // Every directory of the commit, without a file if possible.
                remote.fetch(&[commit], true, store)?;
            } else {
                remote.fetch(&ids, false, store)?;
            }
        }
        Err(protocol("the server did not send what it was asked for"))
    }

    fn walk(&self, commit: Oid, subpath: Option<&str>) -> Result<Vec<File>, Stop> {
        let (kind, content) = self.store.read(commit).ok_or(Stop::Missing {
            trees: true,
            ids: vec![commit],
        })?;
        if kind != Kind::Commit {
            return Err(SourceError::Git {
                code: SourceErrorCode::GitRefNotFound,
                detail: format!("{commit} is a {}, not a commit", kind.as_str()),
            }
            .into());
        }
        let mut directory = std::str::from_utf8(content.get(..46).unwrap_or_default())
            .ok()
            .and_then(|line| line.strip_prefix("tree "))
            .and_then(|line| Oid::parse(line.trim_end_matches('\n')))
            .ok_or_else(|| protocol("the commit names no directory"))?;
        for name in subpath.into_iter().flat_map(|path| path.split('/')) {
            let content = self.tree(directory)?;
            directory = entries(&content)?
                .into_iter()
                .find(|entry| entry.name == name.as_bytes() && entry.mode == b"40000")
                .map(|entry| entry.id)
                .ok_or_else(|| SourceError::Git {
                    code: SourceErrorCode::GitPathNotFound,
                    detail: format!(
                        "there is no directory {} at commit {commit}",
                        subpath.unwrap_or_default()
                    ),
                })?;
        }

        let content = self.tree(directory)?;
        let root = entries(&content)?;
        let has = |name: &[u8]| root.iter().any(|entry| entry.name == name);
        if has(b"registry.json") {
            return Err(SourceError::Git {
                code: SourceErrorCode::GitRegistry,
                detail: "this is a registry, not a theme: it has a registry.json; add it with \
                         `glint registry add NAME URL` and install from it"
                    .into(),
            }
            .into());
        }
        if !has(b"glint.json") {
            return Err(PackageError::MissingManifest.into());
        }
        let mut theme = Theme {
            checkout: self,
            is_project: has(b"package.json"),
            files: Vec::new(),
            names: HashMap::new(),
            directory_bytes: 0,
        };
        theme.collect(&root, "")?;
        let files = theme.files;
        let missing: Vec<Oid> = files
            .iter()
            .map(|file| file.id)
            .collect::<HashSet<_>>()
            .into_iter()
            .filter(|id| self.store.read(*id).is_none())
            .collect();
        if missing.is_empty() {
            Ok(files)
        } else {
            Err(Stop::Missing {
                trees: false,
                ids: missing,
            })
        }
    }

    fn tree(&self, id: Oid) -> Result<Vec<u8>, Stop> {
        match self.store.read(id) {
            Some((Kind::Tree, content)) => Ok(content),
            Some(_) => Err(protocol(format!("{id} is not a directory")).into()),
            None => Err(Stop::Missing {
                trees: true,
                ids: vec![id],
            }),
        }
    }
}

/// Collects the files that the packer would take from a directory.
struct Theme<'a> {
    checkout: &'a Checkout<'a>,
    /// Has a `package.json`: then its sources are not part of the theme.
    is_project: bool,
    files: Vec<File>,
    /// Every path in lowercase: two that differ in case only would be one
    /// file on Windows.
    names: HashMap<String, String>,
    /// The size of every directory that was read, again for each time: one
    /// that is stored once can be in many places.
    directory_bytes: u64,
}

impl Theme<'_> {
    fn collect(&mut self, entries_here: &[Entry<'_>], base: &str) -> Result<(), Stop> {
        let limits = &self.checkout.source.limits;
        for entry in entries_here {
            let is_dir = entry.mode == b"40000";
            let name = String::from_utf8_lossy(entry.name);
            if is_excluded_name(&name, is_dir)
                || (base.is_empty()
                    && ((is_dir && self.is_project && PROJECT_DIR_NAMES.contains(&&*name))
                        || (!is_dir && name.ends_with(".glint"))))
            {
                continue;
            }
            let path = format!("{base}{name}");
            let refuse = |code, what| {
                Stop::Failed(SourceError::Git {
                    code,
                    detail: format!("{path} is {what}"),
                })
            };
            let unsafe_path = |reason| {
                Stop::Failed(
                    PackageError::UnsafePath {
                        name: path.clone(),
                        reason,
                    }
                    .into(),
                )
            };
            // Checked before anything is written. A name with a slash is not
            // one name.
            if std::str::from_utf8(entry.name).is_err() || name.contains('/') {
                return Err(protocol(format!("{path:?} is not a valid name")).into());
            }
            validate_entry_name(path.as_bytes(), limits).map_err(unsafe_path)?;
            let known = self.names.insert(path.to_ascii_lowercase(), path.clone());
            if let Some(first) = known {
                let second = path;
                return Err(PackageError::PathCollision { first, second }.into());
            }
            // Directories count too, before they are read: a few of them that
            // name each other many times unfold to any number.
            if self.names.len() > limits.max_entries {
                return Err(PackageError::TooManyEntries {
                    count: self.names.len(),
                    limit: limits.max_entries,
                }
                .into());
            }
            match entry.mode {
                b"40000" => {
                    if path.split('/').count() >= limits.max_depth {
                        return Err(unsafe_path(PathRejection::TooDeep));
                    }
                    let content = self.checkout.tree(entry.id)?;
                    self.directory_bytes += content.len() as u64;
                    if self.directory_bytes > MAX_DIRECTORY_BYTES {
                        return Err(protocol("the theme's directories are too large").into());
                    }
                    self.collect(&entries(&content)?, &format!("{path}/"))?;
                }
                // The mark that makes a file executable has no effect here.
                b"100644" | b"100755" | b"100664" => {
                    self.files.push(File { path, id: entry.id });
                }
                b"120000" => {
                    return Err(refuse(
                        SourceErrorCode::GitSymlink,
                        "a symbolic link; a theme has files and directories only",
                    ));
                }
                b"160000" => {
                    return Err(refuse(
                        SourceErrorCode::GitSubmodule,
                        "a submodule, which Glint does not fetch; the author can commit its files \
                         or publish a .glint",
                    ));
                }
                _ => return Err(protocol(format!("{path} has an unknown type")).into()),
            }
        }
        Ok(())
    }
}

/// The entries of a tree object: `MODE NAME\0` and a binary object ID each.
fn entries(tree: &[u8]) -> Result<Vec<Entry<'_>>, SourceError> {
    let mut found = Vec::new();
    let mut rest = tree;
    while !rest.is_empty() {
        let parsed = (|| {
            let space = rest.iter().position(|byte| *byte == b' ')?;
            let end = rest.iter().position(|byte| *byte == 0)?;
            let id = rest.get(end + 1..end + 21)?;
            let entry = Entry {
                mode: rest.get(..space)?,
                name: rest.get(space + 1..end)?,
                id: Oid(id.try_into().ok()?),
            };
            (!entry.name.is_empty()).then_some((entry, &rest[end + 21..]))
        })();
        let (entry, after) = parsed.ok_or_else(|| protocol("a directory is damaged"))?;
        found.push(entry);
        rest = after;
    }
    Ok(found)
}

/// The server sent something that is not Git, or not what was asked for.
fn protocol(detail: impl Into<String>) -> SourceError {
    SourceError::Git {
        code: SourceErrorCode::GitProtocol,
        detail: detail.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::{Oid, entries};

    #[test]
    fn an_object_id_is_forty_hexadecimal_digits() {
        let text = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(Oid::parse(text).unwrap().to_string(), text);
        let upper = Oid::parse(&text.to_uppercase()).unwrap();
        assert_eq!(upper.to_string(), text);
        for other in [
            "",
            "main",
            &text[1..],
            "+123456789abcdef0123456789abcdef01234567",
        ] {
            assert_eq!(Oid::parse(other), None, "{other}");
        }
    }

    #[test]
    fn a_damaged_directory_is_an_error() {
        let mut tree = b"100644 a.txt\0".to_vec();
        tree.extend([7; 20]);
        tree.extend(b"40000 dist\0");
        tree.extend([8; 20]);
        let found = entries(&tree).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(
            (found[1].mode, found[1].name),
            (&b"40000"[..], &b"dist"[..])
        );
        assert_eq!(found[1].id, Oid([8; 20]));
        for cut in [1, 6, 12, 20, tree.len() - 1] {
            assert!(entries(&tree[..cut]).is_err(), "{cut}");
        }
        assert!(entries(b"100644 \0aaaaaaaaaaaaaaaaaaaa").is_err());
    }
}
