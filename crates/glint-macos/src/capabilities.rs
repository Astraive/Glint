use std::collections::BTreeMap;

use glint_platform::{Availability, Capability, UnavailableKind, registry};
use glint_surfaces::StandardSurface;
use serde::Serialize;

pub(crate) const STATUS_ITEM_CAPABILITY: &str = "native.status-item.create";

/// A macOS adapter family. These categories are not SDK capability IDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MacosCapabilityFamily {
    /// Lifecycle of windows owned by Glint, not other applications' windows.
    OwnedWindows,
    /// Glint-owned items in the OS-managed status bar.
    StatusItems,
    /// Per-display wallpaper settings.
    Wallpaper,
    /// Display enumeration and geometry, not brightness.
    Displays,
    /// Default audio output volume and mute state.
    Audio,
    /// Battery level and charging state.
    Battery,
    /// Whether the Mac runs on mains power.
    PowerSource,
    /// Sleep and shut down, through System Events.
    PowerActions,
    /// Application providers, not launcher UI presentation.
    Apps,
    /// Other applications' windows, through System Events.
    AppWindows,
    /// Control Center switches that macOS keeps to itself.
    SystemToggles,
}

impl MacosCapabilityFamily {
    /// Every family, in map order.
    pub const ALL: [Self; 11] = [
        Self::OwnedWindows,
        Self::StatusItems,
        Self::Wallpaper,
        Self::Displays,
        Self::Audio,
        Self::Battery,
        Self::PowerSource,
        Self::PowerActions,
        Self::Apps,
        Self::AppWindows,
        Self::SystemToggles,
    ];

    const fn registry_ids(self) -> &'static [&'static str] {
        match self {
            // Do not substitute desktop window controls, overlay surfaces,
            // brightness controls or launcher presentation for these families.
            Self::OwnedWindows | Self::Displays | Self::Apps => &[],
            Self::StatusItems => &[STATUS_ITEM_CAPABILITY],
            Self::Wallpaper => &["native.wallpaper.set"],
            Self::Audio => &["system.audio.read", "system.audio.write"],
            Self::Battery => &["system.battery.read"],
            Self::PowerSource => &["system.power.source.read"],
            Self::PowerActions => &["system.power.sleep", "system.power.shutdown"],
            Self::AppWindows => &["desktop.windows.list", "desktop.windows.focus"],
            Self::SystemToggles => &[
                "system.network.toggle",
                "system.bluetooth.toggle",
                "system.brightness.write",
            ],
        }
    }
}

/// Complete macOS family inventory, with one availability per family.
///
/// Serialization is adapter-local and contains no device or permission data.
#[derive(Debug, Serialize)]
#[serde(transparent)]
pub struct MacosCapabilityMap(BTreeMap<MacosCapabilityFamily, Availability>);

impl MacosCapabilityMap {
    /// Builds a complete map by asking `provider` for each family. Families
    /// without one get their fixed reason.
    pub(crate) fn collect(
        provider: impl Fn(MacosCapabilityFamily) -> Option<Availability>,
    ) -> Self {
        let family = |family| provider(family).unwrap_or_else(|| missing(family));
        Self(
            MacosCapabilityFamily::ALL
                .into_iter()
                .map(|name| (name, family(name)))
                .collect(),
        )
    }

    /// The same with a surface host at work in this process. It ran on hosted
    /// virtual Macs only, so what it offers is experimental (ADR 0002).
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn with_host(mut self) -> Self {
        self.0.insert(
            MacosCapabilityFamily::OwnedWindows,
            Availability::Experimental,
        );
        self
    }

    /// The availability of the given adapter-local family.
    pub fn availability(&self, family: MacosCapabilityFamily) -> &Availability {
        // `collect` is the only constructor and covers `ALL`.
        &self.0[&family]
    }

    pub(crate) fn registered_capabilities(&self) -> Vec<Capability> {
        self.0
            .iter()
            .flat_map(|(family, availability)| {
                family
                    .registry_ids()
                    .iter()
                    .filter_map(|id| registry::lookup(id))
                    .map(move |spec| {
                        Capability::new(spec.capability_id(), availability.clone(), spec.effect)
                    })
            })
            .chain(self.surfaces())
            .collect()
    }

    /// What the surface host shows. Nothing without one: Glint's own windows are
    /// no reason to announce a surface as missing.
    fn surfaces(&self) -> Vec<Capability> {
        let shown = self.availability(MacosCapabilityFamily::OwnedWindows);
        if *shown != Availability::Experimental {
            return Vec::new();
        }
        StandardSurface::ALL
            .iter()
            .map(|kind| kind.entry().capability)
            .chain([
                "surface.custom",
                "host.desktop-layer",
                "host.transparent-overlay",
            ])
            .filter_map(registry::lookup)
            .map(|spec| Capability::new(spec.capability_id(), shown.clone(), spec.effect))
            .collect()
    }
}

fn missing(family: MacosCapabilityFamily) -> Availability {
    let (kind, why) = match family {
        MacosCapabilityFamily::SystemToggles => (
            UnavailableKind::UnsupportedPlatform,
            "macOS offers no public way to switch this; use Control Center",
        ),
        MacosCapabilityFamily::StatusItems => (
            UnavailableKind::NotAdvertised,
            "No macOS executable host is wired to create Glint status items",
        ),
        _ => (
            UnavailableKind::NotAdvertised,
            "This build has no macOS provider for this capability",
        ),
    };
    Availability::unavailable(kind, why).expect("every reason in this file has a text")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_host_offers_every_surface_as_experimental() {
        let without = MacosCapabilityMap::collect(|_| None);
        let offered = MacosCapabilityMap::collect(|_| None).with_host();
        let surfaces = offered.surfaces();

        assert!(without.surfaces().is_empty());
        assert_eq!(surfaces.len(), StandardSurface::ALL.len() + 3);
        for surface in &surfaces {
            assert_eq!(surface.availability, Availability::Experimental);
        }
        assert_eq!(
            offered.registered_capabilities().len(),
            without.registered_capabilities().len() + surfaces.len()
        );
    }
}
