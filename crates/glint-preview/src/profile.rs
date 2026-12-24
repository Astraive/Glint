//! What a simulated system offers (CRT-005, CRT-006).

use glint_platform::mock::MockAdapter;
use glint_platform::registry::REGISTRY;
use glint_platform::{
    Availability, Capability, CapabilityService, CapabilitySnapshot, UnavailableKind,
};
use glint_schema::Platform;

use crate::PreviewError;

/// Why something is missing on a platform.
type Missing = (&'static [&'static str], Lack);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lack {
    /// The system has no way to do it.
    Unsupported(&'static str),
    /// The user has to allow it in the system's settings first.
    Permission,
}

/// A platform as a preview pretends it to be: what Glint plans to offer there,
/// from the notes in the capability registry. It is no statement about what a
/// Glint adapter can do today.
#[derive(Debug, PartialEq, Eq)]
pub struct PlatformProfile {
    /// The name on the command line, for example `linux:hyprland`.
    pub id: &'static str,
    /// The name for people.
    pub name: &'static str,
    /// What a theme sees as its platform.
    pub platform: Platform,
    missing: &'static [Missing],
}

const WORKSPACES: &[&str] = &[
    "surface.workspace-switcher",
    "desktop.workspaces.read",
    "desktop.workspaces.switch",
];

/// Every platform profile. The first is the usual one.
pub const PROFILES: &[PlatformProfile] = &[
    PlatformProfile {
        id: "windows",
        name: "Windows",
        platform: Platform::Windows,
        missing: &[
            (
                WORKSPACES,
                Lack::Unsupported("Windows has no public way to list or switch virtual desktops"),
            ),
            (
                &["host.layer-shell"],
                Lack::Unsupported("layer-shell is a Wayland protocol"),
            ),
            (
                &["system.network.toggle"],
                Lack::Unsupported("no way to turn a radio on or off is known"),
            ),
            (&["system.network.ssid"], Lack::Permission),
        ],
    },
    PlatformProfile {
        id: "linux:hyprland",
        name: "Linux with Hyprland",
        platform: Platform::Linux,
        missing: &[
            (
                &["host.appbar"],
                Lack::Unsupported("application toolbars are a Windows mechanism"),
            ),
            (
                &["native.taskbar.modify"],
                Lack::Unsupported("Hyprland has no taskbar of its own"),
            ),
        ],
    },
    PlatformProfile {
        id: "macos",
        name: "macOS",
        platform: Platform::Macos,
        missing: &[
            (
                WORKSPACES,
                Lack::Unsupported("macOS has no public way to list or switch Spaces"),
            ),
            (
                &["host.layer-shell"],
                Lack::Unsupported("layer-shell is a Wayland protocol"),
            ),
            (
                &["host.appbar"],
                Lack::Unsupported("macOS gives no application a screen edge"),
            ),
            (
                &["native.taskbar.modify"],
                Lack::Unsupported("macOS has a Dock and no taskbar"),
            ),
            (
                &[
                    "desktop.windows.list",
                    "desktop.windows.focus",
                    "system.network.ssid",
                ],
                Lack::Permission,
            ),
        ],
    },
];

impl PlatformProfile {
    /// The profile with this [`id`](Self::id).
    ///
    /// # Errors
    ///
    /// [`PreviewError::Fixture`], naming the ones there are.
    pub fn find(id: &str) -> Result<&'static Self, PreviewError> {
        PROFILES
            .iter()
            .find(|profile| profile.id == id)
            .ok_or_else(|| {
                let names: Vec<&str> = PROFILES.iter().map(|profile| profile.id).collect();
                PreviewError::Fixture(format!(
                    "there is no platform `{id}`; choose one of {}",
                    names.join(", ")
                ))
            })
    }

    fn availability(&self, id: &str) -> Availability {
        let lack = self
            .missing
            .iter()
            .find(|(ids, _)| ids.contains(&id))
            .map(|(_, lack)| *lack);
        match lack {
            None => Availability::Supported,
            Some(Lack::Permission) => Availability::PermissionRequired,
            Some(Lack::Unsupported(why)) => {
                Availability::unavailable(UnavailableKind::UnsupportedPlatform, why)
                    .unwrap_or(Availability::PermissionRequired)
            }
        }
    }

    /// Every registered capability in the state it has here.
    pub fn capabilities(&self) -> CapabilitySnapshot {
        let adapter = REGISTRY
            .iter()
            .fold(MockAdapter::new(self.id), |adapter, spec| {
                adapter.with(Capability::new(
                    spec.capability_id(),
                    self.availability(spec.id),
                    spec.effect,
                ))
            });
        let mut service = CapabilityService::new(adapter);
        // The mock adapter answers with exactly this list.
        let _ = service.refresh();
        service.snapshot().clone()
    }
}

/// A simulated monitor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Monitor {
    /// Width in physical pixels.
    pub width: u32,
    /// Height in physical pixels.
    pub height: u32,
    /// Physical pixels per logical pixel.
    pub scale: f64,
}

impl Default for Monitor {
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
            scale: 1.0,
        }
    }
}

impl Monitor {
    /// Up to four monitors from `WIDTHxHEIGHT[@SCALE]`, separated by commas, for
    /// example `2560x1440@1.5,1920x1080`. They stand side by side; the first is
    /// the primary one.
    ///
    /// # Errors
    ///
    /// [`PreviewError::Fixture`] for anything else.
    pub fn parse_list(text: &str) -> Result<Vec<Self>, PreviewError> {
        let parse = |text: &str| {
            let (size, scale) = text.split_once('@').unwrap_or((text, "1"));
            let (width, height) = size.split_once('x')?;
            let monitor = Self {
                width: width.parse().ok()?,
                height: height.parse().ok()?,
                scale: scale.parse().ok()?,
            };
            let sizes = 320..=16_384;
            (sizes.contains(&monitor.width)
                && sizes.contains(&monitor.height)
                && (0.5..=4.0).contains(&monitor.scale))
            .then_some(monitor)
        };
        let monitors: Option<Vec<Self>> = text.split(',').map(parse).collect();
        monitors
            .filter(|monitors| monitors.len() <= 4)
            .ok_or_else(|| {
                PreviewError::Fixture(format!(
                    "`{text}` is no list of monitors; write up to four like 2560x1440@1.5,1920x1080"
                ))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{Monitor, PROFILES, PlatformProfile, REGISTRY};

    #[test]
    fn every_missing_capability_is_a_registered_one() {
        for profile in PROFILES {
            for id in profile.missing.iter().flat_map(|(ids, _)| *ids) {
                assert!(REGISTRY.iter().any(|spec| spec.id == *id), "{id}");
            }
            let snapshot = profile.capabilities();
            assert_eq!(snapshot.iter().count(), REGISTRY.len(), "{}", profile.id);
        }
        assert!(PlatformProfile::find("beos").is_err());
    }

    #[test]
    fn monitors_are_read_from_text() {
        let two = Monitor::parse_list("2560x1440@1.5,1920x1080").unwrap();
        assert_eq!(
            (two[0].width, two[0].scale, two[1].height),
            (2560, 1.5, 1080)
        );
        for wrong in [
            "",
            "x",
            "1920",
            "1920x0",
            "1920x1080@9",
            "1x1",
            "1920x1080,,",
        ] {
            assert!(Monitor::parse_list(wrong).is_err(), "{wrong}");
        }
    }
}
