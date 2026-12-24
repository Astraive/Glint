//! One simulated desktop: which surfaces a theme shows on it, and where.

use std::collections::BTreeSet;

use glint_platform::{Availability, CapabilitySnapshot};
use glint_renderer::bridge::PageId;
use glint_surfaces::{
    DismissTrigger, DisplayGeometry, DisplayRotation, DisplayTopology, LayoutRequest, LogicalPoint,
    LogicalRect, LogicalSize, PhysicalInsets, PhysicalRect, PlacementKind, SurfaceDefinition,
    SurfacePlacement,
};
use serde_json::{Value, json};

use crate::Monitor;
use crate::theme::Theme;

/// Room for a surface that names no size. A native host would measure the page.
const UNSIZED: LogicalSize = LogicalSize {
    width: 380.0,
    height: 480.0,
};

/// One page on the desktop.
#[derive(Debug, Clone)]
pub(crate) struct Frame {
    /// A new one for every document, so the stage loads it afresh.
    pub(crate) id: u64,
    pub(crate) surface: String,
    pub(crate) monitor: String,
    /// The origin's host name and the page's path on it.
    pub(crate) host: String,
    pub(crate) path: String,
    pub(crate) scale: f64,
    pub(crate) bounds: LogicalRect,
    pub(crate) kind: PlacementKind,
    pub(crate) dismiss_on: Vec<DismissTrigger>,
    pub(crate) fingerprint: String,
    pub(crate) shown: bool,
    /// The page's identity on the bridge, once its document asked for one.
    pub(crate) page: Option<PageId>,
    /// Its renderer died and it is not loaded.
    pub(crate) closed: bool,
}

/// A surface that is not there, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Disabled {
    pub(crate) surface: String,
    pub(crate) reason: String,
}

/// What a theme looks like on a desktop, before any page is loaded.
pub(crate) struct Plan {
    pub(crate) frames: Vec<Frame>,
    pub(crate) disabled: Vec<Disabled>,
}

/// The monitors side by side, as a host would describe them.
pub(crate) fn topology(monitors: &[Monitor]) -> DisplayTopology {
    let mut left = 0.0;
    let displays = monitors
        .iter()
        .enumerate()
        .map(|(index, monitor)| {
            let origin = LogicalPoint { x: left, y: 0.0 };
            left += f64::from(monitor.width) / monitor.scale;
            DisplayGeometry {
                id: (index + 1).to_string(),
                logical_origin: origin,
                native_size: (monitor.width, monitor.height),
                scale: monitor.scale,
                rotation: DisplayRotation::Deg0,
                work_area: PhysicalRect {
                    x: 0,
                    y: 0,
                    width: monitor.width,
                    height: monitor.height,
                },
                safe_insets: PhysicalInsets::default(),
                reservation_insets: PhysicalInsets::default(),
            }
        })
        .collect();
    DisplayTopology {
        displays,
        primary: Some("1".into()),
        active: Some("1".into()),
    }
}

/// Why a capability cannot be used, in one line.
fn lack(availability: &Availability) -> Option<String> {
    match availability {
        Availability::Unavailable { reason } => Some(reason.detail().to_owned()),
        Availability::PermissionRequired => {
            Some("the user has to allow it in the system's settings first".into())
        }
        _ => None,
    }
}

/// What the theme names and this platform does not offer.
pub(crate) fn warnings(theme: &Theme, capabilities: &CapabilitySnapshot) -> Vec<String> {
    let required: BTreeSet<&str> = theme
        .manifest
        .required_capabilities
        .iter()
        .map(String::as_str)
        .collect();
    theme
        .declared()
        .iter()
        .filter_map(|id| {
            let why = lack(&capabilities.availability(id))?;
            let need = if required.contains(id.as_str()) {
                "the theme requires"
            } else {
                "the theme uses"
            };
            Some(format!("{need} {id}, which is missing here: {why}"))
        })
        .collect()
}

