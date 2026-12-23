//! Stateless geometry for a single adapter snapshot; no host side effects.

use std::{collections::BTreeMap, fmt};

use crate::policy::MAX_COVERED;
use crate::{
    Anchor, BackendErrorKind, MAX_LOGICAL_PX, MAX_MARGIN_PX, MonitorTarget, PlacementKind,
    SurfacePlacement,
};

/// A point in the host's shared logical desktop space (right/down positive).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LogicalPoint {
    /// Horizontal coordinate; may be negative.
    pub x: f64,
    /// Vertical coordinate; may be negative.
    pub y: f64,
}

/// A size in device-independent pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LogicalSize {
    /// Horizontal extent.
    pub width: f64,
    /// Vertical extent.
    pub height: f64,
}

/// A rectangle in the host's shared logical desktop space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LogicalRect {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Horizontal extent.
    pub width: f64,
    /// Vertical extent.
    pub height: f64,
}

impl LogicalRect {
    fn visible(self) -> bool {
        let right = self.x + self.width;
        let bottom = self.y + self.height;
        right.is_finite() && bottom.is_finite() && right > self.x && bottom > self.y
    }

    fn contains(self, inner: Self) -> bool {
        self.x <= inner.x
            && self.y <= inner.y
            && inner.x + inner.width <= self.x + self.width
            && inner.y + inner.height <= self.y + self.height
    }
}

/// A rectangle in local, unrotated physical panel pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalRect {
    /// Left edge from the panel origin.
    pub x: u32,
    /// Top edge from the panel origin.
    pub y: u32,
    /// Horizontal extent.
    pub width: u32,
    /// Vertical extent.
    pub height: u32,
}

/// Total exclusion distances from the four unrotated physical panel edges.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalInsets {
    /// Inset from the top edge.
    pub top: u32,
    /// Inset from the right edge.
    pub right: u32,
    /// Inset from the bottom edge.
    pub bottom: u32,
    /// Inset from the left edge.
    pub left: u32,
}

/// Clockwise rotation of the native panel into the desktop's visible axes.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DisplayRotation {
    /// No rotation.
    #[default]
    Deg0,
    /// Clockwise quarter-turn.
    Deg90,
    /// Half-turn.
    Deg180,
    /// Clockwise three-quarter-turn.
    Deg270,
}

/// Geometry supplied by a trusted host, not by a theme.
#[derive(Debug, Clone, PartialEq)]
pub struct DisplayGeometry {
    /// Nonempty stable, privacy-safe key, unique within the topology.
    pub id: String,
    /// Position of the rotated display's top-left in shared logical space.
    pub logical_origin: LogicalPoint,
    /// Physical (width, height) in the panel's unrotated axes.
    pub native_size: (u32, u32),
    /// Finite, positive physical pixels per logical pixel.
    pub scale: f64,
    /// Clockwise rotation from native panel axes.
    pub rotation: DisplayRotation,
    /// Host work area (e.g. excluding taskbars/docks), in native axes. Must
    /// be inside the panel; use the full panel if it has no such exclusions.
    pub work_area: PhysicalRect,
    /// Physical safe-area exclusions (e.g. a notch) in native axes.
    pub safe_insets: PhysicalInsets,
    /// Existing reservations as total distances from the physical panel
    /// edges, not amounts to subtract again from the host work area. The
    /// caller excludes this surface's own old reservation if recalculating.
    pub reservation_insets: PhysicalInsets,
}

/// Current host display snapshot. Replace it and resolve again on change.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct DisplayTopology {
    /// Connected displays (enumeration order does not matter).
    pub displays: Vec<DisplayGeometry>,
    /// Declared primary key, if known.
    pub primary: Option<String>,
    /// Host-selected active key (e.g. focused window or pointer), if known.
    pub active: Option<String>,
}

