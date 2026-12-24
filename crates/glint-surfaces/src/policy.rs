//! What a theme's surface may do on the desktop (SRF-005, SEC-003).
//!
//! The shell applies these rules to every surface before the host allocates it,
//! so no theme and no host adapter can skip them. A package only ever asks;
//! what it asks for beyond an ordinary window needs the user's own consent.

use std::collections::BTreeSet;
use std::fmt;

use crate::{
    BackendErrorKind, DisplayTopology, FocusPolicy, PlacementKind, SurfaceDefinition, SurfaceKind,
};

/// The most surfaces one presentation may open. There are fourteen standard
/// kinds; the rest leaves room for custom ones.
pub const MAX_SURFACES: usize = 32;

/// The largest part of a display's width *and* height that a surface above the
/// desktop may cover. Some of what lies behind it always stays visible, so no
/// theme can imitate a full-screen system prompt or a lock screen.
pub const MAX_COVERED: f64 = 0.8;

/// The capability whose consent lets a release put surfaces above every window.
pub const ABOVE_WINDOWS_CAPABILITY: &str = "host.transparent-overlay";

/// What the user allowed one surface of one exact release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SurfaceGrants {
    /// It may stay above other windows ([`SurfaceLayer::AboveWindows`]).
    pub above_windows: bool,
    /// It may take the keyboard while it is shown (`exclusive` focus).
    pub keyboard: bool,
}

impl SurfaceGrants {
    /// Everything, for the default theme that is part of Glint.
    pub const ALL: Self = Self {
        above_windows: true,
        keyboard: true,
    };

    /// What `consented`, the capabilities the user granted to the release that
    /// provides the surface, allows a surface of this kind. Consent to the
    /// surface's own `surface.*` capability covers the keyboard.
    pub fn from_consent(kind: &SurfaceKind, consented: &BTreeSet<String>) -> Self {
        Self {
            above_windows: consented.contains(ABOVE_WINDOWS_CAPABILITY),
            keyboard: consented.contains(kind.capability()),
        }
    }
}

/// Why a surface is not opened.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PolicyRefusal {
    /// It asks to stay above other windows or to take the keyboard, and the user
    /// has not granted this capability to its release.
    NeedsConsent(String),
    /// The host cannot mark such a surface as Glint's, so people could take it
    /// for a prompt of the system.
    Unmarked,
    /// The same surface is open or asked for already.
    Duplicate,
    /// More than [`MAX_SURFACES`].
    TooMany,
    /// The theme's manifest does not declare it.
    Undeclared,
}

impl PolicyRefusal {
    /// The backend error class it is reported as.
    pub const fn kind(&self) -> BackendErrorKind {
        match self {
            Self::Unmarked => BackendErrorKind::Unsupported,
            _ => BackendErrorKind::PermissionDenied,
        }
    }
}

impl fmt::Display for PolicyRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NeedsConsent(capability) => {
                write!(f, "it needs the user's permission for {capability}")
            }
            Self::Unmarked => f.write_str(
                "this host cannot mark it as a Glint surface, so it could pass for a system prompt",
            ),
            Self::Duplicate => f.write_str("a theme opens each of its surfaces once"),
            Self::TooMany => write!(f, "a theme opens at most {MAX_SURFACES} surfaces"),
            Self::Undeclared => f.write_str("the theme does not declare this surface"),
        }
    }
}

/// Where a host keeps a surface among the windows of the desktop. The shell
/// decides it and the host never puts a surface higher (SEC-003).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceLayer {
    /// Below ordinary windows (`desktop` placement).
    BelowWindows,
    /// Like an ordinary window: other windows can cover it, and it is never
    /// topmost.
    WithWindows,
    /// Above ordinary windows. Only with the user's consent and Glint's mark.
    AboveWindows,
}

/// Whether `definition` may be opened with these grants, and on which layer. `marked` says whether
/// the host marks its surfaces
/// ([`SurfaceBackend::marks_surfaces`](crate::SurfaceBackend::marks_surfaces)).
///
/// # Errors
///
/// The [`PolicyRefusal`]. The surface is then not opened in a weaker form.
pub fn check_surface(
    definition: &SurfaceDefinition,
    grants: SurfaceGrants,
    marked: bool,
) -> Result<SurfaceLayer, PolicyRefusal> {
    let kind = definition.placement.kind;
    let above = matches!(kind, PlacementKind::Overlay | PlacementKind::Popup);
    let keyboard = definition.behavior.focus == FocusPolicy::Exclusive;
    if above && !grants.above_windows {
        return Err(PolicyRefusal::NeedsConsent(
            ABOVE_WINDOWS_CAPABILITY.to_owned(),
        ));
    }
    if keyboard && !grants.keyboard {
        return Err(PolicyRefusal::NeedsConsent(
            definition.kind.capability().to_owned(),
        ));
    }
    if (above || keyboard) && !marked {
        return Err(PolicyRefusal::Unmarked);
    }
    Ok(match kind {
        PlacementKind::Desktop => SurfaceLayer::BelowWindows,
        _ if grants.above_windows && marked => SurfaceLayer::AboveWindows,
        _ => SurfaceLayer::WithWindows,
    })
}

/// What the user wants while another application fills the screen. The names are
/// the adapter's: an executable or application ID, and a workspace name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FullscreenPolicy {
    /// Hide Glint's surfaces then.
    pub hide: bool,
    /// Applications over which they stay.
    pub keep_over_apps: BTreeSet<String>,
    /// Workspaces on which they stay.
    pub keep_on_workspaces: BTreeSet<String>,
}

impl Default for FullscreenPolicy {
    fn default() -> Self {
        Self {
            hide: true,
            keep_over_apps: BTreeSet::new(),
            keep_on_workspaces: BTreeSet::new(),
        }
    }
}

/// What the host observes about the desktop.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DesktopContext {
    /// The session is locked or shows the sign-in screen.
    pub locked: bool,
    /// The application that fills the screen, if one does.
    pub fullscreen: Option<FullscreenApp>,
    /// The connected monitors, by their stable keys. While it names none, the
    /// host does not say, and decides itself where a surface is.
    pub displays: DisplayTopology,
    /// The number of the workspace in use; `None` where there are none.
    pub workspace: Option<u32>,
}

/// An application that fills the screen.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FullscreenApp {
    /// Its executable or application ID, if the host knows it.
    pub app: Option<String>,
    /// The workspace it is on, if the host has workspaces.
    pub workspace: Option<String>,
}

impl FullscreenPolicy {
    /// Whether Glint hides its surfaces now. On a locked session always: Glint
    /// has no part in signing in or unlocking.
    pub fn hides(&self, desktop: &DesktopContext) -> bool {
        if desktop.locked {
            return true;
        }
        let Some(fullscreen) = &desktop.fullscreen else {
            return false;
        };
        let kept = |name: &Option<String>, names: &BTreeSet<String>| {
            name.as_ref().is_some_and(|name| names.contains(name))
        };
        self.hide
            && !kept(&fullscreen.app, &self.keep_over_apps)
            && !kept(&fullscreen.workspace, &self.keep_on_workspaces)
    }
}
