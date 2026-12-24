use glint_platform::{Availability, Capability, UnavailableKind, registry};
use glint_surfaces::StandardSurface;
use serde::Serialize;

pub(crate) const STATUS_ITEM_CAPABILITY: &str = "native.status-item.create";

/// A macOS adapter family. These categories are not SDK capability IDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    /// Battery, power source and system power actions.
    Power,
    /// Application providers, not launcher UI presentation.
    Apps,
}

impl MacosCapabilityFamily {
    const ALL: [Self; 7] = [
        Self::OwnedWindows,
        Self::StatusItems,
        Self::Wallpaper,
        Self::Displays,
        Self::Audio,
        Self::Power,
        Self::Apps,
    ];

    const fn registry_ids(self) -> &'static [&'static str] {
        match self {
            // Do not substitute desktop window controls, overlay surfaces,
            // brightness controls or launcher presentation for these families.
            Self::OwnedWindows | Self::Displays | Self::Apps => &[],
            Self::StatusItems => &[STATUS_ITEM_CAPABILITY],
            Self::Wallpaper => &["native.wallpaper.set"],
            Self::Audio => &["system.audio.read", "system.audio.write"],
            Self::Power => &[
                "system.battery.read",
                "system.power.source.read",
                "system.power.sleep",
                "system.power.shutdown",
            ],
        }
    }
}

/// Complete macOS family inventory, with one availability per family.
///
/// Serialization is adapter-local and contains no device or permission data.
#[derive(Debug, Serialize)]
#[serde(rename_all = "kebab-case")]
pub struct MacosCapabilityMap {
    owned_windows: Availability,
    status_items: Availability,
    wallpaper: Availability,
    displays: Availability,
    audio: Availability,
    power: Availability,
    apps: Availability,
}

impl MacosCapabilityMap {
    pub(crate) fn without_providers() -> Self {
        let unavailable = Availability::unavailable(
            UnavailableKind::NotAdvertised,
            "This build has no macOS provider for this capability",
        )
        .expect("the fixed missing-provider reason is not blank");
        Self {
            owned_windows: unavailable.clone(),
            status_items: Availability::unavailable(
                UnavailableKind::NotAdvertised,
                "No macOS executable host is wired to create Glint status items",
            )
            .expect("the fixed missing-host reason is not blank"),
            wallpaper: unavailable.clone(),
            displays: unavailable.clone(),
            audio: unavailable.clone(),
            power: unavailable.clone(),
            apps: unavailable,
        }
    }

    /// The same with a surface host at work in this process. It ran on hosted
    /// virtual Macs only, so what it offers is experimental (ADR 0002).
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn with_host(mut self) -> Self {
        self.owned_windows = Availability::Experimental;
        self
    }

    /// The availability of the given adapter-local family.
    pub fn availability(&self, family: MacosCapabilityFamily) -> &Availability {
        match family {
            MacosCapabilityFamily::OwnedWindows => &self.owned_windows,
            MacosCapabilityFamily::StatusItems => &self.status_items,
            MacosCapabilityFamily::Wallpaper => &self.wallpaper,
            MacosCapabilityFamily::Displays => &self.displays,
            MacosCapabilityFamily::Audio => &self.audio,
            MacosCapabilityFamily::Power => &self.power,
            MacosCapabilityFamily::Apps => &self.apps,
        }
    }

    pub(crate) fn registered_capabilities(&self) -> Vec<Capability> {
        MacosCapabilityFamily::ALL
            .into_iter()
            .flat_map(|family| {
                family
                    .registry_ids()
                    .iter()
                    .filter_map(|id| registry::lookup(id))
                    .map(move |spec| {
                        Capability::new(
                            spec.capability_id(),
                            self.availability(family).clone(),
                            spec.effect,
                        )
                    })
            })
            .chain(self.surfaces())
            .collect()
    }

    /// What the surface host shows. Nothing without one: Glint's own windows are
    /// no reason to announce a surface as missing.
    fn surfaces(&self) -> Vec<Capability> {
        if self.owned_windows != Availability::Experimental {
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
            .map(|spec| {
                Capability::new(
                    spec.capability_id(),
                    self.owned_windows.clone(),
                    spec.effect,
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_host_offers_every_surface_as_experimental() {
        let without = MacosCapabilityMap::without_providers();
        let offered = MacosCapabilityMap::without_providers().with_host();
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