/// Parsed manifest placement plus runtime information from trusted callers.
#[derive(Debug, Clone, Copy)]
pub struct LayoutRequest<'a> {
    /// Manifest placement after applying any existing profile refinements.
    pub placement: &'a SurfacePlacement,
    /// Explicit user-selected display key. Takes precedence over the
    /// manifest's monitor target, even `all`.
    pub display_override: Option<&'a str>,
    /// Optional measured size for unspecified dimensions of a free-sized
    /// surface. An explicit manifest size takes precedence on its axis.
    pub measured_size: Option<LogicalSize>,
    /// Optional popup trigger in the shared logical desktop space. The
    /// manifest anchor aligns the popup to it, subject to safe bounds.
    pub popup_trigger: Option<LogicalPoint>,
}

impl<'a> LayoutRequest<'a> {
    /// Start with a validated manifest placement and no runtime overrides.
    pub fn new(placement: &'a SurfacePlacement) -> Self {
        Self {
            placement,
            display_override: None,
            measured_size: None,
            popup_trigger: None,
        }
    }
}

/// The computed, nonempty logical geometry for one display.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedPlacement {
    /// The connected display selected from the current snapshot.
    pub display_id: String,
    /// The full display after rotation and scaling.
    pub display_bounds: LogicalRect,
    /// Usable area after intersecting work area, safe area and reservations.
    pub safe_bounds: LogicalRect,
    /// The surface rectangle. Desktop fills `display_bounds`; other kinds
    /// stay inside `safe_bounds`.
    pub bounds: LogicalRect,
}

/// A geometry calculation cannot produce reliable placement.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LayoutError {
    /// No connected displays.
    NoDisplays,
    /// The requested monitor needs a primary fallback, but none is connected.
    NoPrimaryDisplay,
    /// A free-sized surface is missing an explicit or measured dimension.
    MissingSize,
    /// Snapshot identity or selected display geometry is malformed.
    InvalidDisplay {
        /// Stable key if supplied by the host.
        display_id: String,
        /// Human-readable diagnostic.
        reason: &'static str,
    },
    /// Exclusions leave no usable rectangle for the selected display.
    NoUsableArea {
        /// The affected display.
        display_id: String,
    },
    /// The request has malformed placement or runtime geometry.
    InvalidRequest(&'static str),
}

impl LayoutError {
    /// Geometry-only error category; host permission, support and timeouts
    /// are reported separately by the backend, not inferred by the resolver.
    pub const fn kind(&self) -> BackendErrorKind {
        match self {
            Self::NoDisplays
            | Self::NoPrimaryDisplay
            | Self::MissingSize
            | Self::NoUsableArea { .. } => BackendErrorKind::Unavailable,
            Self::InvalidDisplay { .. } | Self::InvalidRequest(_) => BackendErrorKind::Failure,
        }
    }
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoDisplays => f.write_str("no connected displays"),
            Self::NoPrimaryDisplay => f.write_str("no connected primary display for placement"),
            Self::MissingSize => f.write_str("placement needs an explicit or measured size"),
            Self::InvalidDisplay { display_id, reason } => {
                write!(f, "invalid display {display_id:?}: {reason}")
            }
            Self::NoUsableArea { display_id } => {
                write!(f, "no usable area on display {display_id:?}")
            }
            Self::InvalidRequest(reason) => write!(f, "invalid layout request: {reason}"),
        }
    }
}

impl std::error::Error for LayoutError {}

impl SurfacePlacement {
    /// Resolve placement against one topology snapshot. No OS calls, cached
    /// positions, reservations, or host support assumptions are involved.
    /// Reuse the request with the new snapshot when topology changes. A
    /// missing explicit or active target falls back to the connected primary;
    /// `all` returns one placement per connected display in stable key order.
    ///
    /// # Errors
    /// No geometry is returned if the request is invalid, a required target
    /// is unavailable, or any selected display has no reliable usable area.
    pub fn resolve(
        displays: &DisplayTopology,
        requested: &LayoutRequest<'_>,
    ) -> Result<Vec<ResolvedPlacement>, LayoutError> {
        let mut connected = BTreeMap::new();
        for display in &displays.displays {
            if display.id.is_empty() || connected.insert(display.id.as_str(), display).is_some() {
                return Err(display.invalid("display keys must be nonempty and unique"));
            }
        }
        if connected.is_empty() {
            return Err(LayoutError::NoDisplays);
        }

        let layout = PlacementLayout::from_request(requested)?;
        let single_target = requested
            .display_override
            .or(match requested.placement.monitor {
                MonitorTarget::Active => displays.active.as_deref(),
                _ => None,
            });
        if requested.display_override.is_none() && requested.placement.monitor == MonitorTarget::All
        {
            connected
                .into_values()
                .map(|display| layout.on(display))
                .collect()
        } else {
            let selected = single_target
                .and_then(|id| connected.get(id))
                .or_else(|| displays.primary.as_deref().and_then(|id| connected.get(id)))
                .ok_or(LayoutError::NoPrimaryDisplay)?;
            Ok(vec![layout.on(selected)?])
        }
    }
}

