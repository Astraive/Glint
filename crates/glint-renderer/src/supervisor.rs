//! What to do when the process that renders a page dies (RND-004).

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// A page that ran this long since its last crash counts as healthy again.
pub const CRASH_WINDOW: Duration = Duration::from_secs(60);
/// The wait before the first restart. It doubles with every crash, up to 32
/// seconds.
pub const FIRST_BACKOFF: Duration = Duration::from_millis(250);
const DOUBLINGS: u32 = 7;

/// What the host does about a crash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RecoveryAction {
    /// Load the page again after this time.
    Restart {
        /// The wait.
        after: Duration,
    },
    /// Stop restarting this theme's page and turn safe mode on, which shows the
    /// default theme.
    SafeMode,
    /// The default theme itself keeps crashing. Leave the surface closed; there
    /// is nothing left to fall back to.
    GiveUp,
}

#[derive(Debug)]
struct Crashes {
    count: u32,
    last: Instant,
}

/// Counts the crashes of each surface and ends a crash loop.
#[derive(Debug)]
pub struct RendererSupervisor {
    limit: u32,
    crashes: BTreeMap<String, Crashes>,
}

impl RendererSupervisor {
    /// Nothing has crashed yet. Crash number `limit` ends the restarts
    /// (`shell.safe_mode_after_crashes`).
    pub fn new(limit: u32) -> Self {
        Self {
            limit,
            crashes: BTreeMap::new(),
        }
    }

    /// The renderer of `surface` died or was given up as hung. `is_default` says
    /// whether it showed the bundled default theme.
    pub fn on_crash(&mut self, surface: &str, is_default: bool, now: Instant) -> RecoveryAction {
        let crashes = self.crashes.entry(surface.to_owned()).or_insert(Crashes {
            count: 0,
            last: now,
        });
        if now.saturating_duration_since(crashes.last) >= CRASH_WINDOW {
            crashes.count = 0;
        }
        crashes.count += 1;
        crashes.last = now;
        if crashes.count < self.limit {
            return RecoveryAction::Restart {
                after: FIRST_BACKOFF * 2_u32.pow((crashes.count - 1).min(DOUBLINGS)),
            };
        }
        if is_default {
            RecoveryAction::GiveUp
        } else {
            RecoveryAction::SafeMode
        }
    }

    /// The surface shows another release now, so its crashes do not count.
    pub fn forget(&mut self, surface: &str) {
        self.crashes.remove(surface);
    }
}
