//! The safe preview host (RND-007): a theme on a simulated desktop.
//!
//! [`Preview`] serves two kinds of pages on `127.0.0.1`, under a random address
//! that ends with it:
//!
//! - The *stage*, Glint's own page. It draws the monitors and holds one frame
//!   per surface.
//! - The theme's pages, each release on an origin of its own
//!   (`http://p<digest>.localhost`), from the immutable files of the package and
//!   with the policy of [`glint_renderer`]. The frames are sandboxed.
//!
//! A theme page talks to the same [`Bridge`](glint_renderer::bridge::Bridge) as
//! it would in a native host. Behind it are made-up readings (`glint-system`), a
//! made-up platform ([`PlatformProfile`]) and a database in a temporary folder.
//! There is no provider and no backend of the real system in this crate, so
//! nothing a theme asks for can change anything; by default it is refused too
//! ([`Actions`]).
//!
//! No window is opened here. A person opens the address in a browser (`glint
//! theme preview`, `glint theme dev`), or the manager shows it in a webview that
//! has no commands.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod desktop;
mod engine;
mod error;
mod profile;
mod server;
mod theme;

pub use engine::{Actions, CapabilityFixture, Preview};
pub use error::PreviewError;
pub use profile::{Monitor, PROFILES, PlatformProfile};
pub use theme::Theme;

use glint_sources::StagedPackage;
use glint_storage::GlintPaths;

/// Said wherever a preview is shown.
pub const DISCLAIMER: &str = "This is a simulation. Windows, data and capabilities are made up, \
and every permission the theme asks for counts as given. It does not certify that the theme works \
on a real system.";

/// Arguments for a WebView2 that shows a preview: it reaches this computer only.
pub fn webview2_arguments() -> String {
    glint_renderer::webview2_arguments(&["127.0.0.1", "*.localhost"])
}

/// Previews of installed themes, without the core and without changing the store.
#[derive(Debug, Clone)]
pub struct ThemeRuntime {
    paths: GlintPaths,
}

impl ThemeRuntime {
    /// Over the store in `paths`.
    pub fn new(paths: GlintPaths) -> Self {
        Self { paths }
    }

    /// Show an installed release, by its digest and origin as the core lists
    /// them, as it looks with `fixture`; with a second one, or the `staged`
    /// package of an update that is not installed, both side by side. Every file
    /// is checked against the digest first.
    ///
    /// # Errors
    ///
    /// [`PreviewError`] when a release cannot be read or the address cannot be
    /// opened.
    pub fn preview(
        &self,
        releases: &[(&str, &str)],
        staged: Option<StagedPackage>,
        fixture: CapabilityFixture,
    ) -> Result<Preview, PreviewError> {
        let mut themes = releases
            .iter()
            .map(|(digest, origin)| {
                let origin = origin
                    .parse()
                    .map_err(|error| PreviewError::Content(format!("{error}")))?;
                Theme::installed(&self.paths, digest, origin)
            })
            .collect::<Result<Vec<_>, _>>()?;
        themes.extend(staged.map(Theme::staged).transpose()?);
        Preview::start(themes, fixture)
    }
}
