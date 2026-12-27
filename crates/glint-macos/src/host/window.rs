//! One AppKit panel of a surface on one display.

use std::cell::Cell;
use std::rc::Rc;

use glint_surfaces::{
    Anchor, DismissTrigger, DisplayGeometry, DisplayRotation, DisplayTopology, FocusPolicy,
    LogicalPoint, LogicalRect, PhysicalInsets, PhysicalRect, PlacementKind, SurfaceContent,
    SurfaceDefinition, SurfaceLayer,
};
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSEvent, NSEventType,
    NSFloatingWindowLevel, NSFont, NSLineBreakMode, NSNormalWindowLevel, NSPanel, NSResponder,
    NSScreen, NSTextField, NSView, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_graphics::{CGWindowLevelForKey, CGWindowLevelKey};
use objc2_foundation::{NSNumber, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, ns_string};

/// Height of Glint's mark above a page.
const MARK_HEIGHT: f64 = 22.0;
/// The widest mark beside a page.
const MARK_WIDTH: f64 = 200.0;
/// The key code of Escape on every keyboard.
const ESCAPE: u16 = 53;

/// Above the wallpaper, below the desktop's icons, which are 20 levels up.
fn desktop_level() -> isize {
    CGWindowLevelForKey(CGWindowLevelKey::DesktopWindowLevelKey) as isize + 1
}

/// What a window tells its owner.
pub(super) trait WindowEvents {
    /// The user wants it to go away.
    fn dismissed(&self);
}

/// A display as AppKit reports it.
#[derive(Clone)]
pub(super) struct Display {
    /// `display-` and the system's number for it.
    pub(super) key: String,
    screen: Retained<NSScreen>,
    /// Height of the primary display, from whose lower left corner AppKit counts
    /// upwards.
    primary_height: f64,
}

impl Display {
    /// Physical pixels per point.
    pub(super) fn scale(&self) -> f64 {
        self.screen.backingScaleFactor()
    }

    fn geometry(&self) -> DisplayGeometry {
        let (all, free) = (self.screen.frame(), self.screen.visibleFrame());
        let safe = self.screen.safeAreaInsets();
        let scale = self.scale();
        let pixels = |points: f64| (points.max(0.0) * scale).round() as u32;
        let size = (pixels(all.size.width), pixels(all.size.height));
        let top = |area: NSRect| area.origin.y + area.size.height;
        DisplayGeometry {
            id: self.key.clone(),
            logical_origin: LogicalPoint {
                x: all.origin.x,
                y: self.primary_height - top(all),
            },
            native_size: size,
            scale,
            rotation: DisplayRotation::Deg0,
            // Without the menu bar and the Dock.
            work_area: PhysicalRect {
                x: pixels(free.origin.x - all.origin.x),
                y: pixels(top(all) - top(free)),
                width: pixels(free.size.width),
                height: pixels(free.size.height),
            },
            safe_insets: PhysicalInsets {
                top: pixels(safe.top),
                right: pixels(safe.right),
                bottom: pixels(safe.bottom),
                left: pixels(safe.left),
            },
            reservation_insets: PhysicalInsets::default(),
        }
    }

    /// `area` as AppKit counts it.
    fn frame(&self, area: LogicalRect) -> NSRect {
        NSRect::new(
            NSPoint::new(area.x, self.primary_height - area.y - area.height),
            NSSize::new(area.width, area.height),
        )
    }
}

/// The connected displays. The first one is the primary display.
pub(super) fn displays(main_thread: MainThreadMarker) -> Vec<Display> {
    let screens = NSScreen::screens(main_thread);
    let primary_height = screens
        .firstObject()
        .map_or(0.0, |primary| primary.frame().size.height);
    screens
        .iter()
        .enumerate()
        .map(|(position, screen)| {
            let number = screen
                .deviceDescription()
                .objectForKey(ns_string!("NSScreenNumber"))
                .and_then(|number| number.downcast::<NSNumber>().ok())
                .map_or_else(|| position.to_string(), |number| number.to_string());
            Display {
                key: format!("display-{number}"),
                screen,
                primary_height,
            }
        })
        .collect()
}

/// The displays as the layout wants them.
pub(super) fn topology(displays: &[Display]) -> DisplayTopology {
    DisplayTopology {
        displays: displays.iter().map(Display::geometry).collect(),
        primary: displays.first().map(|display| display.key.clone()),
        active: None,
    }
}

pub(super) struct Behavior {
    takes_keyboard: bool,
    dismiss_on: Vec<DismissTrigger>,
    /// It is being hidden, which takes the keyboard from it as well.
    hiding: Cell<bool>,
    events: Rc<dyn WindowEvents>,
}

