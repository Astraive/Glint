//! Which monitors a surface is on (PRF-005): stable monitor keys, and the
//! user's places for single monitors and workspaces over the connected ones.
//!
//! No coordinates are kept anywhere. A place names a monitor by its key and
//! says how the surface lies there; [`SurfacePlacement::resolve`] makes a
//! rectangle of it from the monitors that are connected now.

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};

use crate::{DisplayTopology, LayoutError, MonitorTarget, SurfacePlacement};

/// The profile key of whichever monitor is the primary one.
pub const PRIMARY_MONITOR: &str = "primary";

/// The profile key of the first other monitor, in the order of their keys.
pub const SECONDARY_MONITOR: &str = "secondary";

/// What a monitor says about itself, for [`display_keys`]. It names a device in
/// somebody's home, so it is never stored, logged or shown.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct DisplayIdentity {
    /// The maker, as the monitor or the system writes it.
    pub vendor: String,
    /// The model.
    pub model: String,
    /// The serial number, or nothing.
    pub serial: String,
    /// Where it is plugged in, for example `DP-1`. It tells two monitors apart
    /// that say the same about themselves, and is otherwise no part of a key.
    pub connector: String,
}

// Not derived: a debug line must not name the device either.
impl std::fmt::Debug for DisplayIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DisplayIdentity").finish_non_exhaustive()
    }
}

impl DisplayIdentity {
    /// The identity in a monitor's EDID block; `None` when it is none.
    pub fn from_edid(edid: &[u8], connector: impl Into<String>) -> Option<Self> {
        const HEADER: [u8; 8] = [0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0];
        const SERIAL_TEXT: u8 = 0xFF;
        if edid.len() < 128 || edid[..8] != HEADER {
            return None;
        }
        // Three letters of five bits each, big-endian; `A` is 1.
        let packed = u16::from_be_bytes([edid[8], edid[9]]);
        let vendor = [10, 5, 0]
            .into_iter()
            .map(|shift| {
                let letter = u8::try_from((packed >> shift) & 0x1F).unwrap_or(0);
                char::from(b'@' + letter)
            })
            .collect();
        let number = u32::from_le_bytes([edid[12], edid[13], edid[14], edid[15]]);
        let text = edid[54..126]
            .chunks_exact(18)
            .find(|block| block[..3] == [0, 0, 0] && block[3] == SERIAL_TEXT)
            .map(|block| {
                let text = block[5..].split(|byte| *byte == b'\n').next();
                String::from_utf8_lossy(text.unwrap_or_default())
                    .trim()
                    .to_owned()
            })
            .unwrap_or_default();
        Some(Self {
            vendor,
            model: format!("{:04x}", u16::from_le_bytes([edid[10], edid[11]])),
            serial: match number {
                0 => text,
                number => format!("{number}/{text}"),
            },
            connector: connector.into(),
        })
    }

    fn is_blank(&self) -> bool {
        [&self.vendor, &self.model, &self.serial]
            .iter()
            .all(|text| text.trim().is_empty())
    }

    fn key(&self) -> String {
        if self.is_blank() {
            // Nothing but the socket is known, as in a virtual machine.
            let socket: String = self
                .connector
                .to_ascii_lowercase()
                .split(|letter: char| !letter.is_ascii_alphanumeric())
                .filter(|part| !part.is_empty())
                .flat_map(|part| ["-", part])
                .take(8)
                .collect();
            let socket = socket.get(..40).unwrap_or(&socket);
            return format!("output{}", socket.trim_end_matches('-'));
        }
        let mut hash = Sha256::new();
        hash.update(b"glint-monitor-v1");
        for text in [&self.vendor, &self.model, &self.serial] {
            hash.update([0]);
            hash.update(text.trim().as_bytes());
        }
        let digest = hash.finalize();
        let short: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
        format!("display-{short}")
    }
}

/// The profile key of each connected monitor, in the order of `displays`.
///
/// A key is made from what the monitor says about itself, so it is the same at
/// another socket, after a restart and next to other monitors, and it is a hash,
/// so it says neither maker nor serial number. Monitors that say the same get
/// `-2`, `-3` in the order of their connectors. One that says nothing is known
/// by its connector alone (`output-...`).
pub fn display_keys(displays: &[DisplayIdentity]) -> Vec<String> {
    let mut order: Vec<usize> = (0..displays.len()).collect();
    order.sort_by_key(|index| (&displays[*index].connector, *index));
    let mut keys = vec![String::new(); displays.len()];
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    for index in order {
        let key = displays[index].key();
        let count = seen.entry(key.clone()).or_insert(0);
        *count += 1;
        keys[index] = if *count == 1 {
            key
        } else {
            format!("{key}-{count}")
        };
    }
    keys
}

/// What the user set for one surface on one monitor or workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceOverride {
    /// Whether it is shown there.
    pub visible: bool,
    /// Its place there; `None` keeps the one it has anyway.
    pub placement: Option<SurfacePlacement>,
}

