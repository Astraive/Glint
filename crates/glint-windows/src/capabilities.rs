//! The Windows capability map and the portable rules behind it.

use std::collections::BTreeMap;

use glint_platform::{Availability, Capability, UnavailableKind, registry};
use serde::Serialize;

/// A Windows adapter family. These names are not SDK capability IDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum WindowsCapabilityFamily {
    /// Per-monitor wallpaper through `IDesktopWallpaper`.
    Wallpaper,
    /// A reserved screen edge through `SHAppBarMessage`.
    Appbar,
    /// Transparent, composited windows above the desktop.
    Overlay,
    /// Volume and mute state of the default output device.
    Audio,
    /// Battery level and charging state.
    Battery,
    /// Whether the machine runs on AC power.
    PowerSource,
    /// Connectivity from the Network List Manager.
    Network,
    /// Installed applications from the shell's Apps folder.
    Apps,
    /// System-wide shortcuts through `RegisterHotKey`.
    Hotkey,
    /// The pages of theme surfaces, in the WebView2 Runtime.
    Surfaces,
    /// A window between the wallpaper and the desktop's icons.
    DesktopLayer,
}

impl WindowsCapabilityFamily {
    /// Every family, in map order.
    pub const ALL: [Self; 11] = [
        Self::Wallpaper,
        Self::Appbar,
        Self::Overlay,
        Self::Audio,
        Self::Battery,
        Self::PowerSource,
        Self::Network,
        Self::Apps,
        Self::Hotkey,
        Self::Surfaces,
        Self::DesktopLayer,
    ];

    const fn registry_ids(self) -> &'static [&'static str] {
        match self {
            Self::Wallpaper => &["native.wallpaper.set"],
            Self::Appbar => &["host.appbar"],
            Self::Overlay => &["host.transparent-overlay"],
            Self::Audio => &["system.audio.read", "system.audio.write"],
            Self::Battery => &["system.battery.read"],
            Self::PowerSource => &["system.power.source.read"],
            Self::Network => &["system.network.read"],
            // The registry has no ID for listing or launching applications
            // yet; WIN-011 has to add one.
            Self::Apps => &[],
            Self::Hotkey => &["host.global-hotkey"],
            // What a kind of surface needs beyond a window with a page is a
            // capability of its own.
            Self::Surfaces => &[
                "surface.panel",
                "surface.dock",
                "surface.launcher",
                "surface.control-center",
                "surface.notification",
                "surface.notification-center",
                "surface.desktop",
                "surface.calendar",
                "surface.power-menu",
                "surface.workspace-switcher",
                "surface.window-switcher",
                "surface.volume-osd",
                "surface.brightness-osd",
                "surface.media-overlay",
                "surface.custom",
            ],
            Self::DesktopLayer => &["host.desktop-layer"],
        }
    }

    /// Whether this build does something with what the host offers. Glint's own
    /// two shortcuts are not a way for a theme to register one.
    const fn has_provider(self) -> bool {
        matches!(
            self,
            Self::Wallpaper
                | Self::Appbar
                | Self::Overlay
                | Self::Audio
                | Self::Battery
                | Self::PowerSource
                | Self::Network
                | Self::Surfaces
        )
    }
}

/// What this Windows session offers, one availability per family.
///
/// Serialization is adapter-local, for diagnostics. It holds no device name,
/// network name or application name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct WindowsCapabilityMap(BTreeMap<WindowsCapabilityFamily, Availability>);

impl WindowsCapabilityMap {
    /// Builds a complete map by asking `availability` for each family.
    pub(crate) fn collect(
        availability: impl FnMut(WindowsCapabilityFamily) -> Availability,
    ) -> Self {
        let mut availability = availability;
        Self(
            WindowsCapabilityFamily::ALL
                .into_iter()
                .map(|family| (family, availability(family)))
                .collect(),
        )
    }

    #[cfg(any(not(windows), test))]
    pub(crate) fn unsupported_platform() -> Self {
        Self::collect(|_| {
            unavailable(
                UnavailableKind::UnsupportedPlatform,
                "This capability comes from Windows",
            )
        })
    }

    /// The availability of one family.
    pub fn availability(&self, family: WindowsCapabilityFamily) -> &Availability {
        // `collect` is the only constructor and covers `ALL`.
        &self.0[&family]
    }

    /// Every family with its availability, in map order.
    pub fn iter(&self) -> impl Iterator<Item = (WindowsCapabilityFamily, &Availability)> {
        self.0
            .iter()
            .map(|(family, availability)| (*family, availability))
    }

    /// The registered capability IDs of the families. One without a provider in
    /// this build is `not-advertised`, unless the host lacks it; then the
    /// host's reason stays.
    pub(crate) fn registered_capabilities(&self) -> Vec<Capability> {
        self.iter()
            .flat_map(|(family, on_host)| {
                family
                    .registry_ids()
                    .iter()
                    .filter_map(|id| registry::lookup(id))
                    .map(move |spec| {
                        let availability = match on_host {
                            on_host if family.has_provider() => on_host.clone(),
                            Availability::Unavailable { .. } => on_host.clone(),
                            _ => unavailable(
                                UnavailableKind::NotAdvertised,
                                "This build has no Windows provider for this capability",
                            ),
                        };
                        Capability::new(spec.capability_id(), availability, spec.effect)
                    })
            })
            .collect()
    }
}

