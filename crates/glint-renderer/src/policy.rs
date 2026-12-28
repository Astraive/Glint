//! The CSP and the navigation policy of theme renderers (RND-002).

use std::collections::VecDeque;
use std::fmt;

use crate::origin::{AssetOrigin, AssetResponse, SCHEME};

/// Sent as a response header with every asset, errors included.
///
/// Scripts, styles, images, fonts and media come from the package's own
/// origin. `data:` is allowed for images only, because it can neither run nor
/// leave the machine. Without `'unsafe-inline'` and `'unsafe-eval'`, inline
/// scripts and `eval` do not run.
///
/// `sandbox` leaves out downloads, printing and other dialogs. Forms and new
/// windows stay in it, because `form-action` and the adapter refuse those and
/// can say so, while a sandbox refuses in silence.
pub const CONTENT_SECURITY_POLICY: &str = "default-src 'none'; script-src 'self'; \
style-src 'self'; img-src 'self' data:; font-src 'self'; media-src 'self'; connect-src 'none'; \
frame-src 'none'; worker-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; \
frame-ancestors 'none'; sandbox allow-scripts allow-same-origin allow-forms allow-popups";

const VIOLATION_PREFIX: &str = "glint.renderer.csp-violation ";

/// The port of the host in the webviews that Glint uses, as every injected script
/// looks it up. A host that shows pages in another way puts its own port there.
pub const WEBVIEW_PORT: &str = "window.chrome?.webview ?? window.webkit?.messageHandlers?.glint";

/// Host script that reports what the CSP blocked. The adapter injects it at
/// document start, before any theme script, and passes the messages it posts
/// to [`RendererPolicy::observe_message`]. The engine enforces the CSP with or
/// without it. Theme code can post the same text, so a report is a diagnostic
/// and never a decision.
pub const VIOLATION_REPORTER: &str = "(() => {
  const host = window.chrome?.webview ?? window.webkit?.messageHandlers?.glint;
  if (!host) return;
  const post = host.postMessage.bind(host);
  document.addEventListener('securitypolicyviolation', (event) => {
    post('glint.renderer.csp-violation ' + event.effectiveDirective + ' ' + event.blockedURI);
  }, true);
})();";

/// The address that opens `url` as a new document, for a page that is at `document`
/// and goes there or loads itself again. An engine that is given the address it
/// shows with a fragment stays on the document, so that fragment goes.
pub fn new_document<'a>(document: &str, url: &'a str) -> &'a str {
    match url.split_once('#') {
        Some((bare, _)) if document.split('#').next() == Some(bare) => bare,
        _ => url,
    }
}

/// What the theme tried to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RequestKind {
    /// Navigate the surface itself.
    Navigation,
    /// Load a document into a frame.
    Frame,
    /// Open a window or tab.
    NewWindow,
    /// Save a file on the computer.
    Download,
    /// Load a script, style, image or any other resource.
    Resource,
    /// Something the CSP blocked inside the engine.
    CspViolation,
    /// Ask the core for something through the [bridge](crate::bridge).
    Bridge,
}

/// Why it was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RefusalReason {
    /// `file:`: the local file system.
    LocalFile,
    /// A network address (`http`, `https`, `ws`, `wss`, `ftp`).
    Remote,
    /// The asset origin of another package.
    OtherPackage,
    /// Any other scheme: `data:`, `blob:`, `javascript:`, `about:`, `mailto:`
    /// and whatever application the OS has registered.
    OtherScheme,
    /// The theme's own origin, but frames, new windows and downloads are never
    /// allowed.
    NotAllowedHere,
    /// Not a `GET` or `HEAD` request.
    Method,
    /// The package has no such file, or the path is not a valid name.
    NoSuchAsset,
    /// The stored file is missing or no longer matches the package.
    DamagedAsset,
    /// Refused by the engine for the CSP.
    Csp,
    /// The page's token, the theme's manifest or the user's consent does not
    /// cover the request.
    PermissionDenied,
    /// The core has no such request, or not with these parameters.
    UnknownRequest,
    /// The page sends more than it may.
    TooMany,
}

impl RefusalReason {
    /// Stable kebab-case name for diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LocalFile => "local-file",
            Self::Remote => "remote",
            Self::OtherPackage => "other-package",
            Self::OtherScheme => "other-scheme",
            Self::NotAllowedHere => "not-allowed-here",
            Self::Method => "method",
            Self::NoSuchAsset => "no-such-asset",
            Self::DamagedAsset => "damaged-asset",
            Self::Csp => "csp",
            Self::PermissionDenied => "permission-denied",
            Self::UnknownRequest => "unknown-request",
            Self::TooMany => "too-many",
        }
    }

    /// Classifies a URL that is not on the theme's own origin.
    pub(crate) fn of_url(url: &str) -> Self {
        let scheme = url.split(':').next().unwrap_or_default();
        let is = |name: &str| scheme.eq_ignore_ascii_case(name);
        if is("file") {
            Self::LocalFile
        } else if ["http", "https", "ws", "wss", "ftp"].into_iter().any(is) {
            Self::Remote
        } else if is(SCHEME) {
            Self::OtherPackage
        } else {
            Self::OtherScheme
        }
    }
}

