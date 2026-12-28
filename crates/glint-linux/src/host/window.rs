//! One GTK window of a surface on one display.

use std::rc::Rc;

use gdk4_x11::{X11Display, X11Surface};
use glint_platform::CapabilityError;
use glint_surfaces::{
    Anchor, BackendError, BackendErrorKind, DismissTrigger, DisplayGeometry, DisplayRotation,
    DisplayTopology, FocusPolicy, LayoutRequest, LogicalPoint, LogicalRect, MonitorTarget,
    PhysicalInsets, PhysicalRect, PlacementKind, ResolvedPlacement, SurfaceContent,
    SurfaceDefinition, SurfaceLayer, SurfacePlacement,
};
use gtk4::{cairo, gdk, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

use super::{HostMode, HostPlan, backend_error};
use crate::x11;

/// Height of Glint's mark above a page, in logical pixels.
const MARK_HEIGHT: i32 = 22;
/// The longest mark beside a page, in characters.
const MARK_LENGTH: i32 = 40;

const STYLE: &str = "
window.glint-surface { background: transparent; }
.glint-mark { background: #141518; color: #c8ccd2; font-size: 12px; padding: 0 10px; }
";

/// A display as GTK reports it.
#[derive(Clone)]
pub(super) struct Display {
    /// Its connector, for example `DP-1`.
    pub(super) key: String,
    monitor: gdk::Monitor,
}

impl Display {
    /// Physical pixels per logical pixel.
    pub(super) fn scale(&self) -> f64 {
        self.monitor.scale()
    }

    fn geometry(&self) -> DisplayGeometry {
        let area = self.monitor.geometry();
        let scale = self.scale();
        // GTK's geometry is logical and rotated already.
        let pixels = |logical: i32| (f64::from(logical.max(1)) * scale).round() as u32;
        let size = (pixels(area.width()), pixels(area.height()));
        DisplayGeometry {
            id: self.key.clone(),
            logical_origin: LogicalPoint {
                x: f64::from(area.x()),
                y: f64::from(area.y()),
            },
            native_size: size,
            scale,
            rotation: DisplayRotation::Deg0,
            // The compositor or window manager keeps surfaces off each other.
            work_area: PhysicalRect {
                x: 0,
                y: 0,
                width: size.0,
                height: size.1,
            },
            safe_insets: PhysicalInsets::default(),
            reservation_insets: PhysicalInsets::default(),
        }
    }
}

/// The connected displays, and the key of the first one: the primary display on
/// X11, and on Wayland, which has none, the first that the compositor lists.
pub(super) fn displays() -> (Vec<Display>, Option<String>) {
    let Some(display) = gdk::Display::default() else {
        return (Vec::new(), None);
    };
    let displays: Vec<Display> = display
        .monitors()
        .iter::<gdk::Monitor>()
        .flatten()
        .filter(gdk::Monitor::is_valid)
        .enumerate()
        .map(|(number, monitor)| Display {
            key: monitor
                .connector()
                .map_or_else(|| format!("display-{number}"), String::from),
            monitor,
        })
        .collect();
    let primary = display
        .downcast_ref::<X11Display>()
        .map(X11Display::primary_monitor)
        .and_then(|primary| displays.iter().find(|display| display.monitor == primary))
        .or(displays.first())
        .map(|display| display.key.clone());
    (displays, primary)
}

/// The [`displays`] as the layout wants them.
pub(super) fn topology((displays, primary): &(Vec<Display>, Option<String>)) -> DisplayTopology {
    DisplayTopology {
        displays: displays.iter().map(Display::geometry).collect(),
        primary: primary.clone(),
        active: None,
    }
}

/// Where a surface goes: one place for each display it is shown on.
pub(super) fn places(
    definition: &SurfaceDefinition,
    connected: &(Vec<Display>, Option<String>),
) -> Result<Vec<(Display, ResolvedPlacement)>, BackendError> {
    let displays = &connected.0;
    let request = LayoutRequest::new(&definition.placement);
    let places = SurfacePlacement::resolve(&topology(connected), &request)
        .map_err(|error| BackendError::new(error.kind(), error.to_string()))?;
    Ok(places
        .into_iter()
        .filter_map(|place| {
            let display = displays.iter().find(|one| one.key == place.display_id)?;
            Some((display.clone(), place))
        })
        .collect())
}

/// What a window tells its owner.
pub(super) trait WindowEvents {
    /// The user wants it to go away.
    fn dismissed(&self);
}

/// Puts `content` into a new, hidden window.
pub(super) fn build(
    plan: &HostPlan,
    definition: &SurfaceDefinition,
    layer: SurfaceLayer,
    content: &SurfaceContent,
    (display, place): &(Display, ResolvedPlacement),
    page: &impl IsA<gtk4::Widget>,
    events: &Rc<impl WindowEvents + 'static>,
) -> gtk4::Window {
    let window = gtk4::Window::new();
    window.add_css_class("glint-surface");
    window.set_title(Some(&format!(
        "Glint: {} ({})",
        definition.id, content.name
    )));
    window.set_decorated(plan.mode() == HostMode::Window);
    let size = |length: f64| length.round() as i32;
    let (width, height) = (size(place.bounds.width), size(place.bounds.height));
    if plan.mode() == HostMode::Window {
        // The title bar and the text above the page come on top.
        page.set_size_request(-1, height);
        window.set_default_size(width, -1);
    } else {
        window.set_default_size(width, height);
    }
    window.set_child(Some(&marked(plan, definition, layer, content, page)));

    if plan.mode() == HostMode::LayerShell {
        attach(&window, definition, layer, place, (width, height));
        // The compositor knows the active display; Glint does not.
        if definition.placement.monitor != MonitorTarget::Active {
            window.set_monitor(Some(&display.monitor));
        }
    }

    if definition
        .behavior
        .dismiss_on
        .contains(&DismissTrigger::Escape)
    {
        let keys = gtk4::EventControllerKey::new();
        // Before the page gets it, so that a page cannot keep it.
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let on_key = events.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                on_key.dismissed();
            }
            glib::Propagation::Proceed
        });
        window.add_controller(keys);
    }
    // Only an ordinary window has a close button.
    let on_close = events.clone();
    window.connect_close_request(move |_| {
        on_close.dismissed();
        glib::Propagation::Stop
    });
    if definition.behavior.click_through {
        window.connect_realize(|window| {
            if let Some(surface) = window.surface() {
                surface.set_input_region(Some(&cairo::Region::create()));
            }
        });
    }
    window
}

