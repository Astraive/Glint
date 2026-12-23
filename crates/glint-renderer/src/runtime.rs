//! The oldest engine that may run other people's themes (RND-010).
//!
//! The reasons for each number are in `docs/security/webview-runtimes.md`.

use std::fmt;

/// An engine of the system that renders themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Engine {
    /// Microsoft Edge WebView2, Evergreen.
    WebView2,
    /// WebKitGTK 6.0.
    WebKitGtk,
}

impl Engine {
    /// Its name for people.
    pub const fn name(self) -> &'static str {
        match self {
            Self::WebView2 => "Microsoft Edge WebView2 Runtime",
            Self::WebKitGtk => "WebKitGTK",
        }
    }

    /// The oldest version that may run a theme from somebody else.
    pub const fn floor(self) -> [u32; 3] {
        match self {
            Self::WebView2 => [157, 0, 0],
            Self::WebKitGtk => [2, 54, 3],
        }
    }

    /// How the user gets a newer one. Glint ships no engine.
    pub const fn how_to_update(self) -> &'static str {
        match self {
            Self::WebView2 => {
                "Windows updates it by itself; Windows Update or the Evergreen installer at \
                 https://developer.microsoft.com/microsoft-edge/webview2/ does it now"
            }
            Self::WebKitGtk => "update it with your distribution's package manager",
        }
    }

    /// Whether `version`, as the engine reports it, may run other people's
    /// themes.
    ///
    /// # Errors
    ///
    /// [`OutdatedRuntime`] below the floor, and for a version that is no version.
    pub fn check(self, version: &str) -> Result<(), OutdatedRuntime> {
        let mut parts = version
            .split([' ', '-'])
            .next()
            .unwrap_or_default()
            .split('.')
            .map(|part| part.parse::<u32>().ok());
        let mut number = || parts.next().flatten();
        let floor = self.floor();
        let new_enough = number()
            .is_some_and(|major| [major, number().unwrap_or(0), number().unwrap_or(0)] >= floor);
        if new_enough {
            Ok(())
        } else {
            Err(OutdatedRuntime {
                engine: self,
                found: version.chars().take(64).collect(),
            })
        }
    }
}

/// The installed engine is older than Glint accepts for other people's code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutdatedRuntime {
    /// The engine.
    pub engine: Engine,
    /// Its version.
    pub found: String,
}

impl fmt::Display for OutdatedRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.engine.floor();
        write!(
            f,
            "{} {} is older than {major}.{minor}.{patch}, so only the default theme is shown; {}",
            self.engine.name(),
            self.found,
            self.engine.how_to_update()
        )
    }
}

impl std::error::Error for OutdatedRuntime {}
