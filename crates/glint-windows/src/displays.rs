//! Displays as Windows reports them, and where a surface goes on them.
//!
//! Windows works in physical pixels of one virtual desktop and reports a turned
//! display with its axes turned already. The layout rules work in logical pixels
//! and in the panel's own axes, so this translates both ways.

use glint_surfaces::{
    Anchor, DisplayGeometry, DisplayRotation, DisplayTopology, LayoutError, LayoutRequest,
    LogicalPoint, LogicalRect, MonitorTarget, PhysicalInsets, PhysicalRect, PlacementKind,
    SurfaceDefinition, SurfaceLayer, SurfacePlacement,
};

/// A rectangle in physical pixels of the virtual desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Rect {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
}

impl Rect {
    pub(crate) fn width(self) -> i32 {
        self.right - self.left
    }

    pub(crate) fn height(self) -> i32 {
        self.bottom - self.top
    }
}

/// One connected display.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Display {
    /// A stable key that names no maker, model or connector.
    pub(crate) id: String,
    /// All of it, as the user sees it.
    pub(crate) rect: Rect,
    /// Without the taskbar and other reserved edges.
    pub(crate) work: Rect,
    /// Pixels per logical inch; 96 is 100 %.
    pub(crate) dpi: u32,
    /// How it is turned.
    pub(crate) rotation: DisplayRotation,
    pub(crate) primary: bool,
}

impl Display {
    pub(crate) fn scale(&self) -> f64 {
        f64::from(self.dpi) / 96.0
    }

    /// Whole physical pixels for a length in logical ones.
    pub(crate) fn pixels(&self, logical: u32) -> i32 {
        (f64::from(logical) * self.scale()).round() as i32
    }

    fn origin(&self) -> LogicalPoint {
        LogicalPoint {
            x: f64::from(self.rect.left) / self.scale(),
            y: f64::from(self.rect.top) / self.scale(),
        }
    }

    /// `rect` from the display's corner, in the panel's own axes: the inverse of
    /// what the layout does with a turned display.
    fn native(&self, rect: Rect) -> PhysicalRect {
        let (width, height) = (self.rect.width(), self.rect.height());
        let (left, top) = (rect.left - self.rect.left, rect.top - self.rect.top);
        let (right, bottom) = (rect.right - self.rect.left, rect.bottom - self.rect.top);
        let (left, top, right, bottom) = match self.rotation {
            DisplayRotation::Deg90 => (top, width - right, bottom, width - left),
            DisplayRotation::Deg180 => (width - right, height - bottom, width - left, height - top),
            DisplayRotation::Deg270 => (height - bottom, left, height - top, right),
            _ => (left, top, right, bottom),
        };
        let positive = |value: i32| u32::try_from(value).unwrap_or(0);
        PhysicalRect {
            x: positive(left),
            y: positive(top),
            width: positive(right - left),
            height: positive(bottom - top),
        }
    }

    fn geometry(&self, work: Rect) -> DisplayGeometry {
        let panel = self.native(self.rect);
        DisplayGeometry {
            id: self.id.clone(),
            logical_origin: self.origin(),
            native_size: (panel.width, panel.height),
            scale: self.scale(),
            rotation: self.rotation,
            work_area: self.native(work),
            safe_insets: PhysicalInsets::default(),
            // Windows has taken them off the work area already.
            reservation_insets: PhysicalInsets::default(),
        }
    }

    fn physical(&self, bounds: LogicalRect) -> Rect {
        let origin = self.origin();
        let x = |value: f64| self.rect.left + ((value - origin.x) * self.scale()).round() as i32;
        let y = |value: f64| self.rect.top + ((value - origin.y) * self.scale()).round() as i32;
        Rect {
            left: x(bounds.x),
            top: y(bounds.y),
            right: x(bounds.x + bounds.width),
            bottom: y(bounds.y + bounds.height),
        }
    }
}