/// Has `window` dismissed by a click beside it, if `definition` says so. A layer
/// surface needs a window for that, which is transparent, lies below it on the
/// whole display and has to be shown before it.
pub(super) fn on_outside_click(
    plan: &HostPlan,
    definition: &SurfaceDefinition,
    window: &gtk4::Window,
    (display, _): &(Display, ResolvedPlacement),
    events: &Rc<impl WindowEvents + 'static>,
) -> Option<gtk4::Window> {
    if !definition
        .behavior
        .dismiss_on
        .contains(&DismissTrigger::OutsideClick)
    {
        return None;
    }
    let events = events.clone();
    if plan.mode() != HostMode::LayerShell {
        // The click gives the keyboard to another window.
        window.connect_is_active_notify(move |window| {
            if !window.is_active() && window.is_visible() {
                events.dismissed();
            }
        });
        return None;
    }
    let backdrop = gtk4::Window::new();
    backdrop.add_css_class("glint-surface");
    backdrop.init_layer_shell();
    backdrop.set_namespace(Some("glint-backdrop"));
    backdrop.set_layer(window.layer());
    backdrop.set_monitor(Some(&display.monitor));
    backdrop.set_exclusive_zone(-1);
    for edge in [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom] {
        backdrop.set_anchor(edge, true);
    }
    let click = gtk4::GestureClick::new();
    click.set_button(0);
    click.connect_pressed(move |_, _, _, _| events.dismissed());
    backdrop.add_controller(click);
    Some(backdrop)
}