/// The user's places for one surface beside the one for every monitor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SurfacePlaces {
    /// By monitor key: [`PRIMARY_MONITOR`], [`SECONDARY_MONITOR`] or a
    /// monitor's own ([`display_keys`]).
    pub monitors: BTreeMap<String, PlaceOverride>,
    /// By the workspace's number.
    pub workspaces: BTreeMap<u32, PlaceOverride>,
}

/// One surface on one connected monitor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayPlace {
    /// The monitor's key in the snapshot. Give it to
    /// [`LayoutRequest::display_override`](crate::LayoutRequest::display_override).
    pub display: String,
    /// How the surface lies there.
    pub placement: SurfacePlacement,
}

impl SurfacePlaces {
    /// Where a surface with the `placement` for every monitor is now, in the
    /// order of the monitors' keys. Empty when the user does not want it on any
    /// of them, or not on this workspace.
    ///
    /// - It is on the monitors its placement names (primary, active or all) and
    ///   on every connected one it has a place of its own for, except where that
    ///   says it is not visible. A monitor's own key wins over its role.
    /// - A workspace's place wins over a monitor's. `workspace` is `None` where
    ///   the host has no workspaces; then none of them applies.
    /// - A place for a monitor that is not connected waits for it. When the
    ///   surface would be nowhere for that reason, it is on the primary monitor.
    ///
    /// # Errors
    ///
    /// [`LayoutError`] when the snapshot has no monitor, two with one key, or no
    /// primary one where it is needed.
    pub fn on(
        &self,
        placement: &SurfacePlacement,
        displays: &DisplayTopology,
        workspace: Option<u32>,
    ) -> Result<Vec<DisplayPlace>, LayoutError> {
        let keys = displays.keys()?;
        let here = workspace.and_then(|number| self.workspaces.get(&number));
        if here.is_some_and(|here| !here.visible) {
            return Ok(Vec::new());
        }
        let here = here.and_then(|here| here.placement.as_ref());
        let known = |key: &Option<String>| {
            let key = key.as_deref()?;
            keys.iter().copied().find(|known| *known == key)
        };
        let primary = known(&displays.primary);
        let secondary = keys.iter().copied().find(|key| Some(*key) != primary);
        let single = match here.unwrap_or(placement).monitor {
            MonitorTarget::All => None,
            MonitorTarget::Active => Some(known(&displays.active).or(primary)),
            MonitorTarget::Primary => Some(primary),
        };
        let own = |key: &str| {
            let role = if Some(key) == primary {
                PRIMARY_MONITOR
            } else if Some(key) == secondary {
                SECONDARY_MONITOR
            } else {
                return self.monitors.get(key);
            };
            self.monitors.get(key).or_else(|| self.monitors.get(role))
        };
        let at = |key: &str, own: Option<&PlaceOverride>| DisplayPlace {
            display: key.to_owned(),
            placement: here
                .or_else(|| own.and_then(|own| own.placement.as_ref()))
                .unwrap_or(placement)
                .clone(),
        };
        let places: Vec<DisplayPlace> = keys
            .iter()
            .copied()
            .map(|key| (key, own(key)))
            .filter(|(key, own)| match own {
                Some(own) => own.visible,
                None => single.is_none_or(|single| single == Some(*key)),
            })
            .map(|(key, own)| at(key, own))
            .collect();
        if !places.is_empty() {
            return Ok(places);
        }
        let connected = |key: &str| match key {
            PRIMARY_MONITOR => primary.is_some(),
            SECONDARY_MONITOR => secondary.is_some(),
            key => keys.contains(&key),
        };
        let waiting = self
            .monitors
            .iter()
            .find(|(key, own)| own.visible && !connected(key))
            .map(|(_, own)| own);
        match (primary, waiting) {
            (Some(primary), Some(own)) => Ok(vec![at(primary, Some(own))]),
            // The user turned it off on every monitor that is there.
            (Some(_), None) => Ok(Vec::new()),
            (None, _) => Err(LayoutError::NoPrimaryDisplay),
        }
    }
}

impl DisplayTopology {
    /// The keys of the connected displays, sorted.
    fn keys(&self) -> Result<Vec<&str>, LayoutError> {
        if self.displays.is_empty() {
            return Err(LayoutError::NoDisplays);
        }
        let mut keys: Vec<&str> = self.displays.iter().map(|d| d.id.as_str()).collect();
        keys.sort_unstable();
        let twice = keys.windows(2).find(|pair| pair[0] == pair[1]);
        let wrong = twice
            .map(|pair| pair[0])
            .or_else(|| keys.iter().copied().find(|key| key.is_empty()));
        match wrong {
            Some(key) => Err(LayoutError::InvalidDisplay {
                display_id: key.to_owned(),
                reason: "display keys must be nonempty and unique",
            }),
            None => Ok(keys),
        }
    }
}
