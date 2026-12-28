//! The thread that owns every window (WIN-003, WIN-004, WIN-005, WIN-008).
//!
//! All state is behind `Cell` and `RefCell`, and no borrow is held over a call
//! that may send a message to one of these windows: Windows calls the window
//! procedures from inside such calls.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::ffi::c_void;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};

use glint_renderer::{AssetOrigin, RendererPolicy};
use glint_schema::{Platform, Rgba};
use glint_surfaces::{
    BackendError, BackendErrorKind, Bounds, DesktopContext, DismissTrigger, FocusPolicy,
    FullscreenApp, PlacementKind, RenderContext, SurfaceContent, SurfaceDefinition, SurfaceEvent,
    SurfaceLayer,
};
use windows::Win32::Foundation::{COLORREF, CloseHandle, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::Shell::{
    ABM_ACTIVATE, ABM_WINDOWPOSCHANGED, ABN_FULLSCREENAPP, ABN_POSCHANGED,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EVENT_SYSTEM_FOREGROUND,
    GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, HWND_TOP, HWND_TOPMOST, IDC_ARROW,
    KillTimer, LWA_ALPHA, LoadCursorW, MA_NOACTIVATE, MSG, PostMessageW, PostQuitMessage,
    RegisterClassExW, RegisterWindowMessageW, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SetForegroundWindow, SetLayeredWindowAttributes, SetTimer,
    SetWindowPos, ShowWindow, TranslateMessage, WA_INACTIVE, WINDOW_EX_STYLE,
    WINEVENT_OUTOFCONTEXT, WM_ACTIVATE, WM_APP, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_MOUSEACTIVATE, WM_PAINT, WM_SETFOCUS,
    WM_SETTINGCHANGE, WM_TIMER, WM_WINDOWPOSCHANGED, WM_WTSSESSION_CHANGE, WNDCLASSEXW,
    WS_CLIPCHILDREN, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use super::appbar::{self, WM_APPBAR};
use super::page::{self, EngineState, View};
use super::{monitors, paint};
use crate::displays::{Display, Mark, Place, changed, places, topology};

/// Work from the core's thread, or left for later by this one.
const WM_WORK: u32 = WM_APP + 2;
const TIMER_REFRESH: usize = 1;
const TIMER_AUTO_HIDE: usize = 2;
/// Windows reports one change of the displays in several messages.
const SETTLE_MS: u32 = 100;

pub(super) const SURFACE_CLASS: PCWSTR = w!("GlintSurface");
pub(super) const HUB_CLASS: PCWSTR = w!("GlintHost");

/// What happened and, for a message of a page, its window's [`Window::waiting`].
pub(super) type Report = (SurfaceEvent, Option<Arc<()>>);

/// Texts of one page that wait for the core. The bridge takes 240 at once.
const MAX_WAITING: usize = 256;

pub(super) type Work = Box<dyn FnOnce(&Rc<Ui>) + Send>;

/// Work of the window thread for itself.
type Later = Box<dyn FnOnce(&Rc<Ui>)>;

thread_local! {
    static UI: RefCell<Option<Rc<Ui>>> = const { RefCell::new(None) };
}

fn ui() -> Option<Rc<Ui>> {
    UI.with(|ui| ui.try_borrow().ok().and_then(|ui| ui.clone()))
}

/// Everything the thread has.
pub(super) struct Ui {
    /// A window that is never shown. It hears what Windows and Explorer tell
    /// everybody, and owns the others.
    hub: HWND,
    instance: HINSTANCE,
    /// Where the engine keeps its files.
    pub(super) data: PathBuf,
    pub(super) engine: RefCell<EngineState>,
    events: Sender<Report>,
    work: Receiver<Work>,
    later: RefCell<VecDeque<Later>>,
    surfaces: RefCell<BTreeMap<String, Rc<Surface>>>,
    displays: RefCell<Vec<Display>>,
    desktop: RefCell<DesktopContext>,
    /// Explorer's word for "I have started".
    taskbar_created: u32,
    /// The window in front before one of ours that may not be there came.
    front: Cell<HWND>,
}

struct Surface {
    definition: SurfaceDefinition,
    layer: SurfaceLayer,
    content: Arc<SurfaceContent>,
    mark: Mark,
    shown: Cell<bool>,
    /// One, or one per display.
    windows: RefCell<BTreeMap<String, Rc<Window>>>,
}

/// One window with one page.
pub(super) struct Window {
    pub(super) handle: HWND,
    /// Its name in events.
    pub(super) page: String,
    pub(super) policy: Rc<RefCell<RendererPolicy>>,
    pub(super) view: RefCell<View>,
    /// The document to load next.
    pub(super) url: RefCell<String>,
    /// The host script for it, until it is given to the engine.
    pub(super) script: RefCell<Option<String>>,
    /// The next navigation is the host's own.
    pub(super) expected: Cell<bool>,
    /// The color behind the page.
    pub(super) ground: (u8, u8, u8),
    surface: Weak<Surface>,
    events: Sender<Report>,
    /// Shared with each of the page's messages that the core has not taken.
    waiting: Arc<()>,
    place: RefCell<Place>,
    /// Explorer has given it the edge where it is.
    seated: Cell<bool>,
    context: RefCell<Option<RenderContext>>,
}

fn failure(what: &str, error: &windows::core::Error) -> BackendError {
    BackendError::new(BackendErrorKind::Failure, format!("{what}: {error}"))
}

fn unknown(id: &str) -> BackendError {
    BackendError::new(
        BackendErrorKind::Failure,
        format!("surface {id:?} is not allocated"),
    )
}

/// Runs until [`Ui::close`]. Tells the window to [`wake`] through `ready`.
pub(super) fn run(
    data: PathBuf,
    work: Receiver<Work>,
    events: Sender<Report>,
    ready: &Sender<Result<isize, BackendError>>,
) {
    /// Also when something here panics.
    struct Release;
    impl Drop for Release {
        fn drop(&mut self) {
            appbar::release_all();
        }
    }
    let _release = Release;
    // SAFETY: only this process and thread; both fail when it is set already.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // WebView2 needs an apartment with a message loop. It ends with the thread.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let ui = match Ui::open(data, work, events) {
        Ok(ui) => ui,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    UI.set(Some(ui.clone()));
    // SAFETY: the callback is a plain function of this process, called on this
    // thread through its message loop.
    let foreground = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(foreground_changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    // Explorer tells its bars about full-screen applications. The hub is one that
    // asks for no edge.
    appbar::register(ui.hub);
    let _ = ready.send(Ok(ui.hub.0 as isize));
    drop(ui);

    let mut message = MSG::default();
    // SAFETY: a valid out-pointer; 0 is WM_QUIT and -1 an error.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        // SAFETY: the message that was just received.
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    // SAFETY: the hook of this thread.
    let _ = unsafe { UnhookWinEvent(foreground) };
    UI.set(None);
}

/// Has the thread do the work that waits for it.
pub(super) fn wake(hub: isize) {
    // SAFETY: a posted message without pointers; it fails when the window is gone.
    let _ = unsafe {
        PostMessageW(
            Some(HWND(hub as *mut c_void)),
            WM_WORK,
            WPARAM(0),
            LPARAM(0),
        )
    };
}

impl Ui {
    fn open(
        data: PathBuf,
        work: Receiver<Work>,
        events: Sender<Report>,
    ) -> Result<Rc<Self>, BackendError> {
        // SAFETY: the handle of this program, and a cursor of the system.
        let (instance, cursor) = unsafe {
            (
                GetModuleHandleW(None).map_err(|error| failure("no module", &error))?,
                LoadCursorW(None, IDC_ARROW).map_err(|error| failure("no cursor", &error))?,
            )
        };
        let instance = HINSTANCE(instance.0);
        for (name, procedure) in [
            (
                HUB_CLASS,
                hub_procedure as unsafe extern "system" fn(_, _, _, _) -> _,
            ),
            (SURFACE_CLASS, surface_procedure),
        ] {
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                hCursor: cursor,
                lpszClassName: name,
                ..Default::default()
            };
            // It fails when an earlier host of this process registered it; when
            // it is really missing, no window can be created below.
            // SAFETY: a complete structure; the names are static.
            unsafe { RegisterClassExW(&class) };
        }
        // SAFETY: a window of the class above, on this thread. It has to be a
        // top-level window, since Windows sends broadcasts to no other.
        let hub = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                HUB_CLASS,
                w!("Glint"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )
        }
        .map_err(|error| failure("no window can be created", &error))?;
        // SAFETY: the window of this thread, and a static text.
        let taskbar_created = unsafe {
            // Without it a locked session is not noticed; Windows hides every
            // window then anyway.
            let _ = WTSRegisterSessionNotification(hub, NOTIFY_FOR_THIS_SESSION);
            RegisterWindowMessageW(w!("TaskbarCreated"))
        };
        Ok(Rc::new(Self {
            hub,
            instance,
            data,
            engine: RefCell::default(),
            events,
            work,
            later: RefCell::default(),
            surfaces: RefCell::default(),
            displays: RefCell::new(monitors::connected()),
            desktop: RefCell::default(),
            taskbar_created,
            front: Cell::new(HWND::default()),
        }))
    }

    /// Runs `work` once the current message is done.
    pub(super) fn later(&self, work: impl FnOnce(&Rc<Self>) + 'static) {
        self.later.borrow_mut().push_back(Box::new(work));
        wake(self.hub.0 as isize);
    }

    fn work(self: &Rc<Self>) {
        loop {
            let left = self.later.borrow_mut().pop_front();
            if let Some(work) = left {
                work(self);
                continue;
            }
            let Ok(work) = self.work.try_recv() else {
                return;
            };
            work(self);
        }
    }

    fn surface(&self, key: &str) -> Result<Rc<Surface>, BackendError> {
        self.surfaces
            .borrow()
            .get(key)
            .cloned()
            .ok_or_else(|| unknown(key))
    }

    fn all(&self) -> Vec<Rc<Surface>> {
        self.surfaces.borrow().values().cloned().collect()
    }

    fn window(&self, handle: HWND) -> Option<Rc<Window>> {
        self.all()
            .iter()
            .flat_map(|surface| surface.all())
            .find(|window| window.handle == handle)
    }

    fn page(&self, page: &str) -> Option<Rc<Window>> {
        self.all()
            .iter()
            .flat_map(|surface| surface.all())
            .find(|window| window.page == page)
    }

    /// Opens the hidden windows of a surface and asks for their documents.
    pub(super) fn create(
        self: &Rc<Self>,
        definition: SurfaceDefinition,
        layer: SurfaceLayer,
        content: Arc<SurfaceContent>,
    ) -> Result<(), BackendError> {
        let key = definition.id.clone();
        if self.surfaces.borrow().contains_key(&key) {
            return Err(BackendError::new(
                BackendErrorKind::Failure,
                format!("surface {key:?} is already allocated"),
            ));
        }
        let surface = Rc::new(Surface {
            mark: Mark::of(&definition, layer, content.is_bundled()),
            definition,
            layer,
            content,
            shown: Cell::new(false),
            windows: RefCell::default(),
        });
        if let Err(error) = self.arrange(&key, &surface) {
            for window in surface.windows.take().into_values() {
                window.close();
            }
            return Err(error);
        }
        self.surfaces.borrow_mut().insert(key, surface);
        Ok(())
    }

    /// Shows a surface; whether it holds its edge now.
    pub(super) fn show(self: &Rc<Self>, key: &str) -> Result<bool, BackendError> {
        let surface = self.surface(key)?;
        surface.shown.set(true);
        if surface.definition.behavior.reserve_work_area {
            for window in surface.all() {
                window.reserve();
            }
        }
        self.arrange(key, &surface)?;
        let mut reserved = false;
        for window in surface.all() {
            window.reveal(&surface);
            reserved |= appbar::is_registered(window.handle);
        }
        Ok(reserved)
    }

    pub(super) fn hide(&self, key: &str) -> Result<(), BackendError> {
        let surface = self.surface(key)?;
        surface.shown.set(false);
        for window in surface.all() {
            window.conceal();
        }
        Ok(())
    }

    pub(super) fn destroy(&self, key: &str) -> Result<(), BackendError> {
        let surface = self.surface(key)?;
        surface.shown.set(false);
        for window in surface.windows.take().into_values() {
            window.close();
        }
        self.surfaces.borrow_mut().remove(key);
        Ok(())
    }

    pub(super) fn load(self: &Rc<Self>, page: &str, script: String) -> Result<(), BackendError> {
        let window = self.page(page).ok_or_else(|| unknown(page))?;
        window.script.replace(Some(script));
        page::load(self, &window);
        Ok(())
    }

    pub(super) fn post(&self, page: &str, text: &str) {
        if let Some(window) = self.page(page) {
            window.view.borrow().post(text);
        }
    }

    /// Closes everything and ends the thread.
    pub(super) fn close(&self) {
        let keys: Vec<String> = self.surfaces.borrow().keys().cloned().collect();
        for key in keys {
            let _ = self.destroy(&key);
        }
        self.engine.replace(EngineState::Stopped);
        appbar::remove(self.hub);
        // SAFETY: the window of this thread. WM_DESTROY ends the loop.
        let _ = unsafe { DestroyWindow(self.hub) };
    }

    /// Puts every window of the surface where it belongs on the displays that are
    /// there now: opens one for a new display and closes one whose display is
    /// gone.
    fn arrange(self: &Rc<Self>, key: &str, surface: &Rc<Surface>) -> Result<(), BackendError> {
        let displays = self.displays.borrow().clone();
        // SAFETY: only reads which window is in front.
        let active = monitors::active(unsafe { GetForegroundWindow() });
        let wanted = places(
            &surface.definition,
            surface.mark,
            &displays,
            active.as_deref(),
        )
        .map_err(|error| BackendError::new(error.kind(), error.to_string()))?;
        let gone: Vec<Rc<Window>> = {
            let mut windows = surface.windows.borrow_mut();
            let gone: Vec<String> = windows
                .keys()
                .filter(|slot| wanted.iter().all(|place| place.slot != **slot))
                .cloned()
                .collect();
            gone.iter()
                .filter_map(|slot| windows.remove(slot))
                .collect()
        };
        for window in gone {
            window.close();
        }
        for place in wanted {
            let known = surface.windows.borrow().get(&place.slot).cloned();
            match known {
                Some(window) => window.put(surface, place),
                None => {
                    let slot = place.slot.clone();
                    let window = self.open_window(key, surface, place.clone())?;
                    surface.windows.borrow_mut().insert(slot, window.clone());
                    if surface.shown.get() && surface.definition.behavior.reserve_work_area {
                        window.reserve();
                    }
                    window.put(surface, place);
                    if surface.shown.get() {
                        window.reveal(surface);
                    }
                    page::start(self, &window);
                }
            }
        }
        Ok(())
    }

    fn open_window(
        &self,
        key: &str,
        surface: &Rc<Surface>,
        place: Place,
    ) -> Result<Rc<Window>, BackendError> {
        let content = &surface.content;
        let origin = AssetOrigin::of(content)
            .map_err(|error| BackendError::new(BackendErrorKind::Failure, error.to_string()))?;
        let entry = &surface.definition.entrypoint;
        let url = origin.url(entry).ok_or_else(|| {
            BackendError::new(
                BackendErrorKind::Failure,
                format!("the package has no {entry:?}"),
            )
        })?;
        let title = HSTRING::from(format!("Glint \u{b7} {}", content.name));
        // SAFETY: a window of this thread, of the class that `open` registered. The
        // texts outlive the call.
        let handle = unsafe {
            CreateWindowExW(
                surface.style(),
                SURFACE_CLASS,
                &title,
                WS_POPUP | WS_CLIPCHILDREN,
                0,
                0,
                0,
                0,
                Some(self.hub),
                None,
                Some(self.instance),
                None,
            )
        }
        .map_err(|error| failure("no window can be created", &error))?;
        // SAFETY: the window of this thread. Both only change how it looks.
        unsafe {
            if surface.definition.behavior.click_through {
                let _ = SetLayeredWindowAttributes(handle, COLORREF(0), 255, LWA_ALPHA);
            }
            if surface.definition.placement.kind != PlacementKind::Edge {
                // Windows 10 does not know this and keeps square corners.
                let round = DWMWCP_ROUND;
                let _ = DwmSetWindowAttribute(
                    handle,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    (&raw const round).cast(),
                    size_of_val(&round) as u32,
                );
            }
        }
        let tokens = &content.tokens;
        let scheme = monitors::color_scheme();
        let ground = tokens
            .value(scheme, "surface.default")
            .or_else(|| tokens.value(tokens.default_scheme(), "surface.default"))
            .and_then(Rgba::parse_hex)
            .map_or((0x1b, 0x1c, 0x20), |color| (color.r, color.g, color.b));
        Ok(Rc::new(Window {
            handle,
            page: if place.slot.is_empty() {
                key.to_owned()
            } else {
                format!("{key}@{}", place.slot)
            },
            policy: Rc::new(RefCell::new(RendererPolicy::new(origin))),
            view: RefCell::default(),
            url: RefCell::new(url),
            script: RefCell::default(),
            expected: Cell::new(false),
            ground,
            surface: Rc::downgrade(surface),
            events: self.events.clone(),
            waiting: Arc::default(),
            place: RefCell::new(place),
            seated: Cell::new(false),
            context: RefCell::default(),
        }))
    }

    /// Something about the displays or the user's settings may have changed. Looks
    /// once Windows is done.
    fn refresh_later(&self) {
        // SAFETY: a timer of this thread's window; setting it again starts it over.
        unsafe { SetTimer(Some(self.hub), TIMER_REFRESH, SETTLE_MS, None) };
    }

    fn refresh(self: &Rc<Self>) {
        // SAFETY: the timer of `refresh_later`.
        let _ = unsafe { KillTimer(Some(self.hub), TIMER_REFRESH) };
        let now = monitors::connected();
        if now.is_empty() {
            // Between two states. Windows will tell again.
            return;
        }
        let before = self.displays.replace(now.clone());
        for surface in self.all() {
            let key = surface.definition.id.clone();
            if let Err(error) = self.arrange(&key, &surface) {
                let _ = self
                    .events
                    .send((SurfaceEvent::Failed { page: key, error }, None));
            }
        }
        if changed(&before, &now) {
            let _ = self
                .events
                .send((SurfaceEvent::Displays(topology(&now)), None));
        }
    }

    fn desktop(&self, change: impl FnOnce(&mut DesktopContext)) {
        let mut desktop = self.desktop.borrow_mut();
        let before = desktop.clone();
        change(&mut desktop);
        if *desktop != before {
            let _ = self
                .events
                .send((SurfaceEvent::Desktop(desktop.clone()), None));
        }
    }

    /// Explorer is there again and knows no bar any more.
    fn explorer_started(self: &Rc<Self>) {
        appbar::forget_all();
        appbar::register(self.hub);
        for surface in self.all() {
            if surface.shown.get() && surface.definition.behavior.reserve_work_area {
                for window in surface.all() {
                    window.reserve();
                }
            }
        }
        self.refresh_later();
    }
}

impl Surface {
    fn all(&self) -> Vec<Rc<Window>> {
        self.windows.borrow().values().cloned().collect()
    }

    /// Whether showing it takes the keyboard. Escape has to reach what it closes.
    fn activates(&self) -> bool {
        let behavior = &self.definition.behavior;
        match behavior.focus {
            FocusPolicy::Exclusive => true,
            FocusPolicy::OnDemand => !behavior.dismiss_on.is_empty(),
            _ => false,
        }
    }

    /// Whether it may be in front at all.
    fn takes_focus(&self) -> bool {
        matches!(
            self.definition.behavior.focus,
            FocusPolicy::Exclusive | FocusPolicy::OnDemand
        )
    }

    fn dismissed_by(&self, trigger: DismissTrigger) -> bool {
        self.definition.behavior.dismiss_on.contains(&trigger)
    }

    fn style(&self) -> WINDOW_EX_STYLE {
        // Not in the taskbar and not in Alt+Tab.
        let mut style = WS_EX_TOOLWINDOW;
        if self.layer == SurfaceLayer::AboveWindows {
            style |= WS_EX_TOPMOST;
        }
        if !self.takes_focus() {
            style |= WS_EX_NOACTIVATE;
        }
        if self.definition.behavior.click_through {
            style |= WS_EX_LAYERED | WS_EX_TRANSPARENT;
        }
        style
    }
}

impl Window {
    pub(super) fn tell(&self, event: SurfaceEvent) {
        // The core may be gone already.
        let _ = self.events.send((event, None));
    }

    /// Gives the core a text of the page, unless too many wait already.
    pub(super) fn pass_on(&self, text: String) {
        if Arc::strong_count(&self.waiting) <= MAX_WAITING {
            let page = self.page.clone();
            let _ = self.events.send((
                SurfaceEvent::Message { page, text },
                Some(self.waiting.clone()),
            ));
        }
    }

    /// Moves the window, and has the core give it a new document when what the
    /// old one was told is wrong now.
    fn put(&self, surface: &Surface, mut place: Place) {
        let edge = surface.definition.placement.anchor;
        let placed = self.place.borrow().rect;
        if appbar::is_registered(self.handle)
            && let Some(edge) = edge
        {
            let current = self.seated.replace(true).then_some(placed);
            place.rect = appbar::negotiate(self.handle, edge, place.rect, current);
        }
        let rect = place.rect;
        self.place.replace(place);
        // SAFETY: the window of this thread.
        let _ = unsafe {
            SetWindowPos(
                self.handle,
                None,
                rect.left,
                rect.top,
                rect.width(),
                rect.height(),
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
        };
        self.fit();
        let now = self.look(surface.mark);
        let same = self.context.borrow().as_ref().is_some_and(|before| {
            // Where on the desktop it is does not matter to a page.
            let there = RenderContext {
                bounds: Bounds {
                    x: before.bounds.x,
                    y: before.bounds.y,
                    ..now.bounds
                },
                ..now.clone()
            };
            *before == there
        });
        if !same {
            self.context.replace(Some(now));
            self.want_document();
        }
    }

    /// Announces the window as a bar. The next [`put`](Self::put) asks for the
    /// edge, although nothing moved.
    fn reserve(&self) {
        appbar::register(self.handle);
        self.seated.set(false);
    }

    fn look(&self, mark: Mark) -> RenderContext {
        let place = self.place.borrow();
        let scale = place.display.scale();
        let (page, _) = mark.split(&place.display, place.rect.width(), place.rect.height());
        let logical = |pixels: i32| (f64::from(pixels) / scale).round();
        RenderContext {
            platform: Platform::Windows,
            scale,
            bounds: Bounds {
                x: logical(place.rect.left) as i32,
                y: logical(place.rect.top) as i32,
                width: logical(page.width()) as u32,
                height: logical(page.height()) as u32,
            },
            reduced_motion: monitors::reduced_motion(),
            locale: monitors::locale(),
            scheme: monitors::color_scheme(),
        }
    }

    pub(super) fn want_document(&self) {
        if let Some(context) = self.context.borrow().clone() {
            self.tell(SurfaceEvent::PageWanted {
                page: self.page.clone(),
                context: Box::new(context),
            });
        }
    }

    /// Its page is gone or never came. The core decides what happens next.
    pub(super) fn lost(&self, _ui: &Rc<Ui>, reason: &str) {
        self.view.take().close();
        self.tell(SurfaceEvent::RendererGone {
            page: self.page.clone(),
            reason: reason.to_owned(),
        });
    }

    /// Fits the page into the window.
    pub(super) fn fit(&self) {
        let Some(surface) = self.surface.upgrade() else {
            return;
        };
        let page = {
            let place = self.place.borrow();
            let (width, height) = (place.rect.width(), place.rect.height());
            surface.mark.split(&place.display, width, height).0
        };
        self.view.borrow().fit(page, surface.shown.get());
    }

    pub(super) fn focus_page(&self) {
        self.view.borrow().focus();
    }

    fn reveal(&self, surface: &Surface) {
        let above = if surface.layer == SurfaceLayer::AboveWindows {
            HWND_TOPMOST
        } else {
            HWND_TOP
        };
        // SAFETY: the window of this thread.
        unsafe {
            let _ = SetWindowPos(
                self.handle,
                Some(above),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        self.fit();
        if surface.activates() {
            // SAFETY: as above. Windows may refuse; then a click brings it.
            let _ = unsafe { SetForegroundWindow(self.handle) };
            self.focus_page();
        }
        if let Some(after) = surface.definition.behavior.auto_hide_ms {
            // SAFETY: a timer of this thread's window.
            unsafe { SetTimer(Some(self.handle), TIMER_AUTO_HIDE, after, None) };
        }
    }

    fn conceal(&self) {
        appbar::remove(self.handle);
        // SAFETY: the window and timer of this thread.
        unsafe {
            let _ = KillTimer(Some(self.handle), TIMER_AUTO_HIDE);
            let _ = ShowWindow(self.handle, SW_HIDE);
        }
        self.fit();
    }

    fn close(&self) {
        appbar::remove(self.handle);
        self.view.take().close();
        // SAFETY: the window of this thread, not used again.
        let _ = unsafe { DestroyWindow(self.handle) };
        self.tell(SurfaceEvent::PageClosed {
            page: self.page.clone(),
        });
    }

    fn dismiss(&self) {
        self.tell(SurfaceEvent::Dismissed {
            page: self.page.clone(),
        });
    }

    /// Escape was pressed. Whether it closes this surface.
    pub(super) fn escape(&self) -> bool {
        let closes = self
            .surface
            .upgrade()
            .is_some_and(|surface| surface.dismissed_by(DismissTrigger::Escape));
        if closes {
            self.dismiss();
        }
        closes
    }
}

fn low(value: usize) -> u32 {
    (value & 0xffff) as u32
}

unsafe extern "system" fn hub_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some(ui) = ui() else {
        // SAFETY: the arguments of this call.
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    };
    match message {
        WM_WORK => ui.work(),
        WM_TIMER if wparam.0 == TIMER_REFRESH => ui.refresh(),
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED => ui.refresh_later(),
        WM_APPBAR if wparam.0 as u32 == ABN_FULLSCREENAPP => {
            let entered = lparam.0 != 0;
            // SAFETY: only reads which window is in front.
            let front = unsafe { GetForegroundWindow() };
            ui.desktop(|desktop| {
                desktop.fullscreen = entered.then(|| FullscreenApp {
                    app: program(front),
                    workspace: None,
                });
            });
        }
        WM_WTSSESSION_CHANGE => match wparam.0 as u32 {
            WTS_SESSION_LOCK => ui.desktop(|desktop| desktop.locked = true),
            WTS_SESSION_UNLOCK => ui.desktop(|desktop| desktop.locked = false),
            _ => {}
        },
        // Only the core closes Glint's windows.
        WM_CLOSE => {}
        // SAFETY: ends the loop of this thread.
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        message if message == ui.taskbar_created => ui.explorer_started(),
        // SAFETY: the arguments of this call.
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    LRESULT(0)
}

/// The file name of the program that owns a window.
fn program(window: HWND) -> Option<String> {
    let mut process = 0;
    // SAFETY: a valid out-pointer.
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    if process == 0 {
        return None;
    }
    let mut path = [0_u16; 1024];
    let mut length = path.len() as u32;
    // SAFETY: the buffer and its length; the handle is closed below.
    let read = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let read = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut length,
        );
        let _ = CloseHandle(process);
        read
    };
    read.ok()?;
    let path = String::from_utf16_lossy(path.get(..length as usize)?);
    path.rsplit('\\').next().map(str::to_owned)
}

unsafe extern "system" fn surface_procedure(
    handle: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: the arguments of this call.
    let default = || unsafe { DefWindowProcW(handle, message, wparam, lparam) };
    let Some(ui) = ui() else {
        return default();
    };
    let Some(window) = ui.window(handle) else {
        return default();
    };
    let Some(surface) = window.surface.upgrade() else {
        return default();
    };
    match message {
        WM_PAINT => {
            let (display, size) = {
                let place = window.place.borrow();
                let size = (place.rect.width(), place.rect.height());
                (place.display.clone(), size)
            };
            let name = &surface.content.name;
            paint::paint(handle, window.ground, surface.mark, name, &display, size);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_APPBAR if wparam.0 as u32 == ABN_POSCHANGED => ui.refresh_later(),
        WM_APPBAR => {}
        WM_ACTIVATE => {
            appbar::notify(ABM_ACTIVATE, handle);
            let next = HWND(lparam.0 as *mut c_void);
            // A click on one of our bars does not count as beside the surface: the
            // bar may be what closes it.
            let to_a_bar = ui
                .window(next)
                .and_then(|next| next.surface.upgrade())
                .is_some_and(|next| !next.takes_focus());
            if low(wparam.0) == WA_INACTIVE
                && surface.shown.get()
                && !to_a_bar
                && surface.dismissed_by(DismissTrigger::OutsideClick)
            {
                window.dismiss();
            }
            return default();
        }
        WM_WINDOWPOSCHANGED => {
            appbar::notify(ABM_WINDOWPOSCHANGED, handle);
            return default();
        }
        WM_MOUSEACTIVATE if !surface.takes_focus() => return LRESULT(MA_NOACTIVATE as isize),
        WM_SETFOCUS => window.focus_page(),
        WM_KEYDOWN if wparam.0 == usize::from(VK_ESCAPE.0) => {
            window.escape();
        }
        WM_TIMER if wparam.0 == TIMER_AUTO_HIDE => {
            // SAFETY: the timer that brought this message.
            let _ = unsafe { KillTimer(Some(handle), TIMER_AUTO_HIDE) };
            window.dismiss();
        }
        // The hub moves every window once Windows is done.
        WM_DPICHANGED => ui.refresh_later(),
        // Alt+F4 closes what Escape closes. A bar stays.
        WM_CLOSE => {
            window.escape();
        }
        _ => return default(),
    }
    LRESULT(0)
}

/// A page of a bar takes the keyboard when it is clicked, whatever its window
/// says. It goes back to where it was.
unsafe extern "system" fn foreground_changed(
    _: HWINEVENTHOOK,
    _: u32,
    front: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    let Some(ui) = ui() else { return };
    let ours = ui.window(front).and_then(|window| window.surface.upgrade());
    if ours.is_some_and(|surface| !surface.takes_focus()) {
        let before = ui.front.get();
        if !before.is_invalid() {
            // SAFETY: any handle is allowed, also one that is gone.
            let _ = unsafe { SetForegroundWindow(before) };
        }
    } else {
        ui.front.set(front);
    }
}
