//! Interpret Wayland registry evidence without promising runtime support.

use glint_platform::CapabilityError;

use crate::SessionKind;

/// A global's interface and advertised version from a Wayland registry snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaylandGlobal<'a> {
    /// The exact registry interface name.
    pub interface: &'a str,
    /// The advertised version, before any client-side negotiation.
    pub version: u32,
}

/// Observation of the target session's Wayland registry, supplied by the caller.
#[derive(Debug, Clone, Copy)]
pub enum WaylandRegistry<'a> {
    /// No registry observation was attempted.
    NotObserved,
    /// A complete observation, possibly empty.
    Globals(&'a [WaylandGlobal<'a>]),
    /// An attempted observation failed with this existing typed host error.
    Failed(&'a CapabilityError),
}

/// What the supplied evidence says about the Wayland layer-shell protocol.
///
/// This is not a usability claim: an advertisement does not establish that
/// Glint can bind the protocol or host a surface.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LayerShellAdvertisement {
    /// The session was identified as X11 or another non-Wayland session.
    NotWayland,
    /// The session or its registry has not been observed.
    Unknown,
    /// No valid layer-shell global was present in the complete observation.
    Missing,
    /// A positive version of the exact layer-shell global was present.
    Advertised {
        /// The highest advertised version in this observation.
        version: u32,
    },
    /// The observation failed, preserving its exact typed error.
    ProbeFailed(CapabilityError),
}

pub(crate) fn layer_shell(
    session: SessionKind,
    registry: WaylandRegistry<'_>,
) -> LayerShellAdvertisement {
    if matches!(session, SessionKind::X11 | SessionKind::Unsupported) {
        return LayerShellAdvertisement::NotWayland;
    }
    match registry {
        WaylandRegistry::NotObserved => LayerShellAdvertisement::Unknown,
        WaylandRegistry::Failed(error) => LayerShellAdvertisement::ProbeFailed(error.clone()),
        WaylandRegistry::Globals(globals) => globals
            .iter()
            .filter(|global| global.interface == "zwlr_layer_shell_v1" && global.version > 0)
            .map(|global| global.version)
            .max()
            .map_or(LayerShellAdvertisement::Missing, |version| {
                LayerShellAdvertisement::Advertised { version }
            }),
    }
}