#[derive(Clone, Copy)]
struct PixelEdges {
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
}

impl PixelEdges {
    fn intersect(self, other: Self) -> Self {
        Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }

    fn logical(self, display: &DisplayGeometry, within: Option<LogicalRect>) -> LogicalRect {
        let Self {
            left,
            top,
            right,
            bottom,
        } = self;
        let (width, height) = display.native_size;
        let (left, top, right, bottom) = match display.rotation {
            DisplayRotation::Deg0 => (left, top, right, bottom),
            DisplayRotation::Deg90 => (height - bottom, left, height - top, right),
            DisplayRotation::Deg180 => (width - right, height - bottom, width - left, height - top),
            DisplayRotation::Deg270 => (top, width - right, bottom, width - left),
        };
        let convert = |origin: f64, coordinate| origin + f64::from(coordinate) / display.scale;
        let x = convert(display.logical_origin.x, left);
        let y = convert(display.logical_origin.y, top);
        let mut right = convert(display.logical_origin.x, right);
        let mut bottom = convert(display.logical_origin.y, bottom);
        // The converted outer edge itself may have rounded inward when
        // stored as origin + size. Keep inner rectangles inside that edge.
        if let Some(outer) = within {
            right = right.min(outer.x + outer.width);
            bottom = bottom.min(outer.y + outer.height);
        }
        LogicalRect {
            x,
            y,
            width: contained_span(x, right),
            height: contained_span(y, bottom),
        }
    }
}

impl DisplayGeometry {
    fn invalid(&self, reason: &'static str) -> LayoutError {
        LayoutError::InvalidDisplay {
            display_id: self.id.clone(),
            reason,
        }
    }

    fn bounds(&self) -> Result<(LogicalRect, LogicalRect), LayoutError> {
        let (width, height) = self.native_size;
        if width == 0
            || height == 0
            || !self.scale.is_finite()
            || self.scale <= 0.0
            || !self.logical_origin.x.is_finite()
            || !self.logical_origin.y.is_finite()
        {
            return Err(self.invalid("invalid panel size, scale or origin"));
        }
        let PhysicalRect {
            x,
            y,
            width: work_width,
            height: work_height,
        } = self.work_area;
        let work = PixelEdges {
            left: x,
            top: y,
            right: x
                .checked_add(work_width)
                .filter(|right| *right <= width)
                .ok_or_else(|| self.invalid("work area is outside the display"))?,
            bottom: y
                .checked_add(work_height)
                .filter(|bottom| *bottom <= height)
                .ok_or_else(|| self.invalid("work area is outside the display"))?,
        };
        let exclusions = |insets: PhysicalInsets| {
            if insets.left > width
                || insets.right > width
                || insets.top > height
                || insets.bottom > height
            {
                return Err(self.invalid("insets exceed the display dimensions"));
            }
            Ok(PixelEdges {
                left: insets.left,
                top: insets.top,
                right: width - insets.right,
                bottom: height - insets.bottom,
            })
        };
        // Intersect exclusions measured from the same edges, never sum them.
        let safe_pixels = work
            .intersect(exclusions(self.safe_insets)?)
            .intersect(exclusions(self.reservation_insets)?);
        if safe_pixels.left >= safe_pixels.right || safe_pixels.top >= safe_pixels.bottom {
            return Err(LayoutError::NoUsableArea {
                display_id: self.id.clone(),
            });
        }
        let full = PixelEdges {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        }
        .logical(self, None);
        let safe = safe_pixels.logical(self, Some(full));
        if !full.visible() || !safe.visible() || !full.contains(safe) {
            return Err(self.invalid("bounds cannot be represented in logical space"));
        }
        Ok((full, safe))
    }
}

