//! Registries: where themes can be discovered (REG-001 to REG-005).
//!
//! A **registry** is a Git repository with a `registry.json`, a small
//! discovery index ([`RegistryIndex`]). Glint reads that one file over
//! `https` from the repository's host; it never clones a repository and never
//! downloads a theme or a preview to list or search.
//!
//! - [`RegistryConfig`]: the bundled official registry and those the user
//!   added to `config.toml` (REG-002). The official URL is a default like any
//!   other and nothing else in Glint knows it (REG-005).
//! - [`Repository`]: what a repository's file is called on its host, and
//!   whether a repository is a registry or a single theme (REG-003).
//! - [`RegistryClient`]: the index of a registry, from its cache or the
//!   network, and one preview at a time (REG-001, REG-004).
//! - [`Fetcher`]: a theme from a registry, a link or a Git repository, as a file,
//!   and a newer version of an installed one (SRC-005, INS-008).
//! - [`search`], [`newest`] and [`find`]: over an index in memory (REG-004).
//!
//! An index is not trusted. It names an archive and its digest; the archive
//! still passes the strict package reader, and nothing here installs or
//! activates anything. Installed themes and the bundled default theme never
//! need a registry.
//!
//! See `docs/architecture/registries.md` for the states and the cache.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod client;
mod config;
mod error;
mod fetch;
mod repository;
mod search;

pub use client::{Listing, ListingState, PREVIEW_MAX_BYTES, RegistryClient};
pub use config::{RegistryConfig, RegistryEdit};
pub use error::{RegistryError, RegistryErrorCode};
pub use fetch::{FetchError, Fetched, Fetcher, InstalledRelease, Newer};
pub use glint_schema::{Registry, RegistryEntry, RegistryIndex};
pub use repository::{Repository, RepositoryKind};
pub use search::{find, newest, search};
