//! What happens after a renderer died (RND-004).
//!
//! A webview's process can end or hang at any time, whatever the theme does. The
//! host that noticed it asks the [`RendererSupervisor`] and does what it says:
//! load the surface again after a pause that grows, and after too many crashes
//! stop doing that and leave the theme.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// The pause before the first restart. It doubles with every further crash.
pub const FIRST_PAUSE: Duration = Duration::from_millis(500);
/// The longest pause before a restart.
pub const LONGEST_PAUSE: Duration = Duration::from_secs(30);
/// A surface that ran this long since its last crash starts from zero again.
pub const STABLE_AFTER: Duration = Duration::from_secs(600);

/// What the host does about a crash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RecoveryAction {
    /// Load the surface again, but not before this time has passed.
    Restart {
        /// The pause.
        after: Duration,
    },
    /// Do not load it again: enter safe mode, where the default theme has every
    /// surface.
    SafeMode,
    /// The default theme itself crashes in safe mode. Leave this surface closed;
    /// the desktop works without it.
    StayClosed,
}

/// The crashes of one core's surfaces.
#[derive(Debug, Clone)]
pub struct RendererSupervisor {
    limit: u32,
    safe_mode: bool,
    crashes: BTreeMap<String, (u32, Instant)>,
}

impl RendererSupervisor {
    /// A supervisor that enters safe mode at a surface's crash number `limit`
    /// (`shell.safe_mode_after_crashes`). 0 counts as 1.
    pub fn new(limit: u32) -> Self {
        Self {
            limit: limit.max(1),
            safe_mode: false,
            crashes: BTreeMap::new(),
        }
    }

    /// Another theme or profile is shown, or safe mode is. Every surface starts
    /// from zero.
    pub fn presented(&mut self, safe_mode: bool) {
        self.safe_mode = safe_mode;
        self.crashes.clear();
    }

    /// The window of `surface` is gone, so its crashes do not count any more.
    pub fn forget(&mut self, surface: &str) {
        self.crashes.remove(surface);
    }

    /// How often a surface crashed since it last ran for [`STABLE_AFTER`].
    pub fn crashes(&self, surface: &str) -> u32 {
        self.crashes.get(surface).map_or(0, |(count, _)| *count)
    }

    /// The renderer of `surface` ended or stopped answering at `now`.
    pub fn on_crash(&mut self, surface: &str, now: Instant) -> RecoveryAction {
        let (count, last) = self.crashes.entry(surface.to_owned()).or_insert((0, now));
        if now.saturating_duration_since(*last) >= STABLE_AFTER {
            *count = 0;
        }
        *count = count.saturating_add(1);
        *last = now;
        if *count >= self.limit {
            return if self.safe_mode {
                RecoveryAction::StayClosed
            } else {
                RecoveryAction::SafeMode
            };
        }
        let doubled = 2_u32.saturating_pow(*count - 1);
        RecoveryAction::Restart {
            after: FIRST_PAUSE.saturating_mul(doubled).min(LONGEST_PAUSE),
        }
    }
}