#[derive(Clone, Copy)]
enum Alignment {
    Start,
    Center,
    End,
}

fn align(anchor: Anchor) -> (Alignment, Alignment) {
    use Alignment::{Center, End, Start};

    match anchor {
        Anchor::TopLeft => (Start, Start),
        Anchor::Top => (Center, Start),
        Anchor::TopRight => (End, Start),
        Anchor::Left => (Start, Center),
        Anchor::Center => (Center, Center),
        Anchor::Right => (End, Center),
        Anchor::BottomLeft => (Start, End),
        Anchor::Bottom => (Center, End),
        Anchor::BottomRight => (End, End),
    }
}

#[derive(Clone, Copy)]
enum PlacementLayout {
    Desktop,
    Anchored {
        anchor: Anchor,
        // An omitted axis spans the safe region; only edge placements do this.
        width: Option<f64>,
        height: Option<f64>,
        margin: f64,
        trigger: Option<LogicalPoint>,
    },
}

fn desired_axis(
    explicit: Option<u32>,
    measured: Option<f64>,
    min: Option<u32>,
    max: Option<u32>,
) -> Result<Option<f64>, LayoutError> {
    let (low, high) = (
        f64::from(min.unwrap_or(1)),
        f64::from(max.unwrap_or(MAX_LOGICAL_PX)),
    );
    let desired = explicit.map(f64::from);
    if low > high || desired.is_some_and(|value| value < low || value > high) {
        return Err(LayoutError::InvalidRequest(
            "inconsistent requested size and bounds",
        ));
    }
    let desired = desired.or(measured).ok_or(LayoutError::MissingSize)?;
    if !desired.is_finite() || desired <= 0.0 {
        return Err(LayoutError::InvalidRequest(
            "measured size must be finite and positive",
        ));
    }
    Ok(Some(desired.clamp(low, high)))
}

impl PlacementLayout {
    fn from_request(request: &LayoutRequest<'_>) -> Result<Self, LayoutError> {
        let placement = request.placement;
        let size_fields = [
            placement.width,
            placement.height,
            placement.min_width,
            placement.max_width,
            placement.min_height,
            placement.max_height,
        ];
        if placement.margin > MAX_MARGIN_PX
            || size_fields
                .into_iter()
                .flatten()
                .any(|size| size == 0 || size > MAX_LOGICAL_PX)
        {
            return Err(LayoutError::InvalidRequest(
                "manifest size or margin outside the accepted range",
            ));
        }
        if let Some(trigger) = request.popup_trigger
            && (placement.kind != PlacementKind::Popup
                || !trigger.x.is_finite()
                || !trigger.y.is_finite())
        {
            return Err(LayoutError::InvalidRequest(
                "trigger must be a finite popup coordinate",
            ));
        }

        if placement.kind == PlacementKind::Desktop {
            if placement.anchor.is_some()
                || placement.margin != 0
                || size_fields.iter().any(Option::is_some)
            {
                return Err(LayoutError::InvalidRequest(
                    "desktop fills the display without an anchor, size or margin",
                ));
            }
            return Ok(Self::Desktop);
        }
        let anchor = placement
            .anchor
            .ok_or(LayoutError::InvalidRequest("missing anchor"))?;
        let (width, height) = if placement.kind == PlacementKind::Edge {
            if size_fields[2..].iter().any(Option::is_some) {
                return Err(LayoutError::InvalidRequest(
                    "edge requires a fixed thickness",
                ));
            }
            match (anchor, placement.width, placement.height) {
                (Anchor::Top | Anchor::Bottom, None, Some(height)) => {
                    (None, Some(f64::from(height)))
                }
                (Anchor::Left | Anchor::Right, Some(width), None) => (Some(f64::from(width)), None),
                _ => {
                    return Err(LayoutError::InvalidRequest(
                        "edge requires a cardinal anchor and only a thickness",
                    ));
                }
            }
        } else {
            if placement.kind == PlacementKind::Popup && placement.monitor == MonitorTarget::All {
                return Err(LayoutError::InvalidRequest(
                    "popup cannot target all displays",
                ));
            }
            (
                desired_axis(
                    placement.width,
                    request.measured_size.map(|size| size.width),
                    placement.min_width,
                    placement.max_width,
                )?,
                desired_axis(
                    placement.height,
                    request.measured_size.map(|size| size.height),
                    placement.min_height,
                    placement.max_height,
                )?,
            )
        };

        Ok(Self::Anchored {
            anchor,
            width,
            height,
            margin: f64::from(placement.margin),
            trigger: request.popup_trigger,
        })
    }

