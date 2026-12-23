//! What a host shows in a surface and what it reports back.

use std::collections::BTreeSet;
use std::path::PathBuf;

use glint_platform::CapabilityId;
use glint_schema::{ColorScheme, PackageRelease, Platform, TokenFile};

use crate::{BackendError, DesktopContext, DisplayTopology};

/// Where the files of a release are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContentSource {
    /// The archive of the default theme, which is part of the program. It is
    /// there when the store is damaged.
    Bundled(&'static [u8]),
    /// An installed release: its stored archive and the extracted tree.
    Installed {
        /// The validated archive copy.
        archive: PathBuf,
        /// The read-only package tree.
        root: PathBuf,
    },
}

/// The release behind a surface's page and what the user allowed it. Plain
/// data that the daemon fills in; nothing in it comes from a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurfaceContent {
    /// The exact release.
    pub release: PackageRelease,
    /// Its name for people.
    pub name: String,
    /// Where its files are.
    pub source: ContentSource,
    /// Every surface its manifest declares.
    pub surfaces: BTreeSet<String>,
    /// Every capability its manifest declares, required or optional.
    pub declared: BTreeSet<CapabilityId>,
    /// Those the user allowed for this release.
    pub granted: BTreeSet<CapabilityId>,
    /// Its design tokens, with the values that the user's profile replaces.
    pub tokens: TokenFile,
}

impl SurfaceContent {
    /// Whether it is Glint's own default theme.
    pub fn is_bundled(&self) -> bool {
        matches!(self.source, ContentSource::Bundled(_))
    }
}

/// The surface's place in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(missing_docs, reason = "plain geometry")]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// What the adapter knows about where a page is shown.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderContext {
    /// The system.
    pub platform: Platform,
    /// Physical pixels per logical pixel.
    pub scale: f64,
    /// Where the surface is.
    pub bounds: Bounds,
    /// The user asked the system for less motion.
    pub reduced_motion: bool,
    /// The user's language as a BCP 47 tag.
    pub locale: String,
    /// The color scheme in effect.
    pub scheme: ColorScheme,
}

/// Something that happened in a host. `page` is the allocation key of the
/// surface; a surface that shows one window per display adds `@` and the
/// display's key for each of them.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum SurfaceEvent {
    /// A window needs a document: it is new, its place changed so much that the
    /// context of the old document is wrong, or its page navigated. The answer
    /// is [`SurfaceBackend::load`](crate::SurfaceBackend::load).
    PageWanted {
        /// The window.
        page: String,
        /// Where it is shown.
        context: Box<RenderContext>,
    },
    /// The window is gone, and its document with it.
    PageClosed {
        /// The window.
        page: String,
    },
    /// The page posted a text.
    Message {
        /// The window.
        page: String,
        /// The text, unchecked.
        text: String,
    },
    /// The page's process died or hangs. The host has let go of it; the window
    /// stays and waits for another document.
    RendererGone {
        /// The window.
        page: String,
        /// What the engine says.
        reason: String,
    },
    /// Escape, a click beside the surface, or its time is up.
    Dismissed {
        /// The window.
        page: String,
    },
    /// Another application fills the screen, the session was locked, or that
    /// ended.
    Desktop(DesktopContext),
    /// A display was connected, removed, turned, or got another size or scale.
    Displays(DisplayTopology),
    /// Something the host does by itself failed.
    Failed {
        /// The window.
        page: String,
        /// Why.
        error: BackendError,
    },
}