/// The X11 edge of an `edge` surface.
fn edge(anchor: Option<Anchor>) -> x11::Edge {
    match anchor {
        Some(Anchor::Left) => x11::Edge::Left,
        Some(Anchor::Right) => x11::Edge::Right,
        Some(Anchor::Top) => x11::Edge::Top,
        _ => x11::Edge::Bottom,
    }
}

/// Gives pages a font resolution if the desktop names none. WebKitGTK then takes
/// the one of the display, once something about the displays has changed, and
/// zooms every page by it: endlessly on a display that reports no size in
/// millimetres, as virtual ones and some projectors do.
pub(super) fn settle_font_resolution() {
    const PER_INCH: i32 = 96 * 1024;
    if let Some(settings) = gtk4::Settings::default()
        && settings.gtk_xft_dpi() <= 0
    {
        settings.set_gtk_xft_dpi(PER_INCH);
    }
}

/// Loads the style of Glint's mark. Theme code has no part in it.
pub(super) fn load_style() {
    if let Some(display) = gdk::Display::default() {
        let style = gtk4::CssProvider::new();
        style.load_from_string(STYLE);
        gtk4::style_context_add_provider_for_display(
            &display,
            &style,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

/// `page` with Glint's mark beside it where the rules ask for one (SEC-003): on
/// a surface that stays above others or takes the keyboard, except for the
/// panels of Glint's own default theme. An ordinary window that stands in for a
/// panel says why it is one.
fn marked(
    plan: &HostPlan,
    definition: &SurfaceDefinition,
    layer: SurfaceLayer,
    content: &SurfaceContent,
    page: &impl IsA<gtk4::Widget>,
) -> gtk4::Widget {
    let own_bar = content.is_bundled() && definition.placement.kind == PlacementKind::Edge;
    let needed = !own_bar
        && (layer == SurfaceLayer::AboveWindows
            || definition.behavior.focus == FocusPolicy::Exclusive);
    if !needed && plan.limit().is_none() {
        return page.clone().upcast();
    }
    // Beside a panel at the top or bottom, which has no height to spare.
    let beside = definition.placement.kind == PlacementKind::Edge
        && matches!(
            definition.placement.anchor,
            Some(Anchor::Top | Anchor::Bottom)
        );
    let mut text = format!("Glint \u{b7} {}", content.name);
    if let Some(limit) = plan.limit() {
        text = format!("{text}. {}", limit.message());
    }
    let mark = gtk4::Label::new(Some(&text));
    mark.add_css_class("glint-mark");
    mark.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    mark.set_xalign(0.0);
    let rows = if beside && plan.limit().is_none() {
        mark.set_max_width_chars(MARK_LENGTH);
        gtk4::Box::new(gtk4::Orientation::Horizontal, 0)
    } else {
        mark.set_tooltip_text(Some(&text));
        mark.set_size_request(-1, MARK_HEIGHT);
        gtk4::Box::new(gtk4::Orientation::Vertical, 0)
    };
    rows.append(&mark);
    page.set_hexpand(true);
    page.set_vexpand(true);
    rows.append(page);
    rows.upcast()
}

/// Makes `window` a layer surface.
fn attach(
    window: &gtk4::Window,
    definition: &SurfaceDefinition,
    layer: SurfaceLayer,
    place: &ResolvedPlacement,
    (width, height): (i32, i32),
) {
    window.init_layer_shell();
    window.set_namespace(Some("glint"));
    window.set_layer(match layer {
        SurfaceLayer::BelowWindows => Layer::Background,
        SurfaceLayer::WithWindows => Layer::Bottom,
        // Never `Overlay`, which covers full-screen applications too.
        SurfaceLayer::AboveWindows => Layer::Top,
    });
    window.set_keyboard_mode(match definition.behavior.focus {
        FocusPolicy::OnDemand => KeyboardMode::OnDemand,
        FocusPolicy::Exclusive => KeyboardMode::Exclusive,
        _ => KeyboardMode::None,
    });
    let anchor = definition.placement.anchor;
    let edges: &[Edge] = match (definition.placement.kind, anchor) {
        (PlacementKind::Desktop, _) => &[Edge::Left, Edge::Right, Edge::Top, Edge::Bottom],
        (PlacementKind::Edge, Some(Anchor::Top)) => &[Edge::Left, Edge::Right, Edge::Top],
        (PlacementKind::Edge, Some(Anchor::Bottom)) => &[Edge::Left, Edge::Right, Edge::Bottom],
        (PlacementKind::Edge, Some(Anchor::Left)) => &[Edge::Left, Edge::Top, Edge::Bottom],
        (PlacementKind::Edge, Some(Anchor::Right)) => &[Edge::Right, Edge::Top, Edge::Bottom],
        (_, Some(Anchor::TopLeft)) => &[Edge::Top, Edge::Left],
        (_, Some(Anchor::Top)) => &[Edge::Top],
        (_, Some(Anchor::TopRight)) => &[Edge::Top, Edge::Right],
        (_, Some(Anchor::Left)) => &[Edge::Left],
        (_, Some(Anchor::Right)) => &[Edge::Right],
        (_, Some(Anchor::BottomLeft)) => &[Edge::Bottom, Edge::Left],
        (_, Some(Anchor::Bottom)) => &[Edge::Bottom],
        (_, Some(Anchor::BottomRight)) => &[Edge::Bottom, Edge::Right],
        // In the middle.
        _ => &[],
    };
    for edge in edges {
        window.set_anchor(*edge, true);
        window.set_margin(*edge, margin(*edge, place));
    }
    match definition.placement.kind {
        // The whole display, whatever others reserve.
        PlacementKind::Desktop => window.set_exclusive_zone(-1),
        PlacementKind::Edge if definition.behavior.reserve_work_area => {
            window.auto_exclusive_zone_enable();
        }
        _ => window.set_exclusive_zone(0),
    }
    // The compositor sets the length along an edge the surface spans.
    let spans = |a: Edge, b: Edge| edges.contains(&a) && edges.contains(&b);
    window.set_default_size(
        if spans(Edge::Left, Edge::Right) {
            -1
        } else {
            width
        },
        if spans(Edge::Top, Edge::Bottom) {
            -1
        } else {
            height
        },
    );
    if let Some(child) = window.child() {
        child.set_size_request(
            if spans(Edge::Left, Edge::Right) {
                -1
            } else {
                width
            },
            if spans(Edge::Top, Edge::Bottom) {
                -1
            } else {
                height
            },
        );
    }
}

/// The gap that the layout left between the surface and `edge`.
fn margin(edge: Edge, place: &ResolvedPlacement) -> i32 {
    let (all, own): (LogicalRect, LogicalRect) = (place.display_bounds, place.bounds);
    let gap = match edge {
        Edge::Left => own.x - all.x,
        Edge::Top => own.y - all.y,
        Edge::Right => (all.x + all.width) - (own.x + own.width),
        _ => (all.y + all.height) - (own.y + own.height),
    };
    gap.round().max(0.0) as i32
}

/// How a window came up.
pub(super) struct Shown {
    /// It keeps other windows off its edge.
    pub(super) reserves: bool,
    /// Its number, if it is an X11 dock.
    pub(super) dock: Option<u32>,
}

/// Where X11 has a logical `area`.
fn pixels(area: LogicalRect, scale: f64) -> x11::Rect {
    x11::Rect {
        x: (area.x * scale).round() as i32,
        y: (area.y * scale).round() as i32,
        width: (area.width * scale).round() as u32,
        height: (area.height * scale).round() as u32,
    }
}

/// Whether a dock of another program is where a window of `definition` would be.
/// `own` are the docks this process has had.
pub(super) fn is_edge_taken(
    desktop: &x11::Desktop,
    definition: &SurfaceDefinition,
    own: &[u32],
) -> Result<bool, BackendError> {
    let edge = edge(definition.placement.anchor);
    for (display, place) in places(definition, &displays())? {
        let area = pixels(place.bounds, f64::from(display.monitor.scale_factor()));
        if desktop.is_edge_taken(edge, area, own).map_err(refused)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Shows `window`.
pub(super) fn show(
    plan: &HostPlan,
    desktop: Option<&x11::Desktop>,
    window: &gtk4::Window,
    definition: &SurfaceDefinition,
    layer: SurfaceLayer,
    place: &ResolvedPlacement,
    displays: &[Display],
) -> Result<Shown, BackendError> {
    let reserve = definition.behavior.reserve_work_area
        && definition.placement.kind == PlacementKind::Edge
        && plan.reserves_work_area();
    let Some(desktop) = desktop else {
        window.present();
        return Ok(Shown {
            reserves: reserve,
            dock: None,
        });
    };
    // Window managers read what a window is when it is first shown.
    WidgetExt::realize(window);
    let surface = window
        .surface()
        .and_then(|surface| surface.downcast::<X11Surface>().ok())
        .ok_or_else(|| failed("the window has no X11 surface"))?;
    let pixels = |area| pixels(area, f64::from(surface.scale_factor()));
    let id = u32::try_from(surface.xid()).map_err(|_| failed("not an X11 window"))?;
    let area = pixels(place.bounds);
    let role = match definition.placement.kind {
        PlacementKind::Edge => x11::Role::Dock,
        PlacementKind::Desktop => x11::Role::Desktop,
        _ => x11::Role::Utility,
    };
    desktop.describe(id, role).map_err(refused)?;
    let honoured = reserve && desktop.reserves_work_area().map_err(refused)?;
    let strut = honoured.then(|| {
        let displays: Vec<x11::Rect> = displays
            .iter()
            .map(|display| {
                let area = display.monitor.geometry();
                pixels(LogicalRect {
                    x: f64::from(area.x()),
                    y: f64::from(area.y()),
                    width: f64::from(area.width()),
                    height: f64::from(area.height()),
                })
            })
            .collect();
        desktop.strut(edge(definition.placement.anchor), area, &displays)
    });
    let strut = strut.transpose().map_err(refused)?.flatten();
    desktop.reserve(id, strut).map_err(refused)?;
    if matches!(
        definition.behavior.focus,
        FocusPolicy::None | FocusPolicy::NonActivating
    ) {
        // "Do not give this window the keyboard when it appears".
        surface.set_user_time(0);
    }
    window.present();
    // The window manager has to know it before the next requests arrive, which
    // take another connection.
    surface.display().sync();
    let placed = desktop.place(
        id,
        area,
        match layer {
            SurfaceLayer::AboveWindows => x11::Level::Above,
            // Window managers keep a dock on top unless it asks for less.
            SurfaceLayer::WithWindows if role != x11::Role::Dock => x11::Level::Normal,
            _ => x11::Level::Below,
        },
    );
    placed.map_err(refused)?;
    Ok(Shown {
        reserves: strut.is_some(),
        dock: (role == x11::Role::Dock).then_some(id),
    })
}

fn failed(message: &str) -> BackendError {
    BackendError::new(BackendErrorKind::Failure, message)
}

#[expect(clippy::needless_pass_by_value, reason = "for map_err")]
fn refused(error: CapabilityError) -> BackendError {
    backend_error(&error)
}