    fn on(self, display: &DisplayGeometry) -> Result<ResolvedPlacement, LayoutError> {
        let (display_bounds, safe_bounds) = display.bounds()?;
        let bounds = match self {
            Self::Desktop => display_bounds,
            Self::Anchored {
                anchor,
                width,
                height,
                margin,
                trigger,
            } => {
                let (horizontal, vertical) = align(anchor);
                let (width, height) = uncover(display_bounds, safe_bounds, width, height);
                let (x, width) = fit(
                    safe_bounds.x,
                    safe_bounds.width,
                    horizontal,
                    width,
                    margin,
                    trigger.map(|p| p.x),
                );
                let (y, height) = fit(
                    safe_bounds.y,
                    safe_bounds.height,
                    vertical,
                    height,
                    margin,
                    trigger.map(|p| p.y),
                );
                let bounds = LogicalRect {
                    x,
                    y,
                    width,
                    height,
                };
                if !bounds.visible() || !safe_bounds.contains(bounds) {
                    return Err(
                        display.invalid("surface bounds cannot be represented in the usable area")
                    );
                }
                bounds
            }
        };
        Ok(ResolvedPlacement {
            display_id: display.id.clone(),
            display_bounds,
            safe_bounds,
            bounds,
        })
    }
}

/// Shrinks a surface that would cover the whole display to [`MAX_COVERED`] of
/// it (SEC-003): an edge in its thickness, anything else in its height.
fn uncover(
    display: LogicalRect,
    safe: LogicalRect,
    width: Option<f64>,
    height: Option<f64>,
) -> (Option<f64>, Option<f64>) {
    let limit = |extent: f64| extent * MAX_COVERED;
    let covers = |size: Option<f64>, usable: f64, extent: f64| {
        size.unwrap_or(usable).min(usable) > limit(extent)
    };
    if !covers(width, safe.width, display.width) || !covers(height, safe.height, display.height) {
        (width, height)
    } else if height.is_some() {
        (width, Some(limit(display.height)))
    } else {
        (Some(limit(display.width)), height)
    }
}

fn fit(
    start: f64,
    extent: f64,
    alignment: Alignment,
    desired: Option<f64>,
    margin: f64,
    trigger: Option<f64>,
) -> (f64, f64) {
    let Some(desired) = desired else {
        return (start, extent);
    };
    // Fit the surface before its optional margin. A cramped display may
    // override the requested minimum, but a large margin never does.
    let size = desired.min(extent);
    let margin = margin.min(extent - size);
    let (start, end) = match alignment {
        Alignment::Start => (start + margin, start + extent),
        Alignment::Center => (start, start + extent),
        Alignment::End => (start, start + (extent - margin)),
    };
    let size = size.min(contained_span(start, end));
    let last = (end - size).max(start);
    let preferred = match (alignment, trigger) {
        (Alignment::Start, Some(at)) => at + margin,
        (Alignment::Center, Some(at)) => at - size / 2.0,
        (Alignment::End, Some(at)) => at - margin - size,
        (Alignment::Start, None) => start,
        (Alignment::Center, None) => start + (last - start) / 2.0,
        (Alignment::End, None) => last,
    };
    let origin = preferred.clamp(start, last);
    (origin, size.min(contained_span(origin, end)))
}

fn contained_span(start: f64, end: f64) -> f64 {
    let span = end - start;
    // Subtraction and then addition can round a shared boundary outward.
    // Shrink by one representable step only in that case.
    if start + span > end {
        span.next_down()
    } else {
        span
    }
}
