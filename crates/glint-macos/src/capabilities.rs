use glint_platform::{Availability, Capability, UnavailableKind, registry};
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
            .collect()
    }
}