define_class!(
    // SAFETY: the overridden methods call the class above, and SurfacePanel has
    // no Drop.
    #[unsafe(super(NSPanel, NSWindow, NSResponder, objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Behavior]
    pub(super) struct SurfacePanel;

    unsafe impl NSObjectProtocol for SurfacePanel {}

    impl SurfacePanel {
        /// A window without a title bar has to say so itself.
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            self.ivars().takes_keyboard
        }

        /// Before the page gets the key, so that a page cannot keep it.
        #[unsafe(method(sendEvent:))]
        fn send_event(&self, event: &NSEvent) {
            if event.r#type() == NSEventType::KeyDown
                && event.keyCode() == ESCAPE
                && self.ivars().dismiss_on.contains(&DismissTrigger::Escape)
            {
                self.ivars().events.dismissed();
            }
            // SAFETY: the arguments of this call.
            unsafe { msg_send![super(self), sendEvent: event] }
        }

        /// A click beside it gives the keyboard to another window.
        #[unsafe(method(resignKeyWindow))]
        fn resign_key(&self) {
            let own = self.ivars();
            if !own.hiding.get() && own.dismiss_on.contains(&DismissTrigger::OutsideClick) {
                own.events.dismissed();
            }
            // SAFETY: takes no arguments.
            unsafe { msg_send![super(self), resignKeyWindow] }
        }
    }
);

impl SurfacePanel {
    /// A new, hidden window at `area` of `display` with `page` in it.
    pub(super) fn new(
        main_thread: MainThreadMarker,
        definition: &SurfaceDefinition,
        layer: SurfaceLayer,
        release: &SurfaceContent,
        (display, area): (&Display, LogicalRect),
        page: &NSView,
        events: Rc<dyn WindowEvents>,
    ) -> Retained<Self> {
        let behavior = &definition.behavior;
        let this = Self::alloc(main_thread).set_ivars(Behavior {
            takes_keyboard: matches!(
                behavior.focus,
                FocusPolicy::OnDemand | FocusPolicy::Exclusive
            ),
            dismiss_on: behavior.dismiss_on.clone(),
            hiding: Cell::new(false),
            events,
        });
        // SAFETY: the designated initializer with arguments of its types.
        let window: Retained<Self> = unsafe {
            msg_send![
                super(this),
                initWithContentRect: display.frame(area),
                // Takes the keyboard without activating Glint.
                styleMask: NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
                backing: NSBackingStoreType::Buffered,
                defer: false,
            ]
        };
        // SAFETY: it is owned here, so closing must not release it.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(&NSString::from_str(&format!(
            "Glint: {} ({})",
            definition.id, release.name
        )));
        window.setLevel(match layer {
            SurfaceLayer::BelowWindows => desktop_level(),
            SurfaceLayer::WithWindows => NSNormalWindowLevel,
            SurfaceLayer::AboveWindows => NSFloatingWindowLevel,
        });
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        window.setHidesOnDeactivate(false);
        // Its page decides what is behind it.
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setHasShadow(false);
        window.setIgnoresMouseEvents(behavior.click_through);
        // The default theme's own bars are Glint itself.
        let own_bar = release.is_bundled() && definition.placement.kind == PlacementKind::Edge;
        let marked = !own_bar
            && (layer == SurfaceLayer::AboveWindows || behavior.focus == FocusPolicy::Exclusive);
        window.setContentView(Some(&content(
            main_thread,
            definition,
            marked.then_some(release.name.as_str()),
            NSSize::new(area.width, area.height),
            page,
        )));
        window
    }

    /// Shows it. Glint does not become the active application by that.
    pub(super) fn present(&self, focus: FocusPolicy) {
        self.ivars().hiding.set(false);
        if focus == FocusPolicy::Exclusive {
            self.makeKeyAndOrderFront(None);
        }
        self.orderFrontRegardless();
    }

    pub(super) fn withdraw(&self) {
        self.ivars().hiding.set(true);
        self.orderOut(None);
    }
}

/// `page`, with Glint's mark beside it where the rules ask for one (SEC-003).
/// Theme code has no part in the mark.
fn content(
    main_thread: MainThreadMarker,
    definition: &SurfaceDefinition,
    theme: Option<&str>,
    size: NSSize,
    page: &NSView,
) -> Retained<NSView> {
    let all = NSRect::new(NSPoint::new(0.0, 0.0), size);
    let frame = NSView::initWithFrame(NSView::alloc(main_thread), all);
    let mut rest = all;
    if let Some(theme) = theme {
        let mark = NSTextField::labelWithString(
            &NSString::from_str(&format!(" Glint \u{b7} {theme}")),
            main_thread,
        );
        let color = |level: (f64, f64, f64)| {
            NSColor::colorWithSRGBRed_green_blue_alpha(level.0, level.1, level.2, 1.0)
        };
        mark.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        mark.setTextColor(Some(&color((0.784, 0.8, 0.824))));
        mark.setBackgroundColor(Some(&color((0.078, 0.082, 0.094))));
        mark.setDrawsBackground(true);
        mark.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        // Beside a panel at the top or bottom, which has no height to spare.
        let beside = definition.placement.kind == PlacementKind::Edge
            && matches!(
                definition.placement.anchor,
                Some(Anchor::Top | Anchor::Bottom)
            );
        let field = if beside {
            let width = (mark.intrinsicContentSize().width + 12.0).min(MARK_WIDTH);
            rest.origin.x = width;
            rest.size.width = (size.width - width).max(1.0);
            NSRect::new(all.origin, NSSize::new(width, size.height))
        } else {
            rest.size.height = (size.height - MARK_HEIGHT).max(1.0);
            NSRect::new(
                NSPoint::new(0.0, rest.size.height),
                NSSize::new(size.width, MARK_HEIGHT),
            )
        };
        mark.setFrame(field);
        frame.addSubview(&mark);
    }
    page.setFrame(rest);
    page.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    frame.addSubview(page);
    frame
}