impl fmt::Display for RefusalReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One refused attempt, repeated `count` times.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Refusal {
    /// What was tried.
    pub kind: RequestKind,
    /// Why it was refused.
    pub reason: RefusalReason,
    /// Scheme and host only. The rest of a URL can hold what a theme tried to
    /// send away, so it is never kept.
    pub target: String,
    /// How often this happened.
    pub count: u64,
}

/// The refusals of one renderer, newest last. A theme can cause any number of
/// them, so equal ones are counted together and only the latest distinct ones
/// are kept.
#[derive(Debug, Default)]
pub struct RefusalLog {
    entries: VecDeque<Refusal>,
    forgotten: u64,
}

impl RefusalLog {
    /// Most distinct refusals kept at once.
    pub const CAPACITY: usize = 64;

    /// The refusals kept, oldest first.
    pub fn entries(&self) -> impl Iterator<Item = &Refusal> {
        self.entries.iter()
    }

    /// How many refusals fell out of the log.
    pub fn forgotten(&self) -> u64 {
        self.forgotten
    }

    pub(crate) fn record(&mut self, kind: RequestKind, reason: RefusalReason, target: String) {
        self.record_times(kind, reason, target, 1);
    }

    pub(crate) fn record_times(
        &mut self,
        kind: RequestKind,
        reason: RefusalReason,
        target: String,
        times: u64,
    ) {
        let same = |old: &Refusal| old.kind == kind && old.reason == reason && old.target == target;
        let count = match self.entries.iter().position(same) {
            Some(index) => self
                .entries
                .remove(index)
                .map_or(times, |old| old.count.saturating_add(times)),
            None => times,
        };
        if self.entries.len() == Self::CAPACITY
            && let Some(oldest) = self.entries.pop_front()
        {
            self.forgotten = self.forgotten.saturating_add(oldest.count);
        }
        self.entries.push_back(Refusal {
            kind,
            reason,
            target,
            count,
        });
    }
}

/// The policy of one webview: one package's origin and the log of what its
/// theme was refused.
#[derive(Debug)]
pub struct RendererPolicy {
    origin: AssetOrigin,
    log: RefusalLog,
}

impl RendererPolicy {
    /// A policy that allows `origin` and nothing else.
    pub fn new(origin: AssetOrigin) -> Self {
        Self {
            origin,
            log: RefusalLog::default(),
        }
    }

    /// The package this renderer shows.
    pub fn origin(&self) -> &AssetOrigin {
        &self.origin
    }

    /// What was refused so far.
    pub fn log(&self) -> &RefusalLog {
        &self.log
    }

    /// Decides one request before the engine acts on it.
    ///
    /// Navigations and resources stay on the theme's own origin; frames, new
    /// windows and downloads are never allowed. There is no hand-off to the
    /// default browser.
    ///
    /// # Errors
    ///
    /// Returns the reason, which is also in the [log](Self::log). The adapter
    /// must cancel the request.
    pub fn check(&mut self, kind: RequestKind, url: &str) -> Result<(), RefusalReason> {
        let own = url.starts_with(self.origin.base_url());
        let reason = match kind {
            RequestKind::Navigation | RequestKind::Resource if own => return Ok(()),
            _ if own => RefusalReason::NotAllowedHere,
            _ => RefusalReason::of_url(url),
        };
        self.log.record(kind, reason, redact(url));
        Err(reason)
    }

    /// Answers a request for an asset, or refuses any other request that the
    /// engine lets the adapter answer.
    pub fn respond(&mut self, method: &str, url: &str) -> AssetResponse {
        let response = self.origin.respond(method, url);
        if let Some(reason) = response.refusal {
            self.log.record(RequestKind::Resource, reason, redact(url));
        }
        response
    }

    /// Logs a report of the [`VIOLATION_REPORTER`]. Returns whether `message`
    /// was one.
    pub fn observe_message(&mut self, message: &str) -> bool {
        let Some(report) = message.strip_prefix(VIOLATION_PREFIX) else {
            return false;
        };
        let (directive, blocked) = report.split_once(' ').unwrap_or((report, ""));
        // Engines report `inline` and `eval` in place of a URL.
        let directive: String = directive
            .chars()
            .filter(|c| c.is_ascii_lowercase() || *c == '-')
            .take(32)
            .collect();
        let target = format!("{directive} {}", redact(blocked));
        self.log
            .record(RequestKind::CspViolation, RefusalReason::Csp, target);
        true
    }
}

/// Scheme and host of a URL, without user info; the scheme alone when there is
/// no host. Bounded, because theme code chooses the text.
fn redact(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once(':') else {
        return printable(url, 32);
    };
    let scheme = printable(scheme, 32);
    let Some(rest) = rest.strip_prefix("//") else {
        return format!("{scheme}:");
    };
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    format!("{scheme}://{}", printable(host, 100))
}

pub(crate) fn printable(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|c| c.is_ascii_graphic())
        .take(limit)
        .collect()
}
