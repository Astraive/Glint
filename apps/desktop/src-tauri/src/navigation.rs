//! The manager window's navigation policy.
//!
//! The manager is trusted UI with access to the core's commands, so it only
//! ever shows its own embedded assets. Every other navigation (a remote
//! site, `file://`, a theme's page, a data or blob URL) is cancelled before
//! it starts, and no page can open a second window or hand an address to the
//! system browser. Theme content is never loaded here (threat model B7.4);
//! what is refused is logged with a stable code (MGR-012).

use std::fmt;

/// Whether the window may navigate to a URL with this `scheme`, `host` and
/// `port`.
///
/// Tauri serves embedded assets from `tauri://localhost` on macOS and Linux
/// and from `http://tauri.localhost` on Windows. Any other scheme or port on
/// those names would reach a server on this computer instead.
pub fn is_app_origin(scheme: &str, host: Option<&str>, port: Option<u16>) -> bool {
    port.is_none()
        && matches!(
            (scheme, host),
            ("tauri", Some("localhost")) | ("http", Some("tauri.localhost"))
        )
}

/// What the preview's window does with an address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageMove {
    /// The preview's own page.
    Stay,
    /// Out of the preview: the manager's page gets the keyboard back.
    Leave,
    /// Anywhere else.
    Refused,
}

/// Where the window that shows the preview at `stage` may go (MGR-003). The
/// themes are in frames there, which their sandbox and the page's policy hold.
pub fn check_stage(stage: Option<&str>, url: &str) -> StageMove {
    let page = url.split_once('#').map_or(url, |(page, _)| page);
    match stage.and_then(|stage| page.strip_prefix(stage)) {
        Some("") => StageMove::Stay,
        Some("leave") => StageMove::Leave,
        _ => StageMove::Refused,
    }
}

/// What a page asked for and the window refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusedAction {
    /// Showing another page in the manager window.
    Navigation,
    /// A second window: `window.open`, a link with `target=_blank`.
    NewWindow,
}

impl RefusedAction {
    /// The stable code.
    pub const fn code(self) -> &'static str {
        match self {
            RefusedAction::Navigation => "GLINT_DESKTOP_NAVIGATION_REFUSED",
            RefusedAction::NewWindow => "GLINT_DESKTOP_NEW_WINDOW_REFUSED",
        }
    }
}

/// A refused navigation or window. Its text is the log line: it names the
/// origin only, since a path or query can carry private data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    /// What was asked for.
    pub action: RefusedAction,
    /// `scheme://host[:port]`, or the scheme alone for an address without a
    /// host.
    pub origin: String,
}

impl Refused {
    /// `action` for an address with these parts.
    pub fn new(action: RefusedAction, scheme: &str, host: Option<&str>, port: Option<u16>) -> Self {
        let port = port.map_or_else(String::new, |port| format!(":{port}"));
        Self {
            action,
            origin: match host {
                Some(host) => format!("{scheme}://{host}{port}"),
                None => format!("{scheme}:"),
            },
        }
    }
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match self.action {
            RefusedAction::Navigation => "a navigation to",
            RefusedAction::NewWindow => "a new window for",
        };
        write!(f, "{}: refused {what} {}", self.action.code(), self.origin)
    }
}

impl std::error::Error for Refused {}

/// The navigation policy: the app's own origin, or a typed refusal.
///
/// # Errors
///
/// [`RefusedAction::Navigation`] for every other address.
pub fn check_navigation(
    scheme: &str,
    host: Option<&str>,
    port: Option<u16>,
) -> Result<(), Refused> {
    if is_app_origin(scheme, host, port) {
        Ok(())
    } else {
        Err(Refused::new(RefusedAction::Navigation, scheme, host, port))
    }
}