/// The connected displays, for the core.
pub(crate) fn topology(displays: &[Display]) -> DisplayTopology {
    DisplayTopology {
        displays: displays
            .iter()
            .map(|display| display.geometry(display.work))
            .collect(),
        primary: displays
            .iter()
            .find(|display| display.primary)
            .map(|display| display.id.clone()),
        active: None,
    }
}

/// Whether a display came, went, was turned, or got another place, size or
/// scale. A work area changes with every panel, so it does not count.
pub(crate) fn changed(before: &[Display], after: &[Display]) -> bool {
    let without_work = |displays: &[Display]| -> Vec<Display> {
        let mut displays: Vec<Display> = displays
            .iter()
            .map(|display| Display {
                work: display.rect,
                ..display.clone()
            })
            .collect();
        displays.sort_by(|a, b| a.id.cmp(&b.id));
        displays
    };
    without_work(before) != without_work(after)
}

/// Where the host writes that a surface is Glint's (SEC-003). Theme code can
/// neither draw there nor cover it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mark {
    /// An ordinary window, or the default theme's own bar.
    None,
    /// A strip below the page.
    Bottom,
    /// A field at the end of a horizontal bar.
    End,
}

impl Mark {
    /// Height of [`Mark::Bottom`] in logical pixels.
    pub(crate) const STRIP: u32 = 20;
    /// Width of [`Mark::End`] in logical pixels.
    pub(crate) const FIELD: u32 = 96;

    /// What stays above other windows or takes the keyboard is marked. The bar of
    /// the default theme is part of Glint, says so itself, and is no dialog.
    pub(crate) fn of(definition: &SurfaceDefinition, layer: SurfaceLayer, bundled: bool) -> Self {
        let edge = definition.placement.kind == PlacementKind::Edge;
        let marked = layer == SurfaceLayer::AboveWindows
            || definition.behavior.focus == glint_surfaces::FocusPolicy::Exclusive;
        match (marked, edge, definition.placement.anchor) {
            (false, ..) => Self::None,
            (true, true, _) if bundled => Self::None,
            (true, true, Some(Anchor::Top | Anchor::Bottom)) => Self::End,
            _ => Self::Bottom,
        }
    }

    /// The parts of a window for the page and for the mark, from its corner.
    pub(crate) fn split(self, display: &Display, width: i32, height: i32) -> (Rect, Option<Rect>) {
        let whole = Rect {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        match self {
            Self::None => (whole, None),
            Self::Bottom => {
                let at = (height - display.pixels(Self::STRIP)).max(0);
                (
                    Rect {
                        bottom: at,
                        ..whole
                    },
                    Some(Rect { top: at, ..whole }),
                )
            }
            Self::End => {
                let at = (width - display.pixels(Self::FIELD)).max(0);
                (
                    Rect { right: at, ..whole },
                    Some(Rect { left: at, ..whole }),
                )
            }
        }
    }
}

/// A window of a surface.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Place {
    /// Empty for a surface with one window, otherwise the display's key.
    pub(crate) slot: String,
    pub(crate) display: Display,
    pub(crate) rect: Rect,
}