/// Which surfaces open where. Panels that keep their edge free come first, as
/// they do on a real desktop.
pub(crate) fn plan(theme: &Theme, capabilities: &CapabilitySnapshot, monitors: &[Monitor]) -> Plan {
    let mut displays = topology(monitors);
    let mut plan = Plan {
        frames: Vec::new(),
        disabled: Vec::new(),
    };
    let mut surfaces: Vec<&SurfaceDefinition> = theme.surfaces.iter().collect();
    surfaces.sort_by_key(|surface| !surface.behavior.reserve_work_area);
    for surface in surfaces {
        let missing = surface.capabilities.required.iter().find_map(|id| {
            lack(&capabilities.availability(id)).map(|why| format!("needs {id}: {why}"))
        });
        if let Some(reason) = missing {
            plan.disabled.push(Disabled {
                surface: surface.id.clone(),
                reason,
            });
            continue;
        }
        let needs = capabilities.accessibility();
        let placement = surface.placement.with_room(|length| needs.room(length));
        let mut request = LayoutRequest::new(&placement);
        request.measured_size = Some(UNSIZED);
        let places = match SurfacePlacement::resolve(&displays, &request) {
            Ok(places) => places,
            Err(error) => {
                plan.disabled.push(Disabled {
                    surface: surface.id.clone(),
                    reason: format!("has no place: {error}"),
                });
                continue;
            }
        };
        for place in places {
            if surface.behavior.reserve_work_area {
                reserve(&mut displays, &place.display_id, place.bounds);
            }
            plan.frames.push(Frame {
                id: 0,
                surface: surface.id.clone(),
                host: theme.host().to_owned(),
                path: theme.path(&surface.entrypoint),
                scale: displays
                    .displays
                    .iter()
                    .find(|display| display.id == place.display_id)
                    .map_or(1.0, |display| display.scale),
                monitor: place.display_id,
                bounds: place.bounds,
                kind: surface.placement.kind,
                dismiss_on: surface.behavior.dismiss_on.clone(),
                fingerprint: theme.fingerprint(&surface.id).to_owned(),
                // As the shell does: a panel is there, a launcher is asked for.
                shown: surface.behavior.dismiss_on.is_empty(),
                page: None,
                closed: false,
            });
        }
    }
    plan
}

/// Takes the edge that `bounds` lies on out of the space for later surfaces.
fn reserve(displays: &mut DisplayTopology, id: &str, bounds: LogicalRect) {
    let Some(display) = displays.displays.iter_mut().find(|d| d.id == id) else {
        return;
    };
    let scale = display.scale;
    let (width, height) = display.native_size;
    // Rounded up, and inside the monitor.
    let pixels = |logical: f64, most: u32| {
        let pixels = (logical * scale).ceil().max(0.0);
        if pixels >= f64::from(most) {
            most
        } else {
            pixels as u32
        }
    };
    let left = bounds.x - display.logical_origin.x;
    let top = bounds.y - display.logical_origin.y;
    let insets = &mut display.reservation_insets;
    let wide = bounds.width > bounds.height;
    let near_start =
        |offset: f64, size: f64, whole: u32| offset + size / 2.0 < f64::from(whole) / scale / 2.0;
    match (wide, wide && near_start(top, bounds.height, height)) {
        (true, true) => insets.top = insets.top.max(pixels(top + bounds.height, height)),
        (true, false) => {
            insets.bottom = insets.bottom.max(height - pixels(top, height));
        }
        _ if near_start(left, bounds.width, width) => {
            insets.left = insets.left.max(pixels(left + bounds.width, width));
        }
        _ => insets.right = insets.right.max(width - pixels(left, width)),
    }
}

/// For the stage: monitors in logical pixels.
pub(crate) fn monitors_json(monitors: &[Monitor]) -> Value {
    topology(monitors)
        .displays
        .iter()
        .map(|display| {
            let (width, height) = display.native_size;
            json!({
                "id": display.id,
                "x": display.logical_origin.x,
                "y": display.logical_origin.y,
                "width": f64::from(width) / display.scale,
                "height": f64::from(height) / display.scale,
                "text": format!("{width} x {height} at {}%", display.scale * 100.0),
            })
        })
        .collect()
}

impl Frame {
    pub(crate) fn layer(&self) -> u8 {
        match self.kind {
            PlacementKind::Desktop => 0,
            PlacementKind::Edge | PlacementKind::Floating => 1,
            _ => 2,
        }
    }
}