pub(crate) fn unavailable(kind: UnavailableKind, detail: impl Into<String>) -> Availability {
    Availability::unavailable(kind, detail).expect("every reason in this crate has a text")
}

/// `SYSTEM_POWER_STATUS::BatteryFlag`: 128 is "no system battery", 255
/// "unknown". A battery is only ever read.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn battery(flag: u8) -> Availability {
    const NO_BATTERY: u8 = 128;
    const UNKNOWN: u8 = 255;
    match flag {
        UNKNOWN => unavailable(
            UnavailableKind::TemporaryUnavailable,
            "Windows does not know the battery state",
        ),
        flag if flag & NO_BATTERY != 0 => unavailable(
            UnavailableKind::HardwareUnavailable,
            "This machine has no battery",
        ),
        _ => Availability::ReadOnly,
    }
}

/// `SYSTEM_POWER_STATUS::ACLineStatus`: 0 battery, 1 AC, 255 unknown.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn power_source(ac_line: u8) -> Availability {
    match ac_line {
        0 | 1 => Availability::ReadOnly,
        _ => unavailable(
            UnavailableKind::TemporaryUnavailable,
            "Windows does not know the power source",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_platform::{CapabilityAdapter, CapabilityError, CapabilityService};

    fn kind(availability: &Availability) -> Option<UnavailableKind> {
        match availability {
            Availability::Unavailable { reason } => Some(reason.kind()),
            _ => None,
        }
    }

    #[test]
    fn battery_and_power_source_follow_the_documented_values() {
        assert_eq!(
            kind(&battery(128)),
            Some(UnavailableKind::HardwareUnavailable)
        );
        assert_eq!(
            kind(&battery(255)),
            Some(UnavailableKind::TemporaryUnavailable)
        );
        // 0: neither high, low, critical nor charging, so between 33 and 66 %.
        for present in [0, 1, 2, 4, 8, 9] {
            assert_eq!(battery(present), Availability::ReadOnly, "{present}");
        }
        assert_eq!(power_source(0), Availability::ReadOnly);
        assert_eq!(power_source(1), Availability::ReadOnly);
        assert_eq!(
            kind(&power_source(255)),
            Some(UnavailableKind::TemporaryUnavailable)
        );
    }

    struct Fixed(WindowsCapabilityMap);

    impl CapabilityAdapter for Fixed {
        fn name(&self) -> &str {
            "fixed"
        }
        fn discover(&self) -> Result<Vec<Capability>, CapabilityError> {
            Ok(self.0.registered_capabilities())
        }
    }

    #[test]
    fn only_a_provider_makes_a_capability_usable_and_host_reasons_are_kept() {
        let map = WindowsCapabilityMap::collect(|family| match family {
            WindowsCapabilityFamily::Battery => battery(128),
            WindowsCapabilityFamily::Wallpaper => Availability::ReadOnly,
            _ => Availability::Supported,
        });
        let mut service = CapabilityService::new(Fixed(map));
        service.refresh().unwrap();
        let reported: Vec<_> = service
            .snapshot()
            .iter()
            .map(|capability| {
                (
                    capability.id.as_str().to_owned(),
                    kind(&capability.availability),
                )
            })
            .collect();
        let missing = Some(UnavailableKind::NotAdvertised);
        let (surfaces, reported): (Vec<_>, Vec<_>) = reported
            .into_iter()
            .partition(|(id, _)| id.starts_with("surface."));
        // Every kind that the catalog knows, and custom ones.
        assert_eq!(surfaces.len(), glint_surfaces::CATALOG.len() + 1);
        assert!(surfaces.iter().all(|(_, missing)| missing.is_none()));
        assert_eq!(
            reported,
            [
                ("host.appbar".to_owned(), None),
                ("host.desktop-layer".to_owned(), missing),
                ("host.global-hotkey".to_owned(), missing),
                ("host.transparent-overlay".to_owned(), None),
                ("native.wallpaper.set".to_owned(), None),
                ("system.audio.read".to_owned(), None),
                ("system.audio.write".to_owned(), None),
                (
                    "system.battery.read".to_owned(),
                    Some(UnavailableKind::HardwareUnavailable)
                ),
                ("system.network.read".to_owned(), None),
                ("system.power.source.read".to_owned(), None),
            ]
        );
    }

    #[test]
    fn another_platform_is_reported_for_every_family() {
        let map = WindowsCapabilityMap::unsupported_platform();
        assert_eq!(map.iter().count(), WindowsCapabilityFamily::ALL.len());
        for (family, availability) in map.iter() {
            assert_eq!(
                kind(availability),
                Some(UnavailableKind::UnsupportedPlatform),
                "{family:?}"
            );
            assert_eq!(map.availability(family), availability);
        }
    }
}