/// Where the windows of a surface go. `active` is the display with the window in
/// front. A bar that reserves its edge is asked for on the whole edge; Windows
/// then moves it beside other bars.
pub(crate) fn places(
    definition: &SurfaceDefinition,
    mark: Mark,
    displays: &[Display],
    active: Option<&str>,
) -> Result<Vec<Place>, LayoutError> {
    let mut placement: SurfacePlacement = definition.placement.clone();
    if mark == Mark::Bottom && placement.kind != PlacementKind::Edge {
        // The page gets the size that it asked for.
        for height in [
            &mut placement.height,
            &mut placement.min_height,
            &mut placement.max_height,
        ] {
            *height =
                height.map(|height| (height + Mark::STRIP).min(glint_surfaces::MAX_LOGICAL_PX));
        }
    }
    let reserves = definition.behavior.reserve_work_area;
    let known = DisplayTopology {
        displays: displays
            .iter()
            .map(|display| display.geometry(if reserves { display.rect } else { display.work }))
            .collect(),
        active: active.map(str::to_owned),
        ..topology(displays)
    };
    let one = placement.monitor != MonitorTarget::All;
    Ok(
        SurfacePlacement::resolve(&known, &LayoutRequest::new(&placement))?
            .into_iter()
            .filter_map(|resolved| {
                let display = displays
                    .iter()
                    .find(|display| display.id == resolved.display_id)?;
                Some(Place {
                    slot: if one {
                        String::new()
                    } else {
                        display.id.clone()
                    },
                    rect: display.physical(resolved.bounds),
                    display: display.clone(),
                })
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn display(id: &str, left: i32, top: i32, width: i32, height: i32, dpi: u32) -> Display {
        let rect = Rect {
            left,
            top,
            right: left + width,
            bottom: top + height,
        };
        Display {
            id: id.to_owned(),
            rect,
            // A taskbar of 40 logical pixels.
            work: Rect {
                bottom: rect.bottom - (40 * dpi as i32) / 96,
                ..rect
            },
            dpi,
            rotation: DisplayRotation::Deg0,
            primary: left == 0 && top == 0,
        }
    }

    fn surface(id: &str, value: Value) -> SurfaceDefinition {
        SurfaceDefinition::parse(id, &value).unwrap()
    }

    fn panel(monitor: &str) -> SurfaceDefinition {
        surface(
            "panel",
            json!({
                "entry": "index.html",
                "placement": { "monitor": monitor },
                "behavior": { "reserveWorkArea": true }
            }),
        )
    }

    fn popup() -> SurfaceDefinition {
        surface(
            "control-center",
            json!({ "entry": "index.html", "placement": { "width": 360, "height": 460, "margin": 8 } }),
        )
    }

    /// WIN-008: 100 % beside 150 % and 200 %, one of them left of the primary.
    #[test]
    fn each_display_uses_its_own_scale() {
        let displays = [
            display("a", 0, 0, 1920, 1080, 96),
            display("b", 1920, -200, 2560, 1440, 144),
            display("c", -3840, 0, 3840, 2160, 192),
        ];
        let bars = places(&panel("all"), Mark::None, &displays, None).unwrap();
        let rects: Vec<_> = bars
            .iter()
            .map(|bar| (bar.slot.as_str(), bar.rect))
            .collect();
        let bar = |left, top, width, height| Rect {
            left,
            top,
            right: left + width,
            bottom: top + height,
        };
        assert_eq!(
            rects,
            [
                ("a", bar(0, 0, 1920, 40)),
                ("b", bar(1920, -200, 2560, 60)),
                ("c", bar(-3840, 0, 3840, 80)),
            ]
        );

        // The page keeps its 360 x 460; the mark comes on top of that.
        let shown = &places(&popup(), Mark::Bottom, &displays, None).unwrap()[0];
        assert_eq!((shown.rect.width(), shown.rect.height()), (360, 480));
        assert_eq!(shown.rect.right, 1920 - 8);
        let (page, mark) = Mark::Bottom.split(&shown.display, 360, 480);
        assert_eq!((page.height(), mark.unwrap().height()), (460, 20));
    }

    #[test]
    fn surfaces_follow_when_their_display_goes() {
        let both = [
            display("a", 0, 0, 1920, 1080, 96),
            display("b", 1920, 0, 2560, 1440, 144),
        ];
        let active = surface(
            "control-center",
            json!({ "entry": "index.html", "placement": { "monitor": "active", "width": 360, "height": 460 } }),
        );
        let there = &places(&active, Mark::Bottom, &both, Some("b")).unwrap()[0];
        assert_eq!(there.display.id, "b");
        // Unplugged: the window comes back to the display that is left.
        let left = [both[0].clone()];
        let back = &places(&active, Mark::Bottom, &left, Some("b")).unwrap()[0];
        assert_eq!((back.display.id.as_str(), back.slot.as_str()), ("a", ""));
        assert!(back.rect.right <= 1920 && back.rect.left >= 0);
        assert_eq!(
            places(&panel("all"), Mark::None, &left, None)
                .unwrap()
                .len(),
            1
        );
        assert!(changed(&both, &left));
        // For a moment during a change there may be none.
        assert!(places(&panel("all"), Mark::None, &[], None).is_err());
    }

    #[test]
    fn the_visible_axes_survive_every_rotation() {
        for rotation in [
            DisplayRotation::Deg0,
            DisplayRotation::Deg90,
            DisplayRotation::Deg180,
            DisplayRotation::Deg270,
        ] {
            // The user sees 1080 x 1920 and the taskbar at the bottom.
            let turned = Display {
                rotation,
                ..display("t", 100, 50, 1080, 1920, 96)
            };
            let displays = [turned.clone()];
            let bar = &places(&panel("all"), Mark::None, &displays, None).unwrap()[0];
            assert_eq!(
                bar.rect,
                Rect {
                    left: 100,
                    top: 50,
                    right: 1180,
                    bottom: 90
                },
                "{rotation:?}"
            );
            let toast = surface(
                "notification",
                json!({ "entry": "index.html", "placement": {
                    "anchor": "bottom", "monitor": "all", "width": 200, "height": 100,
                } }),
            );
            let toast = &places(&toast, Mark::None, &displays, None).unwrap()[0];
            assert_eq!(toast.rect.bottom, turned.work.bottom, "{rotation:?}");
            assert_eq!((toast.rect.width(), toast.rect.height()), (200, 100));
        }
    }

    #[test]
    fn only_a_real_change_of_a_display_is_reported() {
        let before = [display("a", 0, 0, 1920, 1080, 96)];
        let with = |change: fn(&mut Display)| {
            let mut after = before.clone();
            change(&mut after[0]);
            changed(&before, &after)
        };
        assert!(!with(|_| {}));
        // Another program's bar.
        assert!(!with(|display| display.work.top = 40));
        assert!(with(|display| display.dpi = 144));
        assert!(with(|display| display.rotation = DisplayRotation::Deg180));
        assert!(with(|display| display.rect.right = 1280));
        assert!(with(|display| display.id = "b".to_owned()));
        // The order in which Windows lists them says nothing.
        let (a, b) = (before[0].clone(), display("b", 1920, 0, 800, 600, 96));
        assert!(!changed(&[a.clone(), b.clone()], &[b, a]));
        let told = topology(&before);
        assert_eq!(told.primary.as_deref(), Some("a"));
        assert_eq!(told.displays[0].work_area.height, 1040);
    }

    #[test]
    fn what_could_pass_for_a_system_prompt_is_marked() {
        use SurfaceLayer::{AboveWindows, WithWindows};
        let launcher = surface(
            "launcher",
            json!({ "entry": "index.html", "placement": { "width": 560, "height": 420 } }),
        );
        for (definition, layer, bundled, mark) in [
            (&popup(), AboveWindows, false, Mark::Bottom),
            (&popup(), AboveWindows, true, Mark::Bottom),
            // It takes the keyboard.
            (&launcher, WithWindows, false, Mark::Bottom),
            (&panel("primary"), WithWindows, false, Mark::None),
            (&panel("primary"), AboveWindows, false, Mark::End),
            (&panel("primary"), AboveWindows, true, Mark::None),
        ] {
            assert_eq!(Mark::of(definition, layer, bundled), mark, "{definition:?}");
        }
        let bar = display("a", 0, 0, 1920, 1080, 144);
        let (page, mark) = Mark::End.split(&bar, 1920, 60);
        assert_eq!((page.right, mark.unwrap().left), (1920 - 144, 1920 - 144));
        // A window smaller than its mark is all mark.
        let (page, _) = Mark::Bottom.split(&bar, 100, 10);
        assert_eq!(page.height(), 0);
    }
}
